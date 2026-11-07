# @mbround18/offline

Offline-first capture for the browser: a persistent outbox for small mutations, resumable
chunked uploads, and the shared retry policy (compiled from the `mbr-offline` crate to WASM).

```ts
import { createOutbox, httpSender, indexedDbStore, wasmPolicy, webLock } from "@mbround18/offline";
```

See [`llms.md`](llms.md) and [`docs/guides/offline.md`](../../docs/guides/offline.md).
