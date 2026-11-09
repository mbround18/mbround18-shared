// encounterMutation and read through the WASM build (needs `make capture-wasm`).
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { encounterMutation } from "./mutation";
import { encounterKey, read } from "./read";
import type { CaptureWasm } from "./wasm-types";

const nodePkg = path.resolve(import.meta.dirname, "../wasm-node/mbr_capture.js");
const built = existsSync(nodePkg);
if (!built) console.warn(`[capture] ${nodePkg} missing: WASM tests skipped; run make capture-wasm`);

const load = (): Promise<CaptureWasm> => Promise.resolve(createRequire(import.meta.url)(nodePkg) as CaptureWasm);
const tenant = "0190d3a4-1c2b-7d3e-8f40-5a6b7c8d9e0f";
const context = { kind: "gathering", id: "sema-2026" };
const clientId = "01890a5d-ac96-774b-bcce-b302099a8057";

describe.skipIf(!built)("through WASM (needs make capture-wasm)", () => {
  it("reads an issuer badge", async () => {
    const r = await read("1001$X$Ada$Lovelace$Engines", { load });
    expect(r.format).toBeDefined();
  });

  it("the mutation key is encounterKey, for key and idempotencyKey", async () => {
    const raw = "1001$X$Ada$Lovelace$Engines";
    const m = await encounterMutation({ tenant, clientId, context, raw, occurred_at: "2026-11-08T10:00:00Z" }, { load });
    const key = await encounterKey({ tenant, context, raw, clientId }, { load });
    expect(key).toMatch(new RegExp(`^enc:${tenant}:gathering:sema-2026:[0-9a-f]{64}$`));
    expect(m.kind).toBe("encounter");
    expect(m.key).toBe(key);
    expect(m.idempotencyKey).toBe(key);
  });

  it("the payload is FR-306's: no tenant, no client id", async () => {
    const m = await encounterMutation(
      { tenant, clientId, context, raw: "X", name: "Ada", organization: "Engines", occurred_at: "2026-11-08T10:00:00Z" },
      { load },
    );
    expect(m.payload).toEqual({ context, raw: "X", name: "Ada", organization: "Engines", occurred_at: "2026-11-08T10:00:00Z" });
  });

  it("no raw value: the key is the client id (FR-305)", async () => {
    const m = await encounterMutation({ tenant, clientId, context, name: "Ada", occurred_at: "2026-11-08T10:00:00Z" }, { load });
    expect(m.key).toBe(`enc:client:${clientId}`);
  });

  it("makes a UUID v7 client id when none is given", async () => {
    const a = await encounterMutation({ tenant, context, name: "Ada", occurred_at: "2026-11-08T10:00:00Z" }, { load });
    expect(a.key).toMatch(/^enc:client:[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-/);
  });

  it("rejects a bad tenant with the server's message", async () => {
    await expect(encounterKey({ tenant: "not-a-tenant", context, clientId }, { load })).rejects.toThrow(/tenant/);
  });
});
