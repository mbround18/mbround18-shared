# @mbround18/capture

Encounter capture in the browser: read a badge or QR code on the device, key it, and queue it
through the `@mbround18/offline` outbox. The reading, the key and the CSV rules are the same Rust
code the server runs, compiled to one WASM module (`mbr-capture-wasm`).

```ts
import { encounterMutation, read } from "@mbround18/capture";
```

See [`llms.md`](llms.md) and [`docs/guides/encounter-capture.md`](../../docs/guides/encounter-capture.md).
