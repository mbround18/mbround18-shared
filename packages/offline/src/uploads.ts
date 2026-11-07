import type { DeviceStore } from "./device-store";
import type { HoldReason, UploadStatus } from "./generated";
import { Gate } from "./limiter";
import type { AttemptInit, Meter, Policy } from "./policy";
import { type Ports, realPorts } from "./ports";
import type { PolicyState, QueueStats, SendEvent } from "./stats";
import { exchange } from "./transport";

/** `POST /` body (contracts/resumable-http.md). */
export interface StartUpload {
  readonly scope: string;
  readonly name: string;
  readonly size: number;
  readonly modified: number;
}

/** What one request saw: facts for `classify`, and the parsed status on success. */
export interface Reply<T> {
  readonly facts: AttemptInit;
  readonly body?: T;
}

/** The resumable upload protocol. Each call throws on a network error or abort. */
export interface UploadTransport {
  start(req: StartUpload, signal: AbortSignal): Promise<Reply<UploadStatus>>;
  status(id: string, signal: AbortSignal): Promise<Reply<UploadStatus>>;
  chunk(id: string, n: number, body: Uint8Array, crc: string, signal: AbortSignal): Promise<Reply<never>>;
  complete(id: string, signal: AbortSignal): Promise<Reply<UploadStatus>>;
}

/** A picked file kept on the device until the server has it (FR-032). */
export interface StoredFile {
  /** `{scope}/{name}|{size}|{lastModified}`. */
  readonly deviceKey: string;
  readonly scope: string;
  readonly name: string;
  readonly size: number;
  readonly lastModified: number;
  readonly blob: Blob;
  readonly addedAt: number;
}

export type UploadItemState = "queued" | "preparing" | "uploading" | "storing" | "done" | "skipped" | "failed" | "held";

/** One file in the queue, as the UI sees it. */
export interface UploadItem {
  readonly uid: number;
  readonly deviceKey: string;
  readonly name: string;
  /** Bytes as picked. */
  readonly size: number;
  /** Bytes being sent (after `prepare`). */
  readonly total: number;
  /** Bytes the server has. */
  readonly sent: number;
  readonly state: UploadItemState;
  /** Why it failed or is held. */
  readonly error?: string;
  readonly uploadId?: string;
  /** Where the server stored it. */
  readonly key?: string;
  /** Requests that had to be sent again. */
  readonly retries: number;
  /** `allowed` said no; `recheck()` asks again. */
  readonly waiting: boolean;
  readonly addedAt: number;
}

export interface UploadQueueOptions {
  readonly transport: UploadTransport;
  readonly store: DeviceStore;
  readonly policy: Policy;
  /** Server-side folder for this queue's files, e.g. an event. */
  readonly scope: string;
  /** Files worked on at once. Default 3. */
  readonly files?: number;
  /** Chunks in flight across all files: start, floor, ceiling. Default 4, 1, 6. */
  readonly parallel?: number;
  readonly minParallel?: number;
  readonly maxParallel?: number;
  /** How often to ask whether a `storing` upload is done, ms. Default 1500. */
  readonly poll?: number;
  /** Timeout for start, status and complete, ms. Default 30 s. */
  readonly requestTimeoutMs?: number;
  /** Turns a picked file into what is sent (e.g. a smaller JPEG); gets the rate in B/s or `null`. */
  readonly prepare?: (file: File, rateBps: number | null) => Promise<File>;
  /** Whether a file may be sent now (e.g. videos only on Wi-Fi); call `recheck()` when it may change. */
  readonly allowed?: (item: UploadItem) => boolean;
  readonly ports?: Ports;
}

