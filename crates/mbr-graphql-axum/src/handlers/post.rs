//! `POST <path>`: single and batch operations.

use std::sync::Arc;

use async_graphql::{
    BatchRequest, BatchResponse, ObjectType, Request, Response, ServerError, SubscriptionType,
};
use async_graphql_axum::GraphQLResponse;
use async_graphql_axum::rejection::GraphQLRejection;
use axum::body::Bytes;
use axum::response::{IntoResponse, Response as HttpResponse};
use http::request::Parts;
use http::{StatusCode, header};
use mbr_errors::{RequestId, request_id};
use tracing::Instrument as _;

use crate::app::Shared;
use crate::classify;

pub(crate) async fn handle<Q, M, S>(
    shared: Arc<Shared<Q, M, S>>,
    parts: Parts,
    body: Bytes,
) -> HttpResponse
where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    let content_type = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let batch = match parse(shared.upload, content_type.as_deref(), &body).await {
        Ok(batch) => batch,
        Err(reject) => return reject.into_response(),
    };
    let request_id = parts.extensions.get::<RequestId>().cloned();
    let requests = match batch {
        BatchRequest::Single(r) => vec![r],
        BatchRequest::Batch(rs) => rs,
    };
    let single = requests.len() == 1 && !body_is_array(&body);
    let mut prepared = Vec::with_capacity(requests.len());
    for r in requests {
        prepared.push(shared.chain.extend(&parts, r).await);
    }

    let exec_shared = Arc::clone(&shared);
    let exec_id = request_id.clone();
    let task = async move {
        let runs = prepared
            .into_iter()
            .map(|r| execute_one(&exec_shared, r, exec_id.as_ref()));
        futures::future::join_all(runs).await
    };
    let joined = match request_id.clone() {
        Some(id) => tokio::task::spawn(request_id::scope(id, task)).await,
        None => tokio::task::spawn(task).await,
    };
    let responses = joined.unwrap_or_else(|e| {
        tracing::error!(
            target: "mbr_graphql_axum",
            request_id = request_id.as_ref().map(RequestId::as_str),
            error = %e,
            "graphql.internal_error"
        );
        vec![panicked(request_id.as_ref())]
    });
    let batch = if single {
        responses
            .into_iter()
            .next()
            .map_or_else(|| BatchResponse::Batch(Vec::new()), BatchResponse::Single)
    } else {
        BatchResponse::Batch(responses)
    };
    GraphQLResponse(batch).into_response()
}

enum Reject {
    Unsupported,
    Parse(async_graphql::ParseRequestError),
}

impl IntoResponse for Reject {
    fn into_response(self) -> HttpResponse {
        match self {
            Self::Unsupported => StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response(),
            Self::Parse(e) => GraphQLRejection(e).into_response(),
        }
    }
}

async fn parse(
    upload: Option<async_graphql::http::MultipartOptions>,
    content_type: Option<&str>,
    body: &[u8],
) -> Result<BatchRequest, Reject> {
    let multipart = content_type.is_some_and(|ct| {
        ct.trim_start()
            .to_ascii_lowercase()
            .starts_with("multipart/")
    });
    let parsed = if multipart {
        match upload {
            Some(opts) => async_graphql::http::receive_batch_body(content_type, body, opts).await,
            None => return Err(Reject::Unsupported),
        }
    } else {
        async_graphql::http::receive_batch_json(body).await
    };
    parsed.map_err(Reject::Parse)
}

fn body_is_array(body: &[u8]) -> bool {
    body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'[')
}

async fn execute_one<Q, M, S>(
    shared: &Shared<Q, M, S>,
    req: Request,
    id: Option<&RequestId>,
) -> Response
where
    Q: ObjectType + 'static,
    M: ObjectType + 'static,
    S: SubscriptionType + 'static,
{
    let span = tracing::info_span!(
        target: "mbr_graphql_axum",
        "graphql.execute",
        graphql.operation.name = req.operation_name.as_deref().unwrap_or(""),
        graphql.operation.r#type = operation_type(&req.query),
        request_id = id.map(RequestId::as_str),
    );
    let resp = shared.schema.execute(req).instrument(span).await;
    classify::finish(resp, id, shared.introspection)
}

/// `query` / `mutation` / `subscription` from the document's first keyword; shorthand `{` is a
/// query. Documents with several operations report the first.
pub(crate) fn operation_type(query: &str) -> &'static str {
    let trimmed = query.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    if trimmed.starts_with("mutation") {
        "mutation"
    } else if trimmed.starts_with("subscription") {
        "subscription"
    } else {
        "query"
    }
}

fn panicked(id: Option<&RequestId>) -> Response {
    let mut err = ServerError::new("internal error", None);
    let ext = err.extensions.get_or_insert_with(Default::default);
    ext.set("code", "INTERNAL");
    if let Some(id) = id {
        ext.set("requestId", id.as_str());
    }
    Response::from_errors(vec![err])
}
