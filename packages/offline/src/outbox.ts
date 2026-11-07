import type { DeviceStore } from "./device-store";
import type { HoldReason, SendOutcome } from "./generated";
import { uuidv7 } from "./id";
import type { Lock } from "./lock";
import type { AttemptInit, Policy } from "./policy";
import { type Ports, realPorts } from "./ports";
import type { PolicyState, QueueStats, SendEvent } from "./stats";
import type { Sender } from "./transport";

/** One queued mutation (data-model.md). */
export interface OutboxItem<P> {
  /** UUID v7, made on the device. */
  readonly id: string;
  /** Order within the outbox. */
  readonly seq: number;
  /** FIFO group: an item waits for earlier items with the same key. */
  readonly key: string;
  readonly kind: string;
  readonly payload: P;
  /** Sent as `Idempotency-Key`: caller-derived, or `id`. */
  readonly idempotencyKey: string;
  /** The app's contract hash when the item was made (012). */
  readonly contract?: string;
  readonly createdAt: number;
  /** Server-side failures (network failures don't count). */
  readonly attempts: number;
  readonly lastError?: string;
  readonly state: "pending" | "held";
  readonly hold?: { readonly reason: HoldReason; readonly detail: string | null };
}

/** An item the server refused, kept until dismissed (FR-023). */
export interface RejectedItem<P> extends OutboxItem<P> {
  readonly rejectedAt: number;
  readonly status: number;
  readonly code: string | null;
  readonly reason: string;
}

export interface EnqueueInput<P> {
  readonly key: string;
  readonly kind: string;
  readonly payload: P;
  /** Content-derived key (e.g. a lead's natural key); default the item's `id`. */
  readonly idempotencyKey?: string;
}

export interface OutboxOptions<P> {
  /** Names the lock and the broadcast channel. */
  readonly name: string;
  readonly store: DeviceStore;
  readonly policy: Policy;
  readonly lock: Lock;
  readonly send: Sender<P>;
  /** The running app's 012 contract hash; items made under another hash are held. */
  readonly contract?: string;
  /** Flush every this many ms; 0 disables. Default 20 s. */
  readonly interval?: number;
  /** The app's veto (signed out, no consent, ...): `false` holds the item. */
  readonly allowed?: (item: OutboxItem<P>) => boolean;
  readonly ports?: Ports;
  /** Listens for `online`; default `window` when there is one. */
  readonly window?: EventTarget | null;
  /** Listens for `visibilitychange`; default `document` when there is one. */
  readonly document?: (EventTarget & { readonly visibilityState: DocumentVisibilityState }) | null;
  /** Tell other tabs to refresh their counts. Default true where `BroadcastChannel` exists. */
  readonly broadcast?: boolean;
}

export interface Outbox<P> {
  /** Persists the item (one store write), then schedules a flush. Never waits on the policy. */
  readonly enqueue: (input: EnqueueInput<P>) => Promise<OutboxItem<P>>;
  /** One send pass under the lock; resolves when it ends. */
  readonly flush: () => Promise<void>;
  readonly stats: () => QueueStats;
  /** Called after every change; returns the unsubscribe. */
  readonly subscribe: (fn: (stats: QueueStats) => void) => () => void;
  /** Called after each classified send; returns the unsubscribe. */
  readonly onSend: (fn: (event: SendEvent) => void) => () => void;
  readonly items: () => Promise<OutboxItem<P>[]>;
  readonly rejected: () => Promise<RejectedItem<P>[]>;
  readonly dismiss: (id: string) => Promise<void>;
  /** Re-evaluate held items (all, or those held for `reason`), e.g. after sign-in. */
  readonly release: (reason?: HoldReason) => Promise<void>;
  /** Sign-out: deletes everything. Throws `UnsentItemsError` unless `confirm` when items are unsent. */
  readonly clear: (options?: { readonly confirm?: boolean }) => Promise<void>;
  /** Removes listeners, timers and the channel. */
  readonly stop: () => void;
}

/** `clear()` without `confirm` while items are unsent (FR-070). */
export class UnsentItemsError extends Error {
  override readonly name = "UnsentItemsError";
  constructor(readonly count: number) {
    super(`${String(count)} unsent item(s) would be lost; pass { confirm: true } to clear anyway`);
  }
}

