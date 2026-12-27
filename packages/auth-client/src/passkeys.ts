import { startAuthentication, startRegistration } from "@simplewebauthn/browser";
import type {
  PublicKeyCredentialCreationOptionsJSON,
  PublicKeyCredentialRequestOptionsJSON,
} from "@simplewebauthn/browser";
import { noopEvents } from "@mbround18/api-client";
import type { FetchLike, RequestOptions } from "@mbround18/api-client";
import { transport } from "@mbround18/api-client/internal";
import type { TransportMethod } from "@mbround18/api-client/internal";

import { DEFAULT_PREFIX } from "./constants";
import { markSignedInBefore } from "./signed-in-before";

export { browserSupportsWebAuthn } from "@simplewebauthn/browser";

/** Options shared by every passkey call. */
export interface PasskeyOptions {
  readonly fetch?: FetchLike;
  /** Mount prefix of the 006 routes. Default `/auth`. */
  readonly prefix?: string;
  /** Session CSRF token (from `/auth/me`), sent as `x-csrf-token` on mutations when set. */
  readonly csrfToken?: () => string | undefined;
}

/** `mbr-auth-axum` `PasskeySummary`. */
export interface PasskeySummary {
  readonly credentialId: string;
  readonly nickname: string;
  readonly createdAt: string;
  readonly lastUsedAt: string | null;
  readonly transports: readonly string[];
  readonly backupEligible: boolean;
  readonly backupState: boolean;
  readonly counterSupported: boolean;
  readonly cloned: boolean;
  readonly aaguid: string | null;
}

/** `GET /auth/me` body, also returned by passkey login and recovery. */
export interface SessionInfo {
  readonly identity: {
    readonly subject: string;
    readonly issuer: string;
    readonly email: string | null;
    readonly displayName: string | null;
    readonly roles: readonly string[];
    readonly claims?: Readonly<Record<string, unknown>>;
  };
  readonly userId: string;
  readonly provider: string;
  readonly scope: "full" | "credential_management";
  readonly csrfToken: string;
  readonly createdAt: string;
  readonly expiresAt: string;
  readonly idleExpiresAt: string;
}

export interface RegisteredPasskey {
  readonly credentialId: string;
  readonly credential: PasskeySummary;
  /** Present only for the user's first passkey. Show once; never log or persist. */
  readonly recoveryCodes?: readonly string[];
}

export interface PasskeyList {
  readonly passkeys: readonly PasskeySummary[];
  readonly recoveryCodesRemaining: number;
}

interface Challenge<T> {
  readonly challengeId: string;
  readonly publicKey: T;
}

// Passkey routes use `noopEvents`: a 401 here (`invalid_credential`, `invalid_recovery_code`) is a
// failed ceremony, not an expired session, so it must not trigger the sign-in redirect.
async function call<T>(
  opts: PasskeyOptions,
  method: TransportMethod,
  path: string,
  body?: unknown,
): Promise<T> {
  const requestOpts: RequestOptions = opts.csrfToken ? { csrfToken: opts.csrfToken } : {};
  const send = transport(noopEvents, opts.fetch ?? ((i, init) => globalThis.fetch(i, init)), requestOpts, method);
  const init: RequestInit = body === undefined ? {} : { body: JSON.stringify(body) };
  const res = await send(`${opts.prefix ?? DEFAULT_PREFIX}${path}`, init);
  if (res.status === 204) return undefined as T;
  return (await res.json()) as T;
}

/** Register a passkey for the signed-in user. */
export async function registerPasskey(nickname: string, opts: PasskeyOptions = {}): Promise<RegisteredPasskey> {
  const start = await call<Challenge<PublicKeyCredentialCreationOptionsJSON>>(
    opts,
    "POST",
    "/passkeys/register/start",
    { nickname },
  );
  const credential = await startRegistration({ optionsJSON: start.publicKey });
  const done = await call<{ credential: PasskeySummary; recoveryCodes: string[] | null }>(
    opts,
    "POST",
    "/passkeys/register/finish",
    { challengeId: start.challengeId, nickname, credential },
  );
  const out = { credentialId: done.credential.credentialId, credential: done.credential };
  return done.recoveryCodes === null ? out : { ...out, recoveryCodes: done.recoveryCodes };
}

/** Sign in with a passkey. `conditional` uses browser autofill (`autocomplete="webauthn"`). */
export async function loginWithPasskey(
  opts: PasskeyOptions & { readonly conditional?: boolean } = {},
): Promise<SessionInfo> {
  const conditional = opts.conditional ?? false;
  const start = await call<Challenge<PublicKeyCredentialRequestOptionsJSON>>(
    opts,
    "POST",
    "/passkeys/login/start",
    { conditional },
  );
  const credential = await startAuthentication({
    optionsJSON: start.publicKey,
    useBrowserAutofill: conditional,
  });
  const session = await call<SessionInfo>(opts, "POST", "/passkeys/login/finish", {
    challengeId: start.challengeId,
    credential,
  });
  markSignedInBefore();
  return session;
}

export function listPasskeys(opts: PasskeyOptions = {}): Promise<PasskeyList> {
  return call<PasskeyList>(opts, "GET", "/passkeys");
}

export function renamePasskey(credentialId: string, nickname: string, opts: PasskeyOptions = {}): Promise<PasskeySummary> {
  return call<PasskeySummary>(opts, "PATCH", `/passkeys/${encodeURIComponent(credentialId)}`, { nickname });
}

/** Rejects with `HttpError` 409 `last_credential` when it is the user's only passkey. */
export async function deletePasskey(credentialId: string, opts: PasskeyOptions = {}): Promise<void> {
  await call<undefined>(opts, "DELETE", `/passkeys/${encodeURIComponent(credentialId)}`);
}

/** Exchange a recovery code for a credential-management session. */
export async function recoverWithCode(code: string, opts: PasskeyOptions = {}): Promise<SessionInfo> {
  const session = await call<SessionInfo>(opts, "POST", "/recovery", { code });
  markSignedInBefore();
  return session;
}

/**
 * Use up an invitation for a credential-management session; call `registerPasskey` next. Rejects
 * with `HttpError` 410 `invitation_gone` for a link that no longer works.
 */
export async function redeemInvitation(token: string, opts: PasskeyOptions = {}): Promise<SessionInfo> {
  const session = await call<SessionInfo>(opts, "POST", "/invitations/redeem", { token });
  markSignedInBefore();
  return session;
}

/** Replace the user's recovery codes. Show once; never log or persist. */
export async function regenerateRecoveryCodes(opts: PasskeyOptions = {}): Promise<readonly string[]> {
  const out = await call<{ recoveryCodes: string[] }>(opts, "POST", "/recovery/regenerate", {});
  return out.recoveryCodes;
}

/** `GET /auth/me`: the session (incl. `csrfToken`) without GraphQL. */
export function fetchSession(opts: PasskeyOptions = {}): Promise<SessionInfo> {
  return call<SessionInfo>(opts, "GET", "/me");
}