export interface UploadQueue {
  /** Copies the files to the device store, then queues them. */
  readonly add: (files: Iterable<File>) => Promise<UploadItem[]>;
  /** Queues stored files not yet in the queue (after a reload). */
  readonly restore: () => Promise<UploadItem[]>;
  readonly pause: () => void;
  readonly resume: () => void;
  /** Stops one file, keeping what the server has. */
  readonly hold: (uid: number) => void;
  /** Resumes one held file, or every held file. */
  readonly release: (uid?: number) => void;
  /** Asks `allowed` again, and retries a policy that failed to load. */
  readonly recheck: () => void;
  /** Tries a failed file again. */
  readonly retry: (uid: number) => void;
  /** Drops done and skipped files from the list. */
  readonly clearFinished: () => void;
  /** Resolves when no file is in progress and none can start now. */
  readonly idle: () => Promise<void>;
  readonly items: () => readonly UploadItem[];
  readonly stats: () => QueueStats;
  /** Called after every change; returns the unsubscribe. */
  readonly subscribe: (fn: (stats: QueueStats) => void) => () => void;
  /** Called after each classified request (chunks carry their bytes); returns the unsubscribe. */
  readonly onSend: (fn: (event: SendEvent) => void) => () => void;
  /** Chunks allowed in flight now (the AIMD limit). */
  readonly parallel: () => number;
  /** Aborts everything in flight. Stored files stay for `restore()`. */
  readonly stop: () => void;
}

type Mutable<T> = { -readonly [K in keyof T]: T[K] };

interface Entry {
  item: Mutable<UploadItem>;
  file: File;
  run?: AbortController | undefined;
  held?: "user" | HoldReason | undefined;
}

/** The file's run stopped (held, paused away, no longer allowed); it goes back to the queue. */
class Stopped extends Error {
  override readonly name = "Stopped";
}

/** Retrying won't help: the file fails with this message. */
class Refused extends Error {
  override readonly name = "Refused";
}

const FINISHED: readonly UploadItemState[] = ["done", "skipped", "failed"];
const ACTIVE: readonly UploadItemState[] = ["preparing", "uploading", "storing"];

