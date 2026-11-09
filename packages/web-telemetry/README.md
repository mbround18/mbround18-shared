# @mbround18/web-telemetry

Privacy-minded visitor telemetry for websites: events as OTLP/JSON logs sent to a
same-origin intake, plus an optional Grafana Faro starter for real-user monitoring.
No cookies, no IP addresses, values cut to 64 characters.

```ts
import { createTracker } from "@mbround18/web-telemetry";
import { autoFlush, beaconTransport, optedOut, visitId } from "@mbround18/web-telemetry/browser";
```

See [`llms.md`](llms.md) and [`docs/guides/web-telemetry.md`](../../docs/guides/web-telemetry.md).
