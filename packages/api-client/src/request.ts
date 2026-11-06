import {
  CONTRACT_HASH_HEADER,
  CSRF_HEADER,
  DEFAULT_LOGIN_URL,
  MARKER_HEADER,
  MARKER_VALUE,
  REQUEST_ID_HEADER,
  isSameOriginPath,
} from "./constants";
import { AccessError, HttpError } from "./errors";
import type { AccessCode, AccessStatus, ProblemBody } from "./errors";

export interface AccessEvents {
  onUnauthenticated(loginUrl: string): void;
  onForbidden(body: ProblemBody): void;
  onUnavailable(body: ProblemBody): void;
  onContractMismatch?(serverHash: string): void;
}

export interface RequestOptions {
  readonly markerHeader?: { readonly name: string; readonly value: string };
  readonly csrfToken?: () => string | undefined;
  readonly contractHash?: string;
  /** Default `crypto.randomUUID`. */
  readonly requestId?: () => string;
}

export type FetchLike = (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;

/** Methods the transport may send. Only POST is reachable from the public `createRequest`. */
export type TransportMethod = "POST" | "GET" | "PATCH" | "DELETE";

const ACCEPT = "application/graphql-response+json, application/json";

const ACCESS: Readonly<Record<AccessStatus, AccessCode>> = {
  401: "unauthenticated",
  403: "forbidden",
  503: "unavailable",
};

/** Events that do nothing; errors are still thrown. */
export const noopEvents: AccessEvents = {
  onUnauthenticated: () => undefined,
  onForbidden: () => undefined,
  onUnavailable: () => undefined,
};

const globalFetch: FetchLike = (input, init) => globalThis.fetch(input, init);

/**
 * A `fetch` that is POST-only, same-origin, marked, correlated and dispatches 401/403/503 to
 * `events` exactly once before throwing `AccessError`. See `contracts/api-client.md`.
 */
export function createRequest(
  events: AccessEvents,
  fetchImpl: FetchLike = globalFetch,
  opts: RequestOptions = {},
): FetchLike {
  return transport(events, fetchImpl, opts, "POST");
}

/** @internal Shared by `createRequest` and the auth-client's GET/PATCH/DELETE routes. */
export function transport(
  events: AccessEvents,
  fetchImpl: FetchLike,
  opts: RequestOptions,
  method: TransportMethod,
): FetchLike {
  const marker = opts.markerHeader ?? { name: MARKER_HEADER, value: MARKER_VALUE };
  const nextId = opts.requestId ?? (() => crypto.randomUUID());
  return async (input, init) => {
    const requestId = nextId();
    const headers = new Headers(init?.headers);
    headers.set("Content-Type", "application/json");
    headers.set("Accept", ACCEPT);
    headers.set(marker.name, marker.value);
    headers.set(REQUEST_ID_HEADER, requestId);
    const token = opts.csrfToken?.();
    if (token === undefined || token === "") headers.delete(CSRF_HEADER);
    else headers.set(CSRF_HEADER, token);

    const { body, ...rest } = init ?? {};
    const sent: RequestInit = { ...rest, method, credentials: "same-origin", headers };
    if (method !== "GET" && body !== undefined) sent.body = body;

    const response = await fetchImpl(input, sent);
    if (response.ok || response.type === "opaqueredirect") {
      const serverHash = response.headers.get(CONTRACT_HASH_HEADER);
      if (opts.contractHash !== undefined && serverHash !== null && serverHash !== opts.contractHash) {
        events.onContractMismatch?.(serverHash);
      }
      return response;
    }
    const text = await response.text().catch(() => "");
    const status = response.status;
    if (status === 401 || status === 403 || status === 503) {
      const problem = parseProblem(text, status) ?? fallbackProblem(status);
      const body = status === 401 ? withLoginUrl(problem) : problem;
      if (status === 401) events.onUnauthenticated(body.loginUrl ?? DEFAULT_LOGIN_URL);
      else if (status === 403) events.onForbidden(body);
      else events.onUnavailable(body);
      throw new AccessError(ACCESS[status], status, body, requestId);
    }
    throw new HttpError(status, text, requestId, parseProblem(text, status));
  };
}

function fallbackProblem(status: number): ProblemBody {
  return { error: String(status), code: String(status) };
}

function parseProblem(text: string, status: number): ProblemBody | undefined {
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    return undefined;
  }
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return undefined;
  const obj = raw as Record<string, unknown>;
  const code =
    typeof obj.code === "string" ? obj.code : typeof obj.error === "string" ? obj.error : String(status);
  const error = typeof obj.error === "string" ? obj.error : code;
  return { ...obj, error, code };
}

/** Keep `loginUrl` only when it is a same-origin path; otherwise use the default. */
function withLoginUrl(body: ProblemBody): ProblemBody {
  const loginUrl =
    typeof body.loginUrl === "string" && isSameOriginPath(body.loginUrl) ? body.loginUrl : DEFAULT_LOGIN_URL;
  return { ...body, loginUrl };
}
