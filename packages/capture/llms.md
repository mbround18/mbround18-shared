## Purpose
Browser side of encounter capture (spec 015). `read(raw)` turns scanner text into a `Reading` (name, organisation, email, phone, badge id) on the device, so the screen can show who was scanned before the server answers. `encounterKey(...)` computes the FR-305 key (`enc:<tenant>:<kind>:<id>:<sha256(raw)>`, or `enc:client:<clientId>` without a code), and `encounterMutation({ tenant, context, raw?, name?, organization?, occurred_at, ended_at? })` builds the `@mbround18/offline` outbox item (`kind: "encounter"`, `key` and `idempotencyKey` both that key, the `NewEncounter` payload). `barcodeDetectorSource(video)` reads QR codes from a playing `<video>` through the browser's `BarcodeDetector` (`null` where there is none), `fakeScanSource()` is its test double, `RepeatWindow(5000)` drops the same code seen again within the window, and `buzz()` vibrates on capture. All of it runs the Rust crates (`mbr-codes`, `mbr-encounters`, `mbr-people`, `mbr-gatherings`, `mbr-annotations`, `mbr-export`) through one lazily loaded WASM module; `loadCapture()` warms it up. Wire types (`Encounter`, `NewEncounter`, `Reading`, `Person`, `Gathering`, `Annotations`, ...) are generated from those crates.

## When not to use
- Do not trust the client's reading or key on the server; the server reads the raw value again and its store keys on `(tenant, context, raw)`.
- Do not use it to keep captured data secret on a shared device: queued encounters sit unencrypted in IndexedDB (014 FR-070).
- Do not send encounters with plain `fetch`; go through the outbox so a lost response is replayed, not recorded twice.
- Do not rely on `barcodeDetectorSource` everywhere; offer typed entry when it returns `null`.

## Features
- `.`: `read`, `encounterKey`, `encounterMutation`, `barcodeDetectorSource`, `fakeScanSource`, `RepeatWindow`, `buzz`, `loadCapture` and the generated types.

## Environment
None. The WASM is built by `make capture-wasm` into `packages/capture/wasm` (browser) and `wasm-node` (vitest). Without it, `@mbround18/capture-wasm` resolves to a stub that throws on use; apps alias it with `viteWasmAlias` and a tsconfig `paths` entry.

## Wiring example
```ts
import { createOutbox, httpSender, indexedDbStore, wasmPolicy, webLock } from "@mbround18/offline";
import { type EncounterPayload, encounterMutation, read, RepeatWindow } from "@mbround18/capture";

const outbox = createOutbox<EncounterPayload>({
  name: "capture",
  store: indexedDbStore("capture"),
  policy: wasmPolicy(),
  lock: webLock("capture"),
  send: httpSender({ url: () => "/api/capture/encounters" }),
});
const repeats = new RepeatWindow(5_000);

async function capture(raw: string, tenant: string, gatheringId: string): Promise<string | undefined> {
  if (!repeats.accept(raw)) return undefined;
  const reading = await read(raw);
  const context = { kind: "gathering", id: gatheringId };
  await outbox.enqueue(await encounterMutation({ tenant, context, raw, occurred_at: new Date().toISOString() }));
  return reading.name ?? reading.id ?? undefined;
}
```
`apps/example-web/src/pages/Capture.tsx` is the full page: camera, typed entry, tag chips and the CSV link.

## Test adapter
`fakeScanSource()` stands in for the camera (`emit(raw)`), and `RepeatWindow` takes a clock (`new RepeatWindow(5000, () => now)`). `loadCapture({ load })` and every function's `opts.load` accept another module, so tests can load `wasm-node/mbr_capture.js` (see `src/mutation.test.ts`) or a fake.
