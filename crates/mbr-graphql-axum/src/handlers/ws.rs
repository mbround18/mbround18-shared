//! `GET <path>` with `Upgrade: websocket`: subscriptions over `graphql-transport-ws` and
//! `graphql-ws`.

use std::str::FromStr as _;
use std::sync::{Arc, Mutex, PoisonError};

use async_graphql::futures_util::stream::BoxStream;
use async_graphql::http::{ALL_WEBSOCKET_PROTOCOLS, WebSocketProtocols, WsMessage};
use async_graphql::{Data, Executor, ObjectType, Request, Response, Schema, SubscriptionType};
use axum::extract::FromRequestParts as _;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::response::{IntoResponse, Response as HttpResponse};
use futures::{SinkExt as _, StreamExt as _};
use http::request::Parts;
use http::{StatusCode, header};
use mbr_errors::{RequestId, request_id};

use crate::app::Shared;
use crate::classify;
use crate::context::{DefaultContext, RequestContext as _};

/// Close code for a rejected `connection_init`.
const FORBIDDEN: u16 = 4403;

pub(crate) fn is_upgrade(parts: &Parts) -> bool {
    parts
        .headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

fn protocol(parts: &Parts) -> Option<WebSocketProtocols> {
    parts
        .headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|v| v.to_str().ok())
        .and_then(|list| {
            list.split(',')
                .find_map(|p| WebSocketProtocols::from_str(p.trim()).ok())
        })
}

pub(crate) async fn handle<Q, M, S>(shared: Arc<Shared<Q, M, S>>, mut parts: Parts) -> HttpResponse
where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    let Some(protocol) = protocol(&parts) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
        Ok(u) => u,
        Err(rejection) => return rejection.into_response(),
    };
    upgrade
        .protocols(ALL_WEBSOCKET_PROTOCOLS)
        .on_upgrade(move |socket| serve(shared, parts, protocol, socket))
}

async fn serve<Q, M, S>(
    shared: Arc<Shared<Q, M, S>>,
    parts: Parts,
    protocol: WebSocketProtocols,
    socket: WebSocket,
) where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    let request_id = parts.extensions.get::<RequestId>().cloned();
    let run = run(shared, parts, protocol, socket);
    match request_id {
        Some(id) => request_id::scope(id, run).await,
        None => run.await,
    }
}

async fn run<Q, M, S>(
    shared: Arc<Shared<Q, M, S>>,
    parts: Parts,
    protocol: WebSocketProtocols,
    socket: WebSocket,
) where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    // App contexts run once, at upgrade; the init hook's data is merged over them.
    let connection_data = shared.chain.extend_app(&parts, Request::new("")).await.data;
    let rejected: Arc<Mutex<Option<String>>> = Arc::default();
    let hook = Arc::clone(&shared.hook);
    let on_init = {
        let rejected = Arc::clone(&rejected);
        move |payload: serde_json::Value| async move {
            match hook.on_init_dyn(payload).await {
                Ok(data) => Ok(data),
                Err(e) => {
                    *rejected.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some(e.reason.clone());
                    Err(async_graphql::Error::new(e.reason))
                }
            }
        }
    };
    let executor = OpExecutor {
        schema: shared.schema.clone(),
        parts: Arc::new(parts),
        introspection: shared.introspection,
    };
    let (mut sink, stream) = socket.split();
    let input = stream
        .take_while(|m| futures::future::ready(m.is_ok()))
        .filter_map(|m| {
            futures::future::ready(match m {
                Ok(Message::Text(t)) => Some(axum::body::Bytes::from(t)),
                Ok(Message::Binary(b)) => Some(b),
                _ => None,
            })
        });
    let output = async_graphql::http::WebSocket::new(executor, input, protocol)
        .connection_data(connection_data)
        .on_connection_init(on_init);
    futures::pin_mut!(output);
    let reason = || {
        rejected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    };
    while let Some(msg) = output.next().await {
        let out = match msg {
            WsMessage::Text(text) => Message::Text(text.into()),
            WsMessage::Close(code, status) => {
                let (code, status) = reason().map_or((code, status), |r| (FORBIDDEN, r));
                Message::Close(Some(CloseFrame {
                    code,
                    reason: status.into(),
                }))
            }
        };
        if sink.send(out).await.is_err() {
            return;
        }
    }
    // `graphql-ws` (subscriptions-transport-ws) reports a rejection as `connection_error` and
    // ends the stream without a close frame; send the 4403 close here.
    if let Some(r) = reason()
        && matches!(protocol, WebSocketProtocols::SubscriptionsTransportWS)
    {
        let _ = sink
            .send(Message::Close(Some(CloseFrame {
                code: FORBIDDEN,
                reason: r.into(),
            })))
            .await;
    }
}

/// Runs [`DefaultContext`] (request id, fresh `RequestCache`) per operation and classifies
/// every response.
struct OpExecutor<Q, M, S> {
    schema: Schema<Q, M, S>,
    parts: Arc<Parts>,
    introspection: bool,
}

impl<Q, M, S> Clone for OpExecutor<Q, M, S> {
    fn clone(&self) -> Self {
        Self {
            schema: self.schema.clone(),
            parts: Arc::clone(&self.parts),
            introspection: self.introspection,
        }
    }
}

impl<Q, M, S> Executor for OpExecutor<Q, M, S>
where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    async fn execute(&self, request: Request) -> Response {
        let id = self.parts.extensions.get::<RequestId>().cloned();
        let req = DefaultContext.extend(&self.parts, request);
        classify::finish(
            self.schema.execute(req).await,
            id.as_ref(),
            self.introspection,
        )
    }

    fn execute_stream(
        &self,
        request: Request,
        session_data: Option<Arc<Data>>,
    ) -> BoxStream<'static, Response> {
        let id = self.parts.extensions.get::<RequestId>().cloned();
        let introspection = self.introspection;
        let req = DefaultContext.extend(&self.parts, request);
        self.schema
            .execute_stream_with_session_data(req, session_data.unwrap_or_default())
            .map(move |resp| classify::finish(resp, id.as_ref(), introspection))
            .boxed()
    }
}
