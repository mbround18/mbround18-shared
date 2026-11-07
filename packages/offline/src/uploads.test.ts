import { describe, expect, it } from "vitest";
import type { UploadStatus } from "./generated";
import { memoryStore } from "./memory-store";
import type { AttemptInit } from "./policy";
import { FakeClock, scriptedPolicy } from "./testing";
import {
  createUploadQueue,
  httpUploadTransport,
  type Reply,
  type StoredFile,
  type UploadQueue,
  type UploadQueueOptions,
  type UploadTransport,
} from "./uploads";

type Op = "start" | "status" | "chunk" | "complete";
/** A scripted answer: facts to report instead of the real reply, `"offline"` to throw, `"hang"` to wait for abort. */
type Fault = AttemptInit | "offline" | "hang";

interface ServerUpload {
  status: UploadStatus;
  bytes: Map<number, Uint8Array>;
  polls: number;
}

/** An in-memory resumable server: one upload per `scope/name`, out-of-order chunks, scripted faults. */
function fakeServer(chunkSize = 4, storingPolls = 1) {
  const uploads = new Map<string, ServerUpload>();
  const faults: { op: Op; match?: (n: number) => boolean; fault: Fault }[] = [];
  const log: string[] = [];
  const ok = (body?: UploadStatus): Reply<UploadStatus> => ({
    facts: { status: 200, contentType: "application/json" },
    ...(body === undefined ? {} : { body: structuredClone(body) }),
  });
  const hang = (signal: AbortSignal): Promise<never> =>
    new Promise((_, reject) => {
      signal.addEventListener("abort", () => {
        reject(new Error("aborted"));
      });
    });
  async function fault<T>(op: Op, n: number, signal: AbortSignal): Promise<Reply<T> | undefined> {
    const i = faults.findIndex((f) => f.op === op && (f.match?.(n) ?? true));
    if (i < 0) return undefined;
    const [f] = faults.splice(i, 1);
    if (f === undefined) return undefined;
    if (f.fault === "offline") throw new Error("offline");
    if (f.fault === "hang") return hang(signal);
    return { facts: f.fault };
  }
  const byId = (id: string): ServerUpload => {
    for (const u of uploads.values()) if (u.status.id === id) return u;
    throw new Error(`no upload ${id}`);
  };
  const transport: UploadTransport = {
    async start(req, signal) {
      log.push(`start ${req.name}`);
      const f = await fault<UploadStatus>("start", 0, signal);
      if (f !== undefined) return f;
      const key = `${req.scope}/${req.name}`;
      let u = uploads.get(key);
      if (u === undefined) {
        const chunks = Math.max(1, Math.ceil(req.size / chunkSize));
        u = {
          status: {
            id: String(uploads.size + 1).padStart(24, "0"),
            key,
            storedKey: key,
            size: req.size,
            chunkSize,
            chunks,
            state: "receiving",
            error: null,
            skipped: false,
            received: [],
          },
          bytes: new Map(),
          polls: 0,
        };
        uploads.set(key, u);
      } else if (u.status.state === "done") {
        return ok({ ...u.status, skipped: true });
      }
      return ok(u.status);
    },
    async status(id, signal) {
      const f = await fault<UploadStatus>("status", 0, signal);
      if (f !== undefined) return f;
      const u = byId(id);
      if (u.status.state === "storing" && ++u.polls >= storingPolls) u.status.state = "done";
      return ok(u.status);
    },
    async chunk(id, n, body, crc, signal) {
      log.push(`chunk ${id.slice(-1)}:${String(n)}`);
      const f = await fault<never>("chunk", n, signal);
      if (f !== undefined) return f;
      const u = byId(id);
      expect(crc).toMatch(/^[0-9a-f]{8}$/);
      u.bytes.set(n, body);
      if (!u.status.received.includes(n)) u.status.received.push(n);
      return { facts: { status: 204 } };
    },
    async complete(id, signal) {
      log.push(`complete ${id.slice(-1)}`);
      const f = await fault<UploadStatus>("complete", 0, signal);
      if (f !== undefined) return f;
      const u = byId(id);
      u.status.state = storingPolls > 0 ? "storing" : "done";
      return ok(u.status);
    },
  };
  const text = (name: string, scope = "event"): string => {
    const u = uploads.get(`${scope}/${name}`);
    if (u === undefined) return "";
    const parts = [...u.bytes.entries()].sort(([a], [b]) => a - b).map(([, b]) => new TextDecoder().decode(b));
    return parts.join("");
  };
  return {
    transport,
    uploads,
    log,
    text,
    fail(op: Op, ...list: Fault[]) {
      for (const fault of list) faults.push({ op, fault });
    },
    failChunk(n: number, ...list: Fault[]) {
      for (const fault of list) faults.push({ op: "chunk", match: (m) => m === n, fault });
    },
  };
}

