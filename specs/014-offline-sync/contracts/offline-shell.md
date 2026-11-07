# Contract: `offlineShell()` (`@mbround18/vite-config`, FR-050/071)

```ts
import { vitePreset, offlineShell } from "@mbround18/vite-config";
export default defineConfig(({ command }) =>
  mergeConfig(vitePreset({ apiOrigin, command }), { plugins: [offlineShell({ exclude: ["/uploads/"] })] }));
// main.tsx
import { registerOfflineShell } from "@mbround18/offline";
registerOfflineShell();
```

Options: `exclude?: string[]` (added to the defaults), `fileName = "sw.js"`,
`precache?: string[]` (extra URLs). Build only; in `serve` the plugin does nothing.

Emitted `sw.js` behaviour, in order:

1. `install`: open `CACHE`, `addAll(PRECACHE)`, `skipWaiting()`.
2. `activate`: delete every cache whose name starts with `mbr-shell-` and is not `CACHE`;
   `clients.claim()`.
3. `fetch`, returning without `respondWith` (browser default) when any holds: method is not
   `GET`; origin differs; path starts with an `EXCLUDE` entry (defaults `/api/`, `/auth/`,
   `/graphql`, `/mcp`, `/otel/`); request has `Authorization`.
4. Navigations: network-first; an `ok` response is stored under `/`; on failure serve cached `/`.
5. Paths under `/assets/`: cache-first; store only `ok`, non-opaque responses.
6. Anything else: network only.

`CACHE = "mbr-shell-" + sha256(sorted emitted file names).slice(0, 12)`. Tests (vitest) run the
emitted script against a fake `self`/`caches`/`fetch` and assert each rule, including that no
excluded or authenticated response ever reaches `cache.put` (FR-071). Playwright `shell.spec`
asserts the same against a real browser.