const EMPTY: QueueStats = { pending: 0, held: 0, rejected: 0, oldestAgeMs: 0, sending: 0, rateBps: null, parallel: 1, policy: "loading" };

/** A durable outbox for small mutations (contracts/offline-ts.md). */
export function createOutbox<P>(options: OutboxOptions<P>): Outbox<P> {
  const { store, policy, lock, send } = options;
  const ports = options.ports ?? realPorts;
  const interval = options.interval ?? 20_000;
  const life = new AbortController();
  const listeners = new Set<(s: QueueStats) => void>();
  const sendListeners = new Set<(e: SendEvent) => void>();
  let snapshot: QueueStats = EMPTY;
  let policyState: PolicyState = "loading";
  let sending = 0;
  let lastSeq: number | undefined;
  let failures = 0;
  let running: Promise<void> | undefined;
  let again = false;
  let retryTimer: AbortController | undefined;
  /** Items the server asked to slow down (503, 429, ...): skipped until then. In memory only. */
  const notBefore = new Map<string, number>();

  const win = options.window === undefined ? (typeof window === "undefined" ? null : window) : options.window;
  const doc = options.document === undefined ? (typeof document === "undefined" ? null : document) : options.document;
  const channel =
    (options.broadcast ?? true) && typeof BroadcastChannel !== "undefined"
      ? new BroadcastChannel(`mbr-offline:${options.name}`)
      : undefined;

  async function refresh(): Promise<void> {
    const [items, rejected] = await Promise.all([store.list<OutboxItem<P>>("outbox"), store.list("rejected")]);
    const now = ports.clock.now();
    const oldest = items.reduce((m, i) => Math.min(m, i.createdAt), Number.POSITIVE_INFINITY);
    snapshot = {
      ...EMPTY,
      pending: items.filter((i) => i.state === "pending").length,
      held: items.filter((i) => i.state === "held").length,
      rejected: rejected.length,
      oldestAgeMs: Number.isFinite(oldest) ? Math.max(0, now - oldest) : 0,
      sending,
      policy: policyState,
    };
    for (const fn of listeners) fn(snapshot);
  }

  async function changed(): Promise<void> {
    await refresh();
    channel?.postMessage("changed");
  }

  async function nextSeq(): Promise<number> {
    if (lastSeq === undefined) {
      const items = await store.list<OutboxItem<P>>("outbox");
      lastSeq = items.reduce((m, i) => Math.max(m, i.seq), 0);
    }
    lastSeq = Math.max(lastSeq + 1, ports.clock.now());
    return lastSeq;
  }

  function scheduleRetry(outcome: SendOutcome): number {
    retryTimer?.abort();
    const delay = policy.retryDelayMs(outcome, failures, ports.random());
    if (life.signal.aborted) return delay;
    const timer = new AbortController();
    retryTimer = timer;
    ports.sleep(delay, AbortSignal.any([life.signal, timer.signal])).then(
      () => {
        void flush();
      },
      () => undefined,
    );
    return delay;
  }

  async function sendOne(item: OutboxItem<P>): Promise<SendOutcome> {
    let facts: AttemptInit;
    sending++;
    try {
      facts = await send(
        { id: item.id, key: item.key, kind: item.kind, payload: item.payload, idempotencyKey: item.idempotencyKey },
        life.signal,
      );
    } catch {
      facts = { status: null };
    } finally {
      sending--;
    }
    return policy.classify({ ...facts, nowMs: ports.clock.now() });
  }

  async function pass(): Promise<void> {
    try {
      await policy.ready;
      policyState = "ready";
    } catch {
      policyState = "unavailable";
      await refresh();
      return;
    }
    const items = await store.list<OutboxItem<P>>("outbox");
    const blocked = new Set<string>();
    let retry: SendOutcome | undefined;
    const cooling: string[] = [];
    for (const item of items) {
      if (life.signal.aborted) return;
      if (blocked.has(item.key)) continue;
      if (item.state === "held" || (notBefore.get(item.id) ?? 0) > ports.clock.now()) {
        blocked.add(item.key);
        continue;
      }
      const vetoed = options.allowed !== undefined && !options.allowed(item);
      const stale = item.contract !== undefined && options.contract !== undefined && item.contract !== options.contract;
      const outcome =
        vetoed || stale
          ? policy.classify({ nowMs: ports.clock.now(), allowed: !vetoed, staleContract: stale })
          : await sendOne(item);
      for (const fn of sendListeners) fn({ outcome: outcome.kind, bytes: 0 });
      switch (outcome.kind) {
        case "done":
          failures = 0;
          await store.delete("outbox", item.id);
          break;
        case "retry":
          blocked.add(item.key);
          retry ??= outcome;
          if (!outcome.network) cooling.push(item.id);
          await store.put("outbox", {
            ...item,
            attempts: item.attempts + (outcome.network ? 0 : 1),
            lastError: outcome.reason,
          } satisfies OutboxItem<P>);
          break;
        case "hold":
          blocked.add(item.key);
          await store.put("outbox", {
            ...item,
            state: "held",
            hold: { reason: outcome.reason, detail: outcome.detail },
          } satisfies OutboxItem<P>);
          break;
        case "rejected": {
          const rejected: RejectedItem<P> = {
            ...item,
            rejectedAt: ports.clock.now(),
            status: outcome.status,
            code: outcome.code,
            reason: outcome.reason,
          };
          await store.put("rejected", rejected);
          await store.delete("outbox", item.id);
          break;
        }
      }
      if (outcome.kind !== "retry") notBefore.delete(item.id);
      await changed();
      // Unreachable server: the rest would fail the same way.
      if (outcome.kind === "retry" && outcome.network) break;
    }
    if (retry !== undefined) {
      failures++;
      const until = ports.clock.now() + scheduleRetry(retry);
      for (const id of cooling) notBefore.set(id, until);
    }
    await refresh();
  }

  // A function so the loop condition re-reads `again` after the await.
  const requested = (): boolean => again;

  function flush(): Promise<void> {
    if (life.signal.aborted) return Promise.resolve();
    if (running !== undefined) {
      again = true;
      return running;
    }
    const run = (async () => {
      try {
        do {
          again = false;
          await lock.run(pass);
        } while (requested() && !life.signal.aborted);
      } finally {
        running = undefined;
      }
    })();
    running = run;
    return run;
  }

  // Triggers: start, online, visible, enqueue, interval.
  const onOnline = (): void => {
    void flush();
  };
  const onVisible = (): void => {
    if (doc?.visibilityState === "visible") void flush();
  };
  win?.addEventListener("online", onOnline, { signal: life.signal });
  doc?.addEventListener("visibilitychange", onVisible, { signal: life.signal });
  if (channel !== undefined) {
    channel.onmessage = () => {
      void refresh();
    };
  }
  if (interval > 0) {
    void (async () => {
      for (;;) {
        try {
          await ports.sleep(interval, life.signal);
        } catch {
          return;
        }
        void flush();
      }
    })();
  }
  void flush();

  return {
    async enqueue(input) {
      const now = ports.clock.now();
      const id = uuidv7(now);
      const item: OutboxItem<P> = {
        id,
        seq: await nextSeq(),
        key: input.key,
        kind: input.kind,
        payload: input.payload,
        idempotencyKey: input.idempotencyKey ?? id,
        ...(options.contract === undefined ? {} : { contract: options.contract }),
        createdAt: now,
        attempts: 0,
        state: "pending",
      };
      await store.put("outbox", item);
      void changed().then(flush);
      return item;
    },
    flush,
    stats: () => snapshot,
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
    items: () => store.list<OutboxItem<P>>("outbox"),
    rejected: () => store.list<RejectedItem<P>>("rejected"),
    async dismiss(id) {
      await store.delete("rejected", id);
      await changed();
    },
    async release(reason) {
      const items = await store.list<OutboxItem<P>>("outbox");
      for (const item of items) {
        if (item.state !== "held" || (reason !== undefined && item.hold?.reason !== reason)) continue;
        const pending: { -readonly [K in keyof OutboxItem<P>]: OutboxItem<P>[K] } = { ...item, state: "pending" };
        delete pending.hold;
        await store.put("outbox", pending);
      }
      await changed();
      await flush();
    },
    async clear(opts) {
      const unsent = (await store.list("outbox")).length;
      if (unsent > 0 && opts?.confirm !== true) throw new UnsentItemsError(unsent);
      await store.clear("outbox");
      await store.clear("rejected");
      await changed();
    },
    stop() {
      life.abort();
      retryTimer?.abort();
      channel?.close();
      listeners.clear();
      sendListeners.clear();
    },
  };
}
