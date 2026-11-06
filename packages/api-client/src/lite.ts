// Lite client: imports `graphql` and the transport only, never urql.
import { print } from "graphql";
import type { GraphQLFormattedError } from "graphql";
import type { TypedDocumentNode } from "@graphql-typed-document-node/core";

import { DEFAULT_GRAPHQL_URL, REQUEST_ID_HEADER } from "./constants";
import { GraphQLError } from "./errors";
import { createRequest, noopEvents } from "./request";
import type { FetchLike } from "./request";

export interface LiteTransport {
  readonly url?: string;
  /** Default `createRequest(noopEvents)`; pass your own to wire `AccessEvents`. */
  readonly fetch?: FetchLike;
}

interface GraphQLResponse<R> {
  readonly data?: R | null;
  readonly errors?: readonly GraphQLFormattedError[];
}

/** POST one operation and return its `data`, or throw `GraphQLError` / `AccessError` / `HttpError`. */
export async function request<R, V>(
  doc: TypedDocumentNode<R, V>,
  vars: V,
  signal?: AbortSignal,
  transport: LiteTransport = {},
): Promise<R> {
  const send = transport.fetch ?? createRequest(noopEvents);
  const init: RequestInit = { body: JSON.stringify({ query: print(doc), variables: vars }) };
  if (signal !== undefined) init.signal = signal;
  const response = await send(transport.url ?? DEFAULT_GRAPHQL_URL, init);
  const requestId = response.headers.get(REQUEST_ID_HEADER) ?? "";
  const payload = (await response.json()) as GraphQLResponse<R>;
  if (payload.errors !== undefined && payload.errors.length > 0) {
    throw new GraphQLError(payload.errors, requestId);
  }
  if (payload.data === undefined || payload.data === null) throw new GraphQLError([], requestId);
  return payload.data;
}
