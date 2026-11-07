import type { AttemptInit } from "./policy";

/** What a sender gets: the item's identity and payload. */
export interface SendRequest<P> {
  readonly id: string;
  readonly key: string;
  readonly kind: string;
  readonly payload: P;
  readonly idempotencyKey: string;
}

/**
 * Sends one item and reports the raw response facts for `Policy.classify`. Throwing means a
 * network error. The outbox fills in `nowMs`, `allowed` and `staleContract`.
 */
export type Sender<P> = (req: SendRequest<P>, signal: AbortSignal) => Promise<AttemptInit>;

export interface HttpSenderOptions<P> {
  /** Target URL, per item. */
  readonly url: (req: SendRequest<P>) => string;
  /** Default `POST`. */
  readonly method?: string;
  /** What a successful body looks like. Default `json`. */
  readonly expect?: "json" | "none" | "any";
  /** Extra headers, per item. */
  readonly headers?: (req: SendRequest<P>) => Record<string, string>;
  /** Request body; default `JSON.stringify(payload)` as `application/json`. */
  readonly body?: (req: SendRequest<P>) => BodyInit;
  /** Abort after this long; reported as `timedOut`. Default 30 s. */
  readonly timeoutMs?: number;
  /** Default `globalThis.fetch`. */
  readonly fetch?: typeof fetch;
}

/** The 012 marker: a custom header forces a CORS preflight cross-site. */
export const MARKER_HEADER = "X-Requested-With";
export const MARKER_VALUE = "@mbround18/offline";

async function problem(res: Response): Promise<{ code?: string; detail?: string }> {
  if (!(res.headers.get("content-type") ?? "").toLowerCase().startsWith("application/problem+json")) return {};
  try {
    const body = (await res.json()) as { code?: unknown; detail?: unknown; title?: unknown };
    const detail = typeof body.detail === "string" ? body.detail : typeof body.title === "string" ? body.title : undefined;
    return {
      ...(typeof body.code === "string" ? { code: body.code } : {}),
      ...(detail === undefined ? {} : { detail }),
    };
  } catch {
    return {};
  }
}

/** One HTTP exchange's facts for `classify`, and the response when there was one. */
export interface Exchange {
  readonly facts: AttemptInit;
  readonly response: Response;
}

/**
 * `fetch` with the 012 defaults: same-origin credentials, `redirect: "manual"` (a redirect is a
 * captive portal, not a success) and the marker header. Throws on a network error or abort.
 * Reads a problem body; any other body is left for the caller.
 */
export async function exchange(
  doFetch: typeof fetch,
  url: string,
  init: Omit<RequestInit, "headers"> & { readonly headers: Record<string, string> },
  expect: "json" | "none" | "any",
): Promise<Exchange> {
  const response = await doFetch(url, {
    ...init,
    credentials: "same-origin",
    redirect: "manual",
    headers: { [MARKER_HEADER]: MARKER_VALUE, ...init.headers },
  });
  // `redirect: "manual"` hides the status of a redirect.
  const status = response.type === "opaqueredirect" ? 302 : response.status;
  const facts = await problem(response);
  return {
    response,
    facts: {
      status,
      expect,
      contentType: response.headers.get("content-type"),
      retryAfter: response.headers.get("retry-after"),
      problemCode: facts.code ?? null,
      detail: facts.detail ?? null,
    },
  };
}

/**
 * A `fetch` sender: same-origin credentials, `redirect: "manual"` (a redirect is a captive
 * portal, not a success), the `Idempotency-Key` header and the 012 marker.
 */
export function httpSender<P>(options: HttpSenderOptions<P>): Sender<P> {
  const timeoutMs = options.timeoutMs ?? 30_000;
  const expect = options.expect ?? "json";
  return async (req, signal) => {
    const doFetch = options.fetch ?? globalThis.fetch;
    const timeout = new AbortController();
    const timer = setTimeout(() => {
      timeout.abort();
    }, timeoutMs);
    const headers: Record<string, string> = {
      "Idempotency-Key": req.idempotencyKey,
      ...(options.body === undefined ? { "Content-Type": "application/json" } : {}),
      ...options.headers?.(req),
    };
    try {
      const { facts } = await exchange(
        doFetch,
        options.url(req),
        {
          method: options.method ?? "POST",
          headers,
          body: options.body === undefined ? JSON.stringify(req.payload) : options.body(req),
          signal: AbortSignal.any([signal, timeout.signal]),
        },
        expect,
      );
      return facts;
    } catch (e) {
      if (timeout.signal.aborted && !signal.aborted) return { status: null, timedOut: true, expect };
      throw e;
    } finally {
      clearTimeout(timer);
    }
  };
}
