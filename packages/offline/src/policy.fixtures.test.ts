// The same table as crates/mbr-offline/tests/fixtures.rs, through the WASM build (SC-001).
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { describe, expect, it } from "vitest";
import table from "../../../crates/mbr-offline/fixtures/policy.json";
import type { SendOutcome } from "./generated";
import type { AttemptInit } from "./policy";
import { wasmPolicy } from "./wasm";
import type { OfflineWasm } from "./wasm-types";

const nodePkg = path.resolve(import.meta.dirname, "../wasm-node/mbr_offline.js");
const built = existsSync(nodePkg);
if (!built) console.warn(`[offline] ${nodePkg} missing: policy fixtures skipped; run make offline-wasm`);

const load = (): Promise<OfflineWasm> => Promise.resolve(createRequire(import.meta.url)(nodePkg) as OfflineWasm);

describe.skipIf(!built)("policy fixtures through WASM (needs make offline-wasm)", () => {
  it.each(table.classify)("classify: $name", async (c) => {
    const policy = wasmPolicy({ load, overrides: c.overrides as never });
    await policy.ready;
    expect(policy.classify(c.attempt as AttemptInit)).toEqual(c.expect as SendOutcome);
  });

  it("backoff", async () => {
    const policy = wasmPolicy({ load });
    await policy.ready;
    for (const c of table.backoff) expect(policy.backoffMs(c.failures, c.jitter), JSON.stringify(c)).toBe(c.delayMs);
  });

  it.each(table.limiter)("limiter: $name", async (c) => {
    const policy = wasmPolicy({ load });
    await policy.ready;
    const limiter = policy.limiter(c.config);
    const limits = Array.from(c.events).map((e) => {
      if (e === "s") limiter.success();
      else limiter.failure();
      return limiter.limit;
    });
    expect(limits).toEqual(c.limits);
  });

  it("timeout", async () => {
    const policy = wasmPolicy({ load });
    await policy.ready;
    for (const c of table.timeout) {
      expect(policy.chunkTimeoutMs(c.bytes, c.rate), JSON.stringify(c)).toBe(c.ms);
      expect(policy.starved(c.rate), JSON.stringify(c)).toBe(c.starved);
    }
  });

  it("crc32, whole and streamed", async () => {
    const policy = wasmPolicy({ load });
    await policy.ready;
    for (const c of table.crc) {
      const bytes = new TextEncoder().encode(c.text);
      expect(policy.crc32(bytes)).toBe(c.hex);
      const s = policy.crc32Stream();
      s.update(bytes.subarray(0, 3));
      s.update(bytes.subarray(3));
      expect(s.finish()).toBe(c.hex);
    }
  });

  it("uploadId", async () => {
    const policy = wasmPolicy({ load });
    await policy.ready;
    for (const c of table.uploadId) expect(policy.uploadId(c.key, c.size, c.modifiedMs, c.chunkSize)).toBe(c.id);
  });

  it("retryDelayMs uses Retry-After when it is longer than the backoff", async () => {
    const policy = wasmPolicy({ load });
    await policy.ready;
    const outcome: SendOutcome = { kind: "retry", afterMs: 60_000, network: false, reason: "429" };
    expect(policy.retryDelayMs(outcome, 0, 0)).toBe(60_000);
    expect(policy.retryDelayMs({ kind: "done" }, 3, 0)).toBe(0);
  });

  it("chunkPlan", async () => {
    const policy = wasmPolicy({ load });
    await policy.ready;
    expect(policy.chunkPlan(5_000_000, 1_048_576)).toEqual({ size: 5_000_000, chunkSize: 1_048_576, chunks: 5 });
  });
});

describe("wasmPolicy without a module", () => {
  it("rejects ready with the build hint, and retries the load next time", async () => {
    let calls = 0;
    const policy = wasmPolicy({
      load: () => {
        calls++;
        return import("./wasm-stub").then((m) => m.default()).then(() => ({}) as OfflineWasm);
      },
    });
    await expect(policy.ready).rejects.toThrow("run make offline-wasm");
    await expect(policy.ready).rejects.toThrow("run make offline-wasm");
    expect(calls).toBe(2);
    expect(() => policy.classify({})).toThrow("before `ready`");
  });
});
