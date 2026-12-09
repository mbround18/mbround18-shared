/** Trace ids, span ids, UUIDs and W3C `traceparent`, from an injected `Random`. */
import type { Random } from "./types";

const hex = (bytes: Uint8Array) => Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");

/** `n` random bytes as hex. W3C forbids an all-zero id, so that one comes out as ...01. */
function id(random: Random, n: number): string {
  const bytes = random.bytes(n);
  if (bytes.every((b) => b === 0)) bytes[n - 1] = 1;
  return hex(bytes);
}

/** 32 hex characters. */
export const traceId = (random: Random) => id(random, 16);

/** 16 hex characters. */
export const spanId = (random: Random) => id(random, 8);

/** A version 4 UUID. */
export function uuidV4(random: Random): string {
  const b = random.bytes(16);
  b[6] = ((b[6] ?? 0) & 0x0f) | 0x40;
  b[8] = ((b[8] ?? 0) & 0x3f) | 0x80;
  const h = hex(b);
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}

/** `00-<trace>-<span>-01`: version 00, sampled. */
export const traceparent = (trace: string, span: string) => `00-${trace}-${span}-01`;
