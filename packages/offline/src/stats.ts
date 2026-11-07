/** Whether the policy core has loaded. `unavailable`: it failed to load; nothing is sent, nothing is lost. */
export type PolicyState = "loading" | "ready" | "unavailable";

/** One classified request, for metrics (`offline_send_total`, `upload_bytes_total`). */
export interface SendEvent {
  readonly outcome: "done" | "retry" | "hold" | "rejected";
  /** Payload bytes the server accepted (upload chunks); 0 otherwise. */
  readonly bytes: number;
}

/** A queue's counts, as `useQueue` and the metrics read them. */
export interface QueueStats {
  /** Waiting to send. */
  readonly pending: number;
  /** Kept but not sent until released (signed out, forbidden, stale contract, vetoed). */
  readonly held: number;
  /** Dropped by the server; kept until dismissed. */
  readonly rejected: number;
  /** Age of the oldest unsent item; 0 when empty. */
  readonly oldestAgeMs: number;
  /** Requests in flight. */
  readonly sending: number;
  /** Bytes per second while sending; `null` when unknown. */
  readonly rateBps: number | null;
  /** Requests allowed in parallel. */
  readonly parallel: number;
  readonly policy: PolicyState;
}
