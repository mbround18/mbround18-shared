/**
 * Ports and shared types for the consent-aware core. Pure: no DOM and no Node imports. The
 * browser implementations live in `./adapters/browser`; tests pass fakes.
 */

export type AttributeValue = string | number | boolean;
/** A record's attributes. `undefined` values are left out. */
export type Attributes = Record<string, AttributeValue | undefined>;

/** Posts one OTLP/JSON body. `"stop"` on 429, 404 or a network error. `final` is the page-hide send. */
export interface Sink {
  send(body: string, final: boolean): Promise<"ok" | "stop">;
}

/** Storage for the consent choice. `set` returns `false` when storage refuses. */
export interface StoragePort {
  get(key: string): string | null;
  set(key: string, v: string): boolean;
  remove(key: string): void;
}

/** Milliseconds since the epoch. */
export interface Clock {
  now(): number;
}

export interface Random {
  bytes(n: number): Uint8Array;
}

/** A repeating timer. Returns a function that cancels it. */
export interface Timer {
  every(ms: number, run: () => void): () => void;
}

/** Global Privacy Control, do-not-track, and the app's own opt-out (a dev build, say). */
export interface Signals {
  gpc: boolean;
  dnt: boolean;
  optedOut: boolean;
}

/** Everything the core needs from the outside world. */
export interface Ports {
  clock: Clock;
  random: Random;
  timer: Timer;
  storage: StoragePort;
  transport: Sink;
  signals: Signals;
}
