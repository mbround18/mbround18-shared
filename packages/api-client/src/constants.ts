/** Marker header sent on every request; a custom header forces a CORS preflight cross-site. */
export const MARKER_HEADER = "X-Requested-With" as const;
export const MARKER_VALUE = "@mbround18/api-client" as const;
/** Per-call correlation id, attached to every thrown error as `requestId`. */
export const REQUEST_ID_HEADER = "X-Request-Id" as const;
/** Double-submit token header (006 FR-011); sent only when `RequestOptions.csrfToken` yields one. */
export const CSRF_HEADER = "x-csrf-token" as const;
/** Response header carrying the server's canonical SDL hash (010). */
export const CONTRACT_HASH_HEADER = "X-Contract-Hash" as const;
/** 006 problem code for a missing or expired session (HTTP 401). */
export const UNAUTHENTICATED_CODE = "unauthenticated" as const;
/**
 * GraphQL `extensions.code` for an unauthenticated resolver error. The 006/010 server emits the
 * lowercase {@link UNAUTHENTICATED_CODE}; both spellings are recognised.
 */
export const GRAPHQL_UNAUTHENTICATED_CODE = "UNAUTHENTICATED" as const;
/** Where an unauthenticated browser is sent when the server gives no usable `loginUrl`. */
export const DEFAULT_LOGIN_URL = "/auth/login" as const;
/** Default GraphQL endpoint. */
export const DEFAULT_GRAPHQL_URL = "/graphql" as const;

/** Whether `code` (a problem code or GraphQL `extensions.code`) means "not signed in". */
export function isUnauthenticatedCode(code: unknown): boolean {
  return code === UNAUTHENTICATED_CODE || code === GRAPHQL_UNAUTHENTICATED_CODE;
}

/** Whether `url` is a same-origin absolute path (`/x`, not `//host` or `https://…`). */
export function isSameOriginPath(url: string): boolean {
  return url.startsWith("/") && !url.startsWith("//") && !url.includes("\\");
}