const file = (name: string, text: string, lastModified = 1): File => new File([text], name, { lastModified });

function harness(over: Partial<UploadQueueOptions> = {}, server = fakeServer()) {
  const clock = new FakeClock(1_700_000_000_000);
  const store = over.store ?? memoryStore();
  const options: UploadQueueOptions = {
    transport: server.transport,
    store,
    policy: scriptedPolicy({ retryMs: 1000 }),
    scope: "event",
    poll: 1500,
    ports: clock,
    ...over,
  };
  const queue = createUploadQueue(options);
  /** Advances time until the queue is idle (or gives up). */
  const drain = async (q: UploadQueue = queue, steps = 500): Promise<void> => {
    const flag = { done: false };
    void q.idle().then(() => {
      flag.done = true;
    });
    for (let i = 0; i < steps && !flag.done; i++) await clock.advance(1000);
    expect(flag.done).toBe(true);
  };
  const states = (q: UploadQueue = queue): Record<string, string> =>
    Object.fromEntries(q.items().map((i) => [i.name, i.state]));
  return { clock, store, queue, server, options, drain, states };
}

describe("upload queue", () => {
  it("sends every chunk, completes, waits while storing, then drops the device copy", async () => {
    const h = harness();
    await h.queue.add([file("a.txt", "hello world!")]);
    await h.drain();
    const [item] = h.queue.items();
    expect(item).toMatchObject({ state: "done", sent: 12, total: 12, key: "event/a.txt" });
    expect(h.server.text("a.txt")).toBe("hello world!");
    expect(h.server.log.filter((l) => l.startsWith("chunk"))).toHaveLength(3);
    expect(await h.store.list("files")).toEqual([]);
  });

  it("stores each file on the device before add resolves", async () => {
    const h = harness({ policy: { ...scriptedPolicy(), ready: new Promise<void>(() => undefined) } });
    await h.queue.add([file("a.txt", "abc"), file("b.txt", "defg")]);
    const stored = await h.store.list<StoredFile>("files");
    expect(stored.map((s) => s.deviceKey).sort()).toEqual(["event/a.txt|3|1", "event/b.txt|4|1"]);
  });

  it("ignores a file already in the queue", async () => {
    const h = harness({ policy: { ...scriptedPolicy(), ready: new Promise<void>(() => undefined) } });
    const [a] = await h.queue.add([file("a.txt", "abc")]);
    const [again] = await h.queue.add([file("a.txt", "abc")]);
    expect(again?.uid).toBe(a?.uid);
    expect(h.queue.items()).toHaveLength(1);
  });

  it("sends only the chunks the server lacks (resume from another device)", async () => {
    const server = fakeServer();
    const first = harness({}, server);
    server.failChunk(2, { status: 422, detail: "nope" });
    await first.queue.add([file("a.txt", "hello world!")]);
    await first.drain();
    expect(first.states()).toEqual({ "a.txt": "failed" });
    server.log.length = 0;
    const second = harness({}, server);
    await second.queue.add([file("a.txt", "hello world!", 2)]);
    await second.drain();
    expect(second.states()).toEqual({ "a.txt": "done" });
    expect(server.log.filter((l) => l.startsWith("chunk"))).toEqual(["chunk 1:2"]);
    expect(server.text("a.txt")).toBe("hello world!");
  });

  it("marks a file the server already has as skipped without sending it", async () => {
    const server = fakeServer();
    const first = harness({}, server);
    await first.queue.add([file("a.txt", "abcd")]);
    await first.drain();
    server.log.length = 0;
    const second = harness({}, server);
    await second.queue.add([file("a.txt", "abcd", 9)]);
    await second.drain();
    expect(second.queue.items()[0]).toMatchObject({ state: "skipped", sent: 4 });
    expect(server.log).toEqual(["start a.txt"]);
    expect(await second.store.list("files")).toEqual([]);
  });

  it("starts the smallest file first and works on at most `files` at once", async () => {
    const h = harness({ files: 2 });
    await h.queue.add([file("big.txt", "x".repeat(12)), file("mid.txt", "x".repeat(8)), file("small.txt", "x")]);
    await h.drain();
    expect(h.server.log.filter((l) => l.startsWith("start"))).toEqual(["start small.txt", "start mid.txt", "start big.txt"]);
    expect(Object.values(h.states())).toEqual(["done", "done", "done"]);
  });

  it("does not count network failures against the tries", async () => {
    const h = harness();
    h.server.failChunk(0, ...Array<Fault>(8).fill("offline"));
    h.server.fail("start", "offline", "offline", "offline", "offline");
    await h.queue.add([file("a.txt", "abcdefgh")]);
    await h.drain();
    expect(h.queue.items()[0]).toMatchObject({ state: "done", retries: 12 });
  });

  it("fails a chunk after five server refusals, keeps the device copy, and retries on request", async () => {
    const h = harness();
    h.server.failChunk(1, ...Array<Fault>(5).fill({ status: 503 }));
    await h.queue.add([file("a.txt", "abcdefgh")]);
    await h.drain();
    expect(h.queue.items()[0]).toMatchObject({ state: "failed", error: "503" });
    expect(await h.store.list("files")).toHaveLength(1);
    const uid = h.queue.items()[0]?.uid ?? 0;
    h.queue.retry(uid);
    await h.drain();
    expect(h.queue.items()[0]).toMatchObject({ state: "done" });
    expect(h.server.text("a.txt")).toBe("abcdefgh");
  });

  it("fails on a rejection with the server's reason", async () => {
    const h = harness();
    h.server.fail("start", { status: 422, detail: "file type not allowed" });
    await h.queue.add([file("a.exe", "MZ")]);
    await h.drain();
    expect(h.queue.items()[0]).toMatchObject({ state: "failed", error: "file type not allowed" });
    expect(h.queue.stats().rejected).toBe(1);
  });

  it("reports what the server failed to store", async () => {
    const server = fakeServer(4, 1);
    const h = harness({}, server);
    const status = server.transport.status.bind(server.transport);
    server.transport.status = async (id, signal) => {
      const r = await status(id, signal);
      return r.body === undefined ? r : { ...r, body: { ...r.body, state: "failed", error: "virus scan failed" } };
    };
    await h.queue.add([file("a.txt", "abcd")]);
    await h.drain();
    expect(h.queue.items()[0]).toMatchObject({ state: "failed", error: "virus scan failed" });
  });

  it("holds a file on 401 and resumes it on release", async () => {
    const h = harness();
    h.server.failChunk(1, { status: 401 });
    await h.queue.add([file("a.txt", "abcdefgh")]);
    await h.drain();
    expect(h.queue.items()[0]).toMatchObject({ state: "held", error: "unauthenticated" });
    expect(h.queue.stats().held).toBe(1);
    h.queue.release();
    await h.drain();
    expect(h.states()).toEqual({ "a.txt": "done" });
    expect(h.server.text("a.txt")).toBe("abcdefgh");
  });

  it("holds and releases one file by hand without resending what the server has", async () => {
    const h = harness({ parallel: 1, minParallel: 1, maxParallel: 1 });
    h.server.failChunk(1, "hang");
    await h.queue.add([file("a.txt", "abcdefghijkl")]);
    await h.clock.advance(0);
    const uid = h.queue.items()[0]?.uid ?? 0;
    h.queue.hold(uid);
    await h.drain();
    expect(h.states()).toEqual({ "a.txt": "held" });
    h.server.log.length = 0;
    h.queue.release(uid);
    await h.drain();
    expect(h.states()).toEqual({ "a.txt": "done" });
    expect(h.server.log.filter((l) => l.startsWith("chunk"))).toEqual(["chunk 1:1", "chunk 1:2"]);
  });

  it("starts nothing while paused", async () => {
    const h = harness();
    h.queue.pause();
    await h.queue.add([file("a.txt", "abcd")]);
    await h.drain();
    expect(h.states()).toEqual({ "a.txt": "queued" });
    h.queue.resume();
    await h.drain();
    expect(h.states()).toEqual({ "a.txt": "done" });
  });

  it("waits for `allowed` and asks again on recheck", async () => {
    let wifi = false;
    const h = harness({ allowed: (i) => wifi || i.size < 10 });
    await h.queue.add([file("photo.jpg", "abcd"), file("video.mp4", "x".repeat(20))]);
    await h.drain();
    expect(h.states()).toEqual({ "photo.jpg": "done", "video.mp4": "queued" });
    expect(h.queue.items()[1]?.waiting).toBe(true);
    wifi = true;
    h.queue.recheck();
    await h.drain();
    expect(h.states()).toEqual({ "photo.jpg": "done", "video.mp4": "done" });
  });

  it("retries a timed-out chunk without using up its tries", async () => {
    const h = harness({ policy: scriptedPolicy({ retryMs: 1000, floorBps: 1e9 }) });
    h.server.failChunk(1, ...Array<Fault>(6).fill("hang"));
    await h.queue.add([file("a.txt", "abcdefghijkl")]);
    await h.drain(h.queue, 2000);
    expect(h.queue.items()[0]).toMatchObject({ state: "done", retries: 6 });
  });

  it("starts no new file on a starved link while one is running", async () => {
    const h = harness({ files: 3, parallel: 1, minParallel: 1, maxParallel: 1, policy: scriptedPolicy({ floorBps: 1e9 }) });
    await h.queue.add([file("a.txt", "x".repeat(16))]);
    await h.clock.advance(0);
    await h.queue.add([file("b.txt", "x".repeat(17))]);
    await h.drain();
    const log = h.server.log;
    expect(log.indexOf("start b.txt")).toBeGreaterThan(log.indexOf("complete 1"));
  });

  it("restores stored files after a reload", async () => {
    const server = fakeServer();
    const h = harness({}, server);
    server.fail("start", "hang");
    await h.queue.add([file("a.txt", "abcdefgh")]);
    await h.clock.advance(0);
    h.queue.stop();
    const again = createUploadQueue(h.options);
    const restored = await again.restore();
    expect(restored.map((i) => i.name)).toEqual(["a.txt"]);
    await h.drain(again);
    expect(h.states(again)).toEqual({ "a.txt": "done" });
    expect(server.text("a.txt")).toBe("abcdefgh");
  });

  it("does nothing while the policy is unavailable", async () => {
    const h = harness({ policy: scriptedPolicy({ unavailable: true }) });
    await h.queue.add([file("a.txt", "abcd")]);
    await h.drain();
    expect(h.queue.stats().policy).toBe("unavailable");
    expect(h.states()).toEqual({ "a.txt": "queued" });
  });

  it("runs files through `prepare` and sends what it returns", async () => {
    const h = harness({ prepare: (f) => Promise.resolve(file(f.name, "small")) });
    await h.queue.add([file("a.jpg", "a much larger original")]);
    await h.drain();
    expect(h.queue.items()[0]).toMatchObject({ state: "done", size: 22, total: 5 });
    expect(h.server.text("a.jpg")).toBe("small");
  });
});