/** The resumable upload queue (contracts/offline-ts.md, research R12). */
export function createUploadQueue(options: UploadQueueOptions): UploadQueue {
  const { transport, store, policy, scope } = options;
  const ports = options.ports ?? realPorts;
  const files = options.files ?? 3;
  const poll = options.poll ?? 1500;
  const requestTimeoutMs = options.requestTimeoutMs ?? 30_000;
  const listeners = new Set<(s: QueueStats) => void>();
  const sendListeners = new Set<(e: SendEvent) => void>();
  let entries: Entry[] = [];
  let nextUid = 1;
  let running = 0;
  let paused = false;
  let stopped = false;
  let policyState: PolicyState = "loading";
  const wake: (() => void)[] = [];
  let gate: Gate | undefined;
  let meter: Meter | undefined;
  let itemsSnapshot: readonly UploadItem[] = [];
  let statsSnapshot: QueueStats;

  const now = (): number => ports.clock.now();
  const rate = (): number | null => meter?.rate(now()) ?? null;

  function snapshotStats(): QueueStats {
    const unfinished = entries.filter((e) => !FINISHED.includes(e.item.state));
    const oldest = unfinished.reduce((m, e) => Math.min(m, e.item.addedAt), Number.POSITIVE_INFINITY);
    return {
      pending: unfinished.filter((e) => e.item.state !== "held" && !e.item.waiting).length,
      held: unfinished.filter((e) => e.item.state === "held" || e.item.waiting).length,
      rejected: entries.filter((e) => e.item.state === "failed").length,
      oldestAgeMs: Number.isFinite(oldest) ? Math.max(0, now() - oldest) : 0,
      sending: running,
      rateBps: rate(),
      parallel: gate?.limit ?? options.parallel ?? 4,
      policy: policyState,
    };
  }

  statsSnapshot = snapshotStats();

  function changed(): void {
    itemsSnapshot = entries.map((e) => ({ ...e.item }));
    statsSnapshot = snapshotStats();
    for (const fn of listeners) fn(statsSnapshot);
  }

  function wakeAll(): void {
    for (const w of wake.splice(0)) w();
  }

  /** Aborts after `ms` on the queue's clock, unless cancelled. */
  function deadline(ms: number): { readonly signal: AbortSignal; readonly cancel: () => void } {
    const fire = new AbortController();
    const cancel = new AbortController();
    ports.sleep(ms, cancel.signal).then(
      () => {
        fire.abort(new DOMException("timed out", "TimeoutError"));
      },
      () => undefined,
    );
    return {
      signal: fire.signal,
      cancel: () => {
        cancel.abort();
      },
    };
  }

  /**
   * Calls `op` until the policy says done. Server-side retries count against `tries`; network
   * failures and timeouts don't. A hold stops the whole file.
   */
  async function persist<T>(
    entry: Entry,
    stop: AbortSignal,
    op: (signal: AbortSignal) => Promise<Reply<T>>,
    tries: number,
    timeoutMs: () => number,
    gated = false,
    bytes = 0,
  ): Promise<Reply<T>> {
    let failures = 0;
    let refusals = 0;
    for (;;) {
      while (paused && !stop.aborted) await new Promise<void>((r) => wake.push(r));
      if (stop.aborted) throw new Stopped();
      if (gated && gate !== undefined) await gate.acquire(stop).catch(() => Promise.reject(new Stopped()));
      const timer = deadline(timeoutMs());
      let reply: Reply<T> | undefined;
      let facts: AttemptInit;
      try {
        reply = await op(AbortSignal.any([stop, timer.signal]));
        facts = reply.facts;
      } catch {
        facts = timer.signal.aborted ? { status: null, timedOut: true, starved: policy.starved(rate()) } : { status: null };
      } finally {
        timer.cancel();
      }
      if (aborted(stop)) {
        if (gated) gate?.release(true); // being held is not the network's fault
        throw new Stopped();
      }
      const outcome = policy.classify({ ...facts, nowMs: now() });
      if (gated) gate?.release(outcome.kind === "done");
      for (const fn of sendListeners) fn({ outcome: outcome.kind, bytes: outcome.kind === "done" ? bytes : 0 });
      switch (outcome.kind) {
        case "done":
          if (reply === undefined) throw new Refused("no response");
          return reply;
        case "rejected":
          throw new Refused(outcome.reason);
        case "hold":
          entry.held = outcome.reason;
          entry.item.error = outcome.detail ?? outcome.reason;
          entry.run?.abort();
          throw new Stopped();
        case "retry":
          if (!outcome.network && ++refusals >= tries) throw new Refused(outcome.reason);
          failures++;
          entry.item.retries++;
          changed();
          await ports
            .sleep(policy.retryDelayMs(outcome, failures, ports.random()), stop)
            .catch(() => Promise.reject(new Stopped()));
      }
    }
  }

  function body<T>(reply: Reply<T>): T {
    if (reply.body === undefined) throw new Refused("the server sent no status");
    return reply.body;
  }

  async function sendChunk(entry: Entry, stop: AbortSignal, file: File, status: UploadStatus, n: number): Promise<void> {
    const start = n * status.chunkSize;
    const len = Math.min(status.chunkSize, status.size - start);
    // Read lazily, so a large video never sits in memory all at once.
    let bytes: Uint8Array | undefined;
    let crc = "";
    await persist(
      entry,
      stop,
      async (signal) => {
        if (bytes === undefined) {
          bytes = new Uint8Array(await file.slice(start, start + len).arrayBuffer());
          crc = policy.crc32(bytes);
        }
        return transport.chunk(status.id, n, bytes, crc, signal);
      },
      5,
      () => policy.chunkTimeoutMs(len, rate()),
      true,
      len,
    );
    meter?.add(now(), len);
    entry.item.sent += len;
    changed();
  }

  async function run(entry: Entry, stop: AbortSignal): Promise<void> {
    const { item } = entry;
    const request = (): number => requestTimeoutMs;
    const file = options.prepare === undefined ? entry.file : await options.prepare(entry.file, rate());
    if (stop.aborted) throw new Stopped();
    item.total = file.size;
    const req: StartUpload = { scope, name: entry.file.name, size: file.size, modified: entry.file.lastModified };
    let status = body(await persist(entry, stop, (s) => transport.start(req, s), 3, request));
    item.uploadId = status.id;
    item.key = status.storedKey;
    if (status.skipped) {
      item.sent = item.total;
      item.state = "skipped";
      return;
    }
    if (status.state !== "done") {
      item.state = "uploading";
      const have = new Set(status.received);
      const length = (n: number): number => Math.min(status.chunkSize, status.size - n * status.chunkSize);
      item.sent = [...have].reduce((s, n) => s + length(n), 0);
      changed();
      const missing = Array.from({ length: status.chunks }, (_, n) => n).filter((n) => !have.has(n));
      let failure: Error | undefined;
      const current = status;
      await Promise.all(
        missing.map((n) =>
          sendChunk(entry, stop, file, current, n).catch((e: unknown) => {
            if (e instanceof Stopped || failure !== undefined) return;
            failure = e instanceof Error ? e : new Error(String(e));
            entry.run?.abort(); // the file has failed: stop its other chunks
          }),
        ),
      );
      if (failure !== undefined) throw failure;
      if (aborted(stop)) throw new Stopped();
      item.state = "storing";
      changed();
      status = body(await persist(entry, stop, (s) => transport.complete(current.id, s), 3, request));
      while (status.state === "storing" || status.state === "receiving") {
        await ports.sleep(poll, stop).catch(() => Promise.reject(new Stopped()));
        status = body(await persist(entry, stop, (s) => transport.status(current.id, s), 3, request));
      }
      if (status.state === "failed") throw new Refused(status.error ?? "the server could not store the file");
    }
    item.sent = item.total;
    item.state = "done";
  }

  async function start(entry: Entry): Promise<void> {
    const { item } = entry;
    const controller = new AbortController();
    entry.run = controller;
    item.state = "preparing";
    changed();
    try {
      await run(entry, controller.signal);
      await store.delete("files", item.deviceKey);
    } catch (e) {
      if (e instanceof Stopped) {
        item.state = entry.held === undefined ? "queued" : "held";
      } else {
        item.state = "failed";
        item.error = e instanceof Error ? e.message : String(e);
      }
    } finally {
      entry.run = undefined;
      running--;
      changed();
      pump();
    }
  }

  function pump(): void {
    if (policyState === "loading") {
      policy.ready.then(
        () => {
          if (policyState !== "loading") return;
          policyState = "ready";
          gate ??= new Gate(
            policy.limiter({ start: options.parallel ?? 4, min: options.minParallel ?? 1, max: options.maxParallel ?? 6 }),
          );
          meter ??= policy.meter();
          changed();
          pump();
        },
        () => {
          policyState = "unavailable";
          changed();
        },
      );
      return;
    }
    while (!stopped && !paused && policyState === "ready" && running < files) {
      // On a starved link, more files only split the trickle further.
      if (running > 0 && policy.starved(rate())) return;
      let next: Entry | undefined;
      for (const e of entries) {
        if (e.item.state !== "queued" || e.item.waiting) continue;
        if (next === undefined || e.item.size < next.item.size) next = e; // smallest first
      }
      if (next === undefined) return;
      running++;
      void start(next);
    }
  }

  function find(uid: number): Entry | undefined {
    return entries.find((e) => e.item.uid === uid);
  }

  function enqueue(record: StoredFile, file: File): Entry {
    const item: Mutable<UploadItem> = {
      uid: nextUid++,
      deviceKey: record.deviceKey,
      name: record.name,
      size: record.size,
      total: record.size,
      sent: 0,
      state: "queued",
      retries: 0,
      waiting: false,
      addedAt: record.addedAt,
    };
    item.waiting = !(options.allowed?.(item) ?? true);
    const entry: Entry = { item, file };
    entries.push(entry);
    return entry;
  }

  const queued = (key: string): Entry | undefined =>
    entries.find((e) => e.item.deviceKey === key && !FINISHED.includes(e.item.state));

  const snapshot = (list: Entry[]): UploadItem[] => list.map((e) => ({ ...e.item }));

  return {
    async add(picked) {
      const added: Entry[] = [];
      for (const file of picked) {
        const record: StoredFile = {
          deviceKey: `${scope}/${file.name}|${String(file.size)}|${String(file.lastModified)}`,
          scope,
          name: file.name,
          size: file.size,
          lastModified: file.lastModified,
          blob: file,
          addedAt: now(),
        };
        const existing = queued(record.deviceKey);
        if (existing !== undefined) {
          added.push(existing);
          continue;
        }
        await store.put("files", record);
        added.push(enqueue(record, file));
      }
      changed();
      pump();
      return snapshot(added);
    },
    async restore() {
      const added: Entry[] = [];
      for (const record of await store.list<StoredFile>("files")) {
        if (queued(record.deviceKey) !== undefined) continue;
        const file =
          record.blob instanceof File
            ? record.blob
            : new File([record.blob], record.name, { lastModified: record.lastModified });
        added.push(enqueue(record, file));
      }
      changed();
      pump();
      return snapshot(added);
    },
    pause() {
      paused = true;
      changed();
    },
    resume() {
      paused = false;
      wakeAll();
      changed();
      pump();
    },
    hold(uid) {
      const e = find(uid);
      if (e === undefined || !(e.item.state === "queued" || ACTIVE.includes(e.item.state))) return;
      e.held = "user";
      if (e.run === undefined) e.item.state = "held";
      e.run?.abort();
      wakeAll();
      changed();
    },
    release(uid) {
      for (const e of uid === undefined ? entries : entries.filter((x) => x.item.uid === uid)) {
        if (e.held === undefined) continue;
        e.held = undefined;
        delete e.item.error;
        if (e.item.state === "held") e.item.state = "queued";
      }
      changed();
      pump();
    },
    recheck() {
      if (policyState === "unavailable") policyState = "loading";
      for (const e of entries) {
        if (FINISHED.includes(e.item.state) || e.item.state === "storing") continue;
        e.item.waiting = !(options.allowed?.(e.item) ?? true);
        if (e.item.waiting) e.run?.abort();
      }
      wakeAll();
      changed();
      pump();
    },
    retry(uid) {
      const e = find(uid);
      if (e?.item.state !== "failed") return;
      e.item.state = "queued";
      delete e.item.error;
      changed();
      pump();
    },
    clearFinished() {
      entries = entries.filter((e) => e.item.state !== "done" && e.item.state !== "skipped");
      changed();
    },
    async idle() {
      const busy = (): boolean =>
        running > 0 ||
        (!paused &&
          policyState !== "unavailable" &&
          entries.some((e) => e.item.state === "queued" && !e.item.waiting));
      while (!stopped && busy()) {
        await new Promise<void>((resolve) => {
          const off = (): void => {
            listeners.delete(once);
            resolve();
          };
          const once = (): void => {
            off();
          };
          listeners.add(once);
        });
      }
    },
    items: () => itemsSnapshot,
    stats: () => statsSnapshot,
    subscribe(fn) {
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
    onSend(fn) {
      sendListeners.add(fn);
      return () => {
        sendListeners.delete(fn);
      };
    },
    parallel: () => gate?.limit ?? options.parallel ?? 4,
    stop() {
      stopped = true;
      for (const e of entries) e.run?.abort();
      wakeAll();
    },
  };
}

/** The resumable protocol over `fetch` (contracts/resumable-http.md), mounted at `base`. */
export function httpUploadTransport(base: string, opts: { readonly fetch?: typeof fetch } = {}): UploadTransport {
  const root = base.replace(/\/+$/, "");
  const doFetch = (...args: Parameters<typeof fetch>): Promise<Response> => (opts.fetch ?? globalThis.fetch)(...args);
  const json = async (url: string, init: Omit<RequestInit, "headers"> & { headers: Record<string, string> }): Promise<Reply<UploadStatus>> => {
    const { facts, response } = await exchange(doFetch, url, init, "json");
    if (!response.ok || !(facts.contentType ?? "").includes("json")) return { facts };
    try {
      return { facts, body: (await response.json()) as UploadStatus };
    } catch {
      return { facts: { ...facts, contentType: null } }; // classify: not the JSON we expected
    }
  };
  const id = (s: string): string => encodeURIComponent(s);
  return {
    start: (req, signal) =>
      // No trailing slash: axum serves a nested `/` route at the mount path itself.
      json(root, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(req), signal }),
    status: (upload, signal) => json(`${root}/${id(upload)}`, { method: "GET", headers: {}, signal }),
    async chunk(upload, n, bytes, crc, signal) {
      const { facts } = await exchange(
        doFetch,
        `${root}/${id(upload)}/chunks/${String(n)}`,
        {
          method: "PUT",
          headers: { "Content-Type": "application/octet-stream", "x-crc32": crc },
          body: bytes as Uint8Array<ArrayBuffer>,
          signal,
        },
        "none",
      );
      return { facts };
    },
    complete: (upload, signal) => json(`${root}/${id(upload)}/complete`, { method: "POST", headers: {}, signal }),
  };
}

/** Re-reads `signal.aborted` after an `await` (the compiler narrows the property). */
function aborted(signal: AbortSignal): boolean {
  return signal.aborted;
}
