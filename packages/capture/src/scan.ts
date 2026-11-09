/** Where scanned codes come from: a camera, a hardware scanner, a test. */
export interface ScanSource {
  /** Begin delivering codes; resolves once scanning has started. */
  start(onCode: (raw: string) => void): Promise<void>;
  stop(): void;
}

interface Detected {
  readonly rawValue: string;
}
interface Detector {
  detect(source: HTMLVideoElement): Promise<readonly Detected[]>;
}
type DetectorCtor = new (opts: { formats: string[] }) => Detector;

export interface BarcodeDetectorOptions {
  /** Poll every this many ms. Default 120. */
  readonly intervalMs?: number;
}

/**
 * QR codes from a playing `<video>` through the browser's `BarcodeDetector`; `null` where the
 * browser has none, so the app can offer typed entry. The camera stream is the app's.
 */
export function barcodeDetectorSource(video: HTMLVideoElement, opts: BarcodeDetectorOptions = {}): ScanSource | null {
  const Ctor = (globalThis as { BarcodeDetector?: DetectorCtor }).BarcodeDetector;
  if (Ctor === undefined) return null;
  const intervalMs = opts.intervalMs ?? 120;
  let timer: ReturnType<typeof setInterval> | undefined;
  return {
    start(onCode) {
      this.stop();
      const detector = new Ctor({ formats: ["qr_code"] });
      let busy = false;
      timer = setInterval(() => {
        if (busy) return;
        busy = true;
        detector
          .detect(video)
          .then((codes) => {
            for (const c of codes) onCode(c.rawValue);
          })
          // A frame that cannot be read (not ready, decoding) is skipped; the next tick retries.
          .catch(() => {})
          .finally(() => {
            busy = false;
          });
      }, intervalMs);
      return Promise.resolve();
    },
    stop() {
      if (timer !== undefined) clearInterval(timer);
      timer = undefined;
    },
  };
}

/** A source tests drive by hand: `emit` delivers a code while started. */
export function fakeScanSource(): ScanSource & { emit(raw: string): void } {
  let handler: ((raw: string) => void) | undefined;
  return {
    start(onCode) {
      handler = onCode;
      return Promise.resolve();
    },
    stop() {
      handler = undefined;
    },
    emit(raw) {
      handler?.(raw);
    },
  };
}

/**
 * Suppresses the same code for `ms` (default 5000) after it was accepted, so a badge held in
 * front of the camera is one capture on screen (FR-107). Client-side only: the server key is
 * the guarantee.
 */
export class RepeatWindow {
  readonly #ms: number;
  readonly #now: () => number;
  readonly #seen = new Map<string, number>();

  constructor(ms = 5_000, now: () => number = Date.now) {
    this.#ms = ms;
    this.#now = now;
  }

  /** `true` when `raw` should be captured now. */
  accept(raw: string): boolean {
    const t = this.#now();
    for (const [k, at] of this.#seen) if (t - at >= this.#ms) this.#seen.delete(k);
    if (this.#seen.has(raw)) return false;
    this.#seen.set(raw, t);
    return true;
  }
}

/** A short vibration on capture where the device supports it (default 60 ms). */
export function buzz(ms = 60): void {
  const nav = (globalThis as { navigator?: { vibrate?: (pattern: number) => boolean } }).navigator;
  nav?.vibrate?.(ms);
}