describe("httpUploadTransport", () => {
  const status: UploadStatus = {
    id: "a".repeat(24),
    key: "event/a.txt",
    storedKey: "event/a.txt",
    size: 4,
    chunkSize: 4,
    chunks: 1,
    state: "receiving",
    error: null,
    skipped: false,
    received: [],
  };
  const signal = new AbortController().signal;

  it("speaks the resumable protocol", async () => {
    const calls: { url: string; init: RequestInit | undefined }[] = [];
    const fetch: typeof globalThis.fetch = (url, init) => {
      calls.push({ url: url instanceof Request ? url.url : url.toString(), init });
      const body = init?.method === "PUT" ? null : JSON.stringify(status);
      return Promise.resolve(
        new Response(body, { status: body === null ? 204 : 200, headers: body === null ? {} : { "content-type": "application/json" } }),
      );
    };
    const t = httpUploadTransport("/api/uploads/", { fetch });
    const started = await t.start({ scope: "event", name: "a.txt", size: 4, modified: 1 }, signal);
    expect(started.body).toEqual(status);
    await t.chunk(status.id, 0, new Uint8Array([1, 2, 3, 4]), "b63cfbcd", signal);
    await t.complete(status.id, signal);
    await t.status(status.id, signal);
    expect(calls.map((c) => `${c.init?.method ?? ""} ${c.url}`)).toEqual([
      "POST /api/uploads/",
      `PUT /api/uploads/${status.id}/chunks/0`,
      `POST /api/uploads/${status.id}/complete`,
      `GET /api/uploads/${status.id}`,
    ]);
    expect(calls[1]?.init?.headers).toMatchObject({ "x-crc32": "b63cfbcd", "Content-Type": "application/octet-stream" });
    expect(calls[0]?.init?.credentials).toBe("same-origin");
  });

  it("reports a non-JSON success as a captive portal", async () => {
    const fetch: typeof globalThis.fetch = () =>
      Promise.resolve(new Response("<html>sign in</html>", { status: 200, headers: { "content-type": "text/html" } }));
    const reply = await httpUploadTransport("/u", { fetch }).start({ scope: "e", name: "a", size: 1, modified: 0 }, signal);
    expect(reply.body).toBeUndefined();
    const outcome = scriptedPolicy().classify({ ...reply.facts, expect: "json" });
    expect(reply.facts.contentType).toBe("text/html");
    expect(outcome.kind).not.toBe("rejected");
  });
});
