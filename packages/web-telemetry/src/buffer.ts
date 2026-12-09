/**
 * The bounded record buffer: 500 records at most by default. When it is full, the oldest record
 * is dropped and a dropped count is kept, so the newest picture of the page survives.
 */

export const BUFFER_MAX = 500;

export interface Buffer<T> {
  /** Adds `item`; when full, drops the oldest first and counts it. */
  push(item: T): void;
  /** Removes and returns up to `n` of the oldest records. */
  take(n: number): T[];
  /** Keeps only the records `keep` accepts. */
  retain(keep: (item: T) => boolean): void;
  clear(): void;
  readonly length: number;
  readonly dropped: number;
}

export function createBuffer<T>(max = BUFFER_MAX): Buffer<T> {
  let items: T[] = [];
  let dropped = 0;
  return {
    push(item) {
      while (items.length >= max) {
        items.shift();
        dropped++;
      }
      items.push(item);
    },
    take(n) {
      return items.splice(0, n);
    },
    retain(keep) {
      items = items.filter(keep);
    },
    clear() {
      items = [];
    },
    get length() {
      return items.length;
    },
    get dropped() {
      return dropped;
    },
  };
}
