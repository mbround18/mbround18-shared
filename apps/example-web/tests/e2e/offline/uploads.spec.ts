import { crc32 } from "node:zlib";
import { expect, test } from "@playwright/test";

/** 50 MB of deterministic bytes (xorshift32), so every chunk differs. */
function generated(size: number, seed: number): Buffer {
  const bytes = Buffer.alloc(size);
  let x = seed;
  for (let i = 0; i < size; i += 4) {
    x ^= x << 13;
    x ^= x >>> 17;
    x ^= x << 5;
    bytes.writeUInt32LE(x >>> 0, i);
  }
  return bytes;
}

/** mulberry32: a seeded PRNG, so the same chunk requests fail on every run. */
function prng(seed: number): () => number {
  let a = seed;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

test("a 50 MB file arrives intact through ~30% chunk failures, which lower the parallelism (SC-003)", async ({ page }, info) => {
  test.setTimeout(180_000);
  const size = 50_000_000;
  const bytes = generated(size, 0x9e3779b9);
  // A name per attempt: the server skips a file it already has, so a retry must send another one.
  const name = `big-${info.testId}-${String(info.retry)}.bin`;

  const random = prng(14);
  let aborted = 0;
  await page.route("**/api/uploads/*/chunks/*", (route) => {
    if (random() < 0.3) {
      aborted++;
      return route.abort("connectionreset");
    }
    return route.continue();
  });

  await page.goto("/");
  await expect(page.getByTestId("display-name")).toBeVisible(); // signed in
  await page.getByRole("link", { name: "Offline" }).click();
  await page.getByLabel("Files").setInputFiles({ name, mimeType: "application/octet-stream", buffer: bytes });

  // Sample the AIMD limit until the file is done. Every failure halves it, so it has to go below
  // the starting 4. How it settles over a long run is tested without a clock, in
  // crates/mbr-offline/tests/limiter.rs.
  const item = page.getByTestId("upload").filter({ hasText: name });
  const limits: number[] = [];
  for (;;) {
    const state = await item.getAttribute("data-state");
    limits.push(Number.parseInt((await page.getByTestId("parallel").textContent()) ?? "", 10));
    if (state === "done") break;
    expect(["failed", "skipped"], (await item.textContent()) ?? "").not.toContain(state);
    await page.waitForTimeout(250);
  }
  expect(aborted).toBeGreaterThan(0);
  expect(Math.min(...limits), JSON.stringify(limits)).toBeLessThan(4);

  // The server's copy has the same CRC-32 as the bytes we generated.
  const key = await item.getAttribute("data-key");
  expect(key).not.toBeNull();
  const res = await page.request.get(`/api/uploads-crc32?key=${encodeURIComponent(key ?? "")}`, {
    headers: { "x-requested-with": "e2e" },
  });
  expect(res.ok()).toBe(true);
  expect(await res.json()).toEqual({ size, crc32: crc32(bytes).toString(16).padStart(8, "0") });
});
