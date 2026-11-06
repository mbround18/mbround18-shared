import type { GraphQLFormattedError } from "graphql";

/**
 * A server error body. The 006 BFF renders `{ error: <message>, code: <code>, requestId?, loginUrl? }`
 * (or RFC 9457 `{ type, title, status, code, detail }`); `code` is always the stable machine code
 * here, normalised from `code`, else `error`, else the HTTP status.
 */
export interface ProblemBody {
  readonly error: string;
  readonly code: string;
  readonly loginUrl?: string;
  readonly requestId?: string;
  readonly [k: string]: unknown;
}

export type AccessCode = "unauthenticated" | "forbidden" | "unavailable";
export type AccessStatus = 401 | 403 | 503;

/** 401/403/503: already dispatched to `AccessEvents` before it was thrown. */
export class AccessError extends Error {
  override readonly name = "AccessError";
  readonly code: AccessCode;
  readonly status: AccessStatus;
  readonly body: ProblemBody;
  readonly requestId: string;

  constructor(code: AccessCode, status: AccessStatus, body: ProblemBody, requestId: string) {
    super(`${String(status)} ${body.code}`);
    this.code = code;
    this.status = status;
    this.body = body;
    this.requestId = requestId;
  }
}

/** Any other non-2xx. `body` is set when the response was a JSON problem body. */
export class HttpError extends Error {
  override readonly name = "HttpError";
  readonly status: number;
  readonly bodyText: string;
  readonly body: ProblemBody | undefined;
  readonly requestId: string;

  constructor(status: number, bodyText: string, requestId: string, body?: ProblemBody) {
    super(`HTTP ${String(status)}`);
    this.status = status;
    this.bodyText = bodyText;
    this.body = body;
    this.requestId = requestId;
  }
}

/** A 2xx GraphQL response that carried `errors` (lite client only; urql reports `CombinedError`). */
export class GraphQLError extends Error {
  override readonly name = "GraphQLError";
  readonly errors: readonly GraphQLFormattedError[];
  readonly extensions: Readonly<Record<string, unknown>>;
  readonly requestId: string;

  constructor(errors: readonly GraphQLFormattedError[], requestId: string) {
    super(errors[0]?.message ?? "GraphQL response carried no data");
    this.errors = errors;
    this.extensions = errors[0]?.extensions ?? {};
    this.requestId = requestId;
  }
}
