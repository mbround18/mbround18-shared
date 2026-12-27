import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Mock } from "vitest";
import type { FetchLike } from "@mbround18/api-client";
import { AccessError, MARKER_HEADER, MARKER_VALUE } from "@mbround18/api-client";
import { startAuthentication, startRegistration } from "@simplewebauthn/browser";

import {
  deletePasskey,
  listPasskeys,
  loginWithPasskey,
  recoverWithCode,
  redeemInvitation,
  regenerateRecoveryCodes,
  registerPasskey,
  renamePasskey,
} from "./passkeys";

vi.mock("@simplewebauthn/browser", () => ({
  startRegistration: vi.fn(() => Promise.resolve({ id: "cred", type: "public-key" })),
  startAuthentication: vi.fn(() => Promise.resolve({ id: "cred", type: "public-key" })),
  browserSupportsWebAuthn: vi.fn(() => true),
}));

const summary = {
  credentialId: "cred",
  nickname: "laptop",
  createdAt: "2026-11-06T00:00:00Z",
  lastUsedAt: null,
  transports: ["internal"],
  backupEligible: true,
  backupState: false,
  counterSupported: true,
  cloned: false,
  aaguid: null,
};

function json(status: number, body: unknown): Response {
  return new Response(body === undefined ? null : JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

function scripted(...responses: Response[]): Mock<FetchLike> {
  const queue = [...responses];
  return vi.fn<FetchLike>(() => {
    const next = queue.shift();
    return next ? Promise.resolve(next) : Promise.reject(new Error("unexpected fetch"));
  });
}

function call(f: Mock<FetchLike>, i: number): { url: unknown; init: RequestInit; body: unknown } {
  const c = f.mock.calls[i];
  if (c === undefined) throw new Error(`no call ${String(i)}`);
  const init = c[1] ?? {};
  return { url: c[0], init, body: typeof init.body === "string" ? JSON.parse(init.body) : undefined };
}

function expectHardened(f: Mock<FetchLike>): void {
  for (const [, init] of f.mock.calls) {
    expect(init?.credentials).toBe("same-origin");
    expect(new Headers(init?.headers).get(MARKER_HEADER)).toBe(MARKER_VALUE);
  }
}

beforeEach(() => {
  vi.mocked(startRegistration).mockClear();
  vi.mocked(startAuthentication).mockClear();
});

describe("passkeys", () => {
  it("registerPasskey runs start -> startRegistration -> finish and returns recovery codes", async () => {
    const publicKey = { challenge: "abc", rp: { name: "x" } };
    const f = scripted(
      json(200, { challengeId: "ch1", publicKey }),
      json(201, { credential: summary, recoveryCodes: ["r1", "r2"] }),
    );
    const out = await registerPasskey("laptop", { fetch: f });
    expect(call(f, 0).url).toBe("/auth/passkeys/register/start");
    expect(call(f, 0).init.method).toBe("POST");
    expect(call(f, 0).body).toEqual({ nickname: "laptop" });
    expect(vi.mocked(startRegistration)).toHaveBeenCalledWith({ optionsJSON: publicKey });
    expect(call(f, 1).url).toBe("/auth/passkeys/register/finish");
    expect(call(f, 1).body).toEqual({
      challengeId: "ch1",
      nickname: "laptop",
      credential: { id: "cred", type: "public-key" },
    });
    expect(out).toEqual({ credentialId: "cred", credential: summary, recoveryCodes: ["r1", "r2"] });
    expectHardened(f);
  });

  it("registerPasskey omits recoveryCodes when the server sends null", async () => {
    const f = scripted(
      json(200, { challengeId: "ch1", publicKey: {} }),
      json(201, { credential: summary, recoveryCodes: null }),
    );
    const out = await registerPasskey("laptop", { fetch: f });
    expect(out).toEqual({ credentialId: "cred", credential: summary });
  });

  it("loginWithPasskey uses /auth/passkeys/login/start|finish under a custom prefix", async () => {
    const publicKey = { challenge: "xyz" };
    const f = scripted(json(200, { challengeId: "ch2", publicKey }), json(200, { userId: "u1" }));
    await loginWithPasskey({ fetch: f, prefix: "/id" });
    expect(call(f, 0).url).toBe("/id/passkeys/login/start");
    expect(call(f, 0).body).toEqual({ conditional: false });
    expect(vi.mocked(startAuthentication)).toHaveBeenCalledWith({
      optionsJSON: publicKey,
      useBrowserAutofill: false,
    });
    expect(call(f, 1).url).toBe("/id/passkeys/login/finish");
    expect(call(f, 1).body).toEqual({ challengeId: "ch2", credential: { id: "cred", type: "public-key" } });
    expectHardened(f);
  });

  it("listPasskeys GETs /auth/passkeys without a body", async () => {
    const f = scripted(json(200, { passkeys: [summary], recoveryCodesRemaining: 8 }));
    const out = await listPasskeys({ fetch: f });
    expect(call(f, 0).url).toBe("/auth/passkeys");
    expect(call(f, 0).init.method).toBe("GET");
    expect(call(f, 0).init.body).toBeUndefined();
    expect(out).toEqual({ passkeys: [summary], recoveryCodesRemaining: 8 });
    expectHardened(f);
  });

  it("renamePasskey PATCHes /auth/passkeys/{id}", async () => {
    const f = scripted(json(200, { ...summary, nickname: "work" }));
    const out = await renamePasskey("a/b", "work", { fetch: f });
    expect(call(f, 0).url).toBe("/auth/passkeys/a%2Fb");
    expect(call(f, 0).init.method).toBe("PATCH");
    expect(call(f, 0).body).toEqual({ nickname: "work" });
    expect(out.nickname).toBe("work");
    expectHardened(f);
  });

  it("deletePasskey DELETEs /auth/passkeys/{id}", async () => {
    const f = scripted(new Response(null, { status: 204 }));
    await deletePasskey("cred", { fetch: f });
    expect(call(f, 0).url).toBe("/auth/passkeys/cred");
    expect(call(f, 0).init.method).toBe("DELETE");
    expectHardened(f);
  });

  it("recoverWithCode POSTs /auth/recovery and regenerateRecoveryCodes returns new codes", async () => {
    const f = scripted(json(200, { userId: "u1" }), json(200, { recoveryCodes: ["n1"] }));
    await recoverWithCode("CODE-1", { fetch: f });
    expect(call(f, 0).url).toBe("/auth/recovery");
    expect(call(f, 0).init.method).toBe("POST");
    expect(call(f, 0).body).toEqual({ code: "CODE-1" });
    await expect(regenerateRecoveryCodes({ fetch: f })).resolves.toEqual(["n1"]);
    expect(call(f, 1).url).toBe("/auth/recovery/regenerate");
    expectHardened(f);
  });

  it("redeemInvitation POSTs the token to /auth/invitations/redeem", async () => {
    const f = scripted(json(200, { userId: "u1" }), json(410, { error: "gone", code: "invitation_gone" }));
    await expect(redeemInvitation("tok", { fetch: f })).resolves.toEqual({ userId: "u1" });
    expect(call(f, 0).url).toBe("/auth/invitations/redeem");
    expect(call(f, 0).init.method).toBe("POST");
    expect(call(f, 0).body).toEqual({ token: "tok" });
    await expect(redeemInvitation("tok", { fetch: f })).rejects.toMatchObject({ status: 410 });
    expectHardened(f);
  });

  it("a 403 credential_cloned surfaces as AccessError with the code", async () => {
    const f = scripted(
      json(200, { challengeId: "ch", publicKey: {} }),
      json(403, { error: "cloned", code: "credential_cloned" }),
    );
    const err = (await loginWithPasskey({ fetch: f }).catch((e: unknown) => e)) as AccessError;
    expect(err).toBeInstanceOf(AccessError);
    expect(err.body.code).toBe("credential_cloned");
  });
});
