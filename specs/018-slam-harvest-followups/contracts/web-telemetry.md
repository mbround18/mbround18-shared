# Contract: @mbround18/web-telemetry (additions)

## Existing exports: frozen

`.`, `./browser` and `./faro` keep every export, signature and behaviour. These include `createTracker`, `otlpLogs`, `beaconTransport`, `optedOut`, `visitId`, `autoFlush`, `observeSections`, `referrerAttrs` and `startFaro`. Their tests do not change.

## New subpaths

```ts
// ./definition
export interface Definition { listVersion: string; categories: Category[]; dataPoints: DataPoint[] }
export function checkDefinition(def: Definition): string[];          // empty = valid

// ./consent
export function readConsent(def: Definition, storage: StoragePort, prefix: string): ConsentChoice | null; // null = ask
export function saveConsent(choice: ConsentChoice, storage: StoragePort, prefix: string): void;
export function defaultGranted(signals: { gpc: boolean; dnt: boolean; optedOut: boolean }): string[];  // [] when any is set
export function allowed(def: Definition, granted: readonly string[]): Allowed;

// ./scrub
export function scrubText(s: string): string;     // emails, phones, token-like strings → placeholders
export function scrubUrl(u: string, opts?: { keep?: readonly string[]; routes?: readonly string[] }): string;
// drops the fragment and every query key not in `keep` (sensitive names never kept); with `routes`, path → route template

// ./core
export interface Ports { clock; random; timer; storage; transport; signals }
export interface Options { definition: Definition; service: string; signal?: "logs" | "traces"; storagePrefix: string;
                           capacity?: number; batch?: number; flushMs?: number }
export function createTelemetry(ports: Ports, options: Options): Telemetry;
// Telemetry: record(event, attrs), consent(choice), flush(), pageHidden(), shutdown()

// ./adapters/browser
export function browserPorts(opts: { endpoint: string }): Ports;      // the only module touching window/navigator
export function reportVitals(t: Telemetry, load?: () => Promise<typeof import("web-vitals")>): Promise<void>;
```

## Guarantees

1. A record that is not in the definition, or whose category is not granted, is never buffered or sent.
2. Attribute values go through `scrubText` and URLs go through `scrubUrl` before buffering.
3. The defaults are: logs signal, 500 capacity, batches of 50 and a 10 s flush.
4. The transport closes for the rest of the page view on 404, 429 or a network error.
