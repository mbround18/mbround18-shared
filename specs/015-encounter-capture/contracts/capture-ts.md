# Contract: `@mbround18/capture`

```ts
export function loadCapture(): Promise<CaptureWasm>;          // lazy; resolves the stub when the build is absent
export function read(raw: string): Promise<Reading>;           // C1 via WASM
export function encounterKey(i: { tenant: string; context: ContextRef; raw?: string; clientId: string }): Promise<string>;
export interface ScanSource { start(onCode: (raw: string) => void): Promise<void>; stop(): void; }
export function barcodeDetectorSource(video: HTMLVideoElement, opts?: { intervalMs?: number /*120*/ }): ScanSource | null; // null when unsupported
export function fakeScanSource(): ScanSource & { emit(raw: string): void };
export class RepeatWindow { constructor(ms?: number /*5000*/, now?: () => number); accept(raw: string): boolean; }
export function buzz(ms?: number /*60*/): void;                // navigator.vibrate when present
export function encounterMutation(i: EncounterInput & { tenant: string }): Promise<EnqueueInput<EncounterPayload>>; // 014 outbox item
export type { Reading, Format, ContextRef, EncounterPayload } from "./generated";
```

- `encounterMutation` sets `kind: "encounter"`, `key` = `idempotencyKey` = `encounterKey(...)` (FR-305), and the FR-306 payload.
- `RepeatWindow` is client-side only (FR-107); the server key is the guarantee.
