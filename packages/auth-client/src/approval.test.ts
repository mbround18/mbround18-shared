import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Mock } from "vitest";
import { startAuthentication } from "@simplewebauthn/browser";

import { APPROVAL_HEADER, withApproval } from "./approval";

vi.mock("@simplewebauthn/browser", () => ({
  startAuthentication: vi.fn(() => Promise.resolve({ id: "cred", type: "public-key" })),
}));

const auth = startAuthentication as unknown as Mock;

function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

const required = () =>
  json(403, {
    error: "This action needs passkey approval.",
    code: "approval_required",
    approval: {
      challengeId: "ch-1",
      mode: "request",
      expiresAt: "2026-11-24T00:02:00Z",
      publicKey: { challenge: "abc", rpId: "app.example" },
    },
  });

function decode(header: string): unknown {
  const b64 = header.replace(/-/g, "+").replace(/_/g, "/");
  return JSON.parse(atob(b64.padEnd(Math.ceil(b64.length / 4) * 4, "=")));
}

beforeEach(() => {
  auth.mockClear();
  auth.mockImplementation(() => Promise.resolve({ id: "cred", type: "public-key" }));
});

describe("withApproval", () => {
  it("returns a response that needs no approval untouched", async () => {
    const send = vi.fn(() => Promise.resolve(json(200, { ok: true })));
    const res = await withApproval(send);
    expect(send).toHaveBeenCalledTimes(1);
    expect(auth).not.toHaveBeenCalled();
    expect(res).toBeInstanceOf(Response);
    expect(await (res as Response).json()).toEqual({ ok: true });
  });

  it("prompts for a passkey and retries with the approval header", async () => {
    const seen: Headers[] = [];
    const send = vi.fn((headers: Headers) => {
      seen.push(headers);
      return Promise.resolve(seen.length === 1 ? required() : json(200, { deployed: 7 }));
    });
    const res = await withApproval(send);
    expect(send).toHaveBeenCalledTimes(2);
    expect(auth).toHaveBeenCalledWith({ optionsJSON: { challenge: "abc", rpId: "app.example" } });
    expect(seen[0]?.has(APPROVAL_HEADER)).toBe(false);
    const header = seen[1]?.get(APPROVAL_HEADER) ?? "";
    expect(header).toMatch(/^[A-Za-z0-9_-]+$/);
    expect(decode(header)).toEqual({ challengeId: "ch-1", credential: { id: "cred", type: "public-key" } });
    expect(await (res as Response).json()).toEqual({ deployed: 7 });
  });

  it("reports a dismissed prompt as cancelled without retrying", async () => {
    auth.mockImplementation(() => Promise.reject(Object.assign(new Error("no"), { name: "NotAllowedError" })));
    const send = vi.fn(() => Promise.resolve(required()));
    await expect(withApproval(send)).resolves.toEqual({ cancelled: true });
    expect(send).toHaveBeenCalledTimes(1);
  });

  it("rethrows other WebAuthn failures", async () => {
    auth.mockImplementation(() => Promise.reject(new TypeError("boom")));
    await expect(withApproval(() => Promise.resolve(required()))).rejects.toThrow("boom");
  });

  it("passes other 403s through with the body still readable", async () => {
    for (const body of [
      { error: "Forbidden.", code: "forbidden" },
      { error: "Register a passkey first.", code: "passkey_required", registerUrl: "/auth/passkeys/register/start" },
    ]) {
      const res = (await withApproval(() => Promise.resolve(json(403, body)))) as Response;
      expect(res.status).toBe(403);
      expect(await res.json()).toEqual(body);
    }
    const text = (await withApproval(() => Promise.resolve(new Response("nope", { status: 403 })))) as Response;
    expect(await text.text()).toBe("nope");
    expect(auth).not.toHaveBeenCalled();
  });

  it("returns the retry's rejection instead of looping", async () => {
    const send = vi.fn(() => Promise.resolve(required()));
    const res = (await withApproval(send)) as Response;
    expect(send).toHaveBeenCalledTimes(2);
    expect(res.status).toBe(403);
  });
});
