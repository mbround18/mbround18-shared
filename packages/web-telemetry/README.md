# @mbround18/web-telemetry

Privacy-minded visitor telemetry for websites: events as OTLP/JSON logs sent to a
same-origin intake, plus an optional Grafana Faro starter for real-user monitoring.
No cookies, no IP addresses, values cut to 64 characters.

```ts
import { createTracker } from "@mbround18/web-telemetry";
import { autoFlush, beaconTransport, optedOut, visitId } from "@mbround18/web-telemetry/browser";
```

For a site with a consent banner there is also a consent-aware core (opt-in; nothing above
changes). A site definition is the allowlist, and the visitor's choice gates each category.
Text and URLs are scrubbed. Records are sent as OTLP logs (the default) or traces:

```ts
import { createTelemetry } from "@mbround18/web-telemetry/core";
import { browserPorts, flushOnPageHide } from "@mbround18/web-telemetry/adapters/browser";
```

See [`llms.md`](llms.md) and [`docs/guides/web-telemetry.md`](../../docs/guides/web-telemetry.md).
