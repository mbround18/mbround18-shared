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

test("a 50 MB file arrives intact through ~30% chunk failures and parallelism settles (SC-003)", async ({ page }, info) => {
  test.setTimeout(180_000);
  const size = 50_000_000;
  const bytes = generated(size, 0x9e3779b9);
  const name = `big-${info.testId}.bin`;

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

  // Sample the AIMD limit every 250 ms until the file is done.
  const item = page.getByTestId("upload").filter({ hasText: name });
  const samples: { at: number; parallel: number }[] = [];
  for (;;) {
    const state = await item.getAttribute("data-state");
    const text = (await page.getByTestId("parallel").textContent()) ?? "";
    samples.push({ at: Date.now(), parallel: Number.parseInt(text, 10) });
    if (state === "done") break;
    expect(state, await item.textContent() ?? "").not.toBe("failed");
    await page.waitForTimeout(250);
  }
  expect(aborted).toBeGreaterThan(0);

  // Over the second half of the run the limit settles: at least 90% of samples within ±1 of the
  // median, and none at the ceiling (AIMD still probes upward now and then). A local 50 MB upload
  // takes ~15 s, so "the last 10 s" would include the start-up.
  const start = samples[0]?.at ?? 0;
  const end = samples[samples.length - 1]?.at ?? 0;
  const tail = samples.filter((s) => s.at >= (start + end) / 2).map((s) => s.parallel);
  const median = [...tail].sort((a, b) => a - b)[Math.floor(tail.length / 2)] ?? 0;
  const steady = tail.filter((p) => Math.abs(p - median) <= 1).length;
  expect(steady / tail.length, JSON.stringify(tail)).toBeGreaterThanOrEqual(0.9);
  expect(Math.max(...tail)).toBeLessThan(6);

  // The server's copy has the same CRC-32 as the bytes we generated.
  const key = await item.getAttribute("data-key");
  expect(key).not.toBeNull();
  const res = await page.request.get(`/api/uploads-crc32?key=${encodeURIComponent(key ?? "")}`, {
    headers: { "x-requested-with": "e2e" },
  });
  expect(res.ok()).toBe(true);
  expect(await res.json()).toEqual({ size, crc32: crc32(bytes).toString(16).padStart(8, "0") });
});
