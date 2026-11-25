import type { PublicKeyCredentialRequestOptionsJSON } from "@simplewebauthn/browser";

/** Header the approval travels in (contracts/http-approval.md). */
export const APPROVAL_HEADER = "x-auth-approval";

/** Returned instead of a response when the user dismisses the passkey prompt. */
export interface ApprovalCancelled {
  readonly cancelled: true;
}

/** The `approval` object of a 403 `approval_required` body. */
interface ApprovalChallenge {
  readonly challengeId: string;
  readonly mode: "request" | "window";
  readonly expiresAt: string;
  readonly publicKey: PublicKeyCredentialRequestOptionsJSON;
}

async function challengeOf(res: Response): Promise<ApprovalChallenge | null> {
  if (res.status !== 403) return null;
  try {
    const body = (await res.clone().json()) as { code?: unknown; approval?: ApprovalChallenge };
    return body.code === "approval_required" && body.approval ? body.approval : null;
  } catch {
    return null;
  }
}

function base64url(text: string): string {
  let bin = "";
  for (const b of new TextEncoder().encode(text)) bin += String.fromCharCode(b);
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function isCancellation(err: unknown): boolean {
  return err instanceof Error && (err.name === "NotAllowedError" || err.name === "AbortError");
}

/**
 * Send a request to a `#[require_approval]` route, prompting for a passkey when the server asks.
 *
 * `send` must issue the same method, path, query and body each time, adding the given headers;
 * it is called once, or twice when an approval is needed. Any response other than
 * `approval_required` (including the retry's) is returned unchanged with its body unread.
 *
 * ```ts
 * const res = await withApproval((headers) => fetch("/api/deploy", { method: "POST", body, headers }));
 * if ("cancelled" in res) { ... }
 * ```
 */
export async function withApproval(
  send: (headers: Headers) => Promise<Response>,
): Promise<Response | ApprovalCancelled> {
  const first = await send(new Headers());
  const challenge = await challengeOf(first);
  if (!challenge) return first;

  // Loaded on demand so the main entry does not pull in the WebAuthn helpers.
  const { startAuthentication } = await import("@simplewebauthn/browser");
  let credential: unknown;
  try {
    credential = await startAuthentication({ optionsJSON: challenge.publicKey });
  } catch (err) {
    if (isCancellation(err)) return { cancelled: true };
    throw err;
  }
  const headers = new Headers({
    [APPROVAL_HEADER]: base64url(JSON.stringify({ challengeId: challenge.challengeId, credential })),
  });
  return send(headers);
}
