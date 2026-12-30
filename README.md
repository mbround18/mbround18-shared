# mbround18-shared

Shared Rust crates (`crates/mbr-*`) and TypeScript packages (`packages/@mbround18/*`) for mbround18 services: config, errors, health, telemetry, axum server hardening, auth (OIDC, OAuth, passkeys), storage (Postgres, Mongo, blobs, sealing, Redis), NATS JetStream events, Kubernetes, GraphQL, feature flags and MCP servers.

Every crate follows the same shape: an agnostic core with a trait per external dependency, adapters behind cargo features, and an in-memory adapter for tests.

## Adopt

Point your assistant at [`llms.txt`](llms.txt) (one line per crate) or [`llms-full.txt`](llms-full.txt) (full reference), then pin a git tag:

```toml
mbr-config = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.7" }
```

See [docs/guides/adopting-a-crate.md](docs/guides/adopting-a-crate.md).
Building an MCP server? Start with [docs/guides/mcp.md](docs/guides/mcp.md); to let Claude Code and other clients sign people in, with scopes per tool, see [docs/guides/mcp-auth-server.md](docs/guides/mcp-auth-server.md).
Writing a command-line tool or a local program that signs in to one of these servers? `mbr-auth-native` does the browser sign-in and keeps the tokens; see [docs/guides/native-sign-in.md](docs/guides/native-sign-in.md).
Starting a new project? Generate it with `mbr`: [docs/guides/generator.md](docs/guides/generator.md).
Need writes and uploads that survive a bad connection? See [docs/guides/offline.md](docs/guides/offline.md).
Have a GraphQL API? Turn marked fields into MCP tools with [docs/guides/mcp-graphql.md](docs/guides/mcp-graphql.md).
Rolling dice from a formula? `mbr-dice` parses, rolls, explains and replays tabletop dice notation, on the server and in the browser; see [docs/guides/dice.md](docs/guides/dice.md).

Does your program update itself? `mbr-release-signing` and `@mbround18/release-signing` check that a release was signed by its developer before you install it; see [docs/guides/release-signing.md](docs/guides/release-signing.md).

Generating pictures? See [docs/guides/imagegen.md](docs/guides/imagegen.md) for the port and ComfyUI, and [docs/guides/imagegen-local.md](docs/guides/imagegen-local.md) to run Z-Image-Turbo in-process on your own GPU, with 4K/8K upscaling (`mbr-imagegen`).

Generating short clips? `mbr-videogen` has a video port with the same error codes, an in-memory generator for tests and an in-process LTX-Video generator; see [crates/mbr-videogen/README.md](crates/mbr-videogen/README.md), and [docs/guides/videogen-local.md](docs/guides/videogen-local.md) to run it on your own GPU.

Making vector pictures? `mbr-svggen` makes real SVG documents, never a raster in an SVG wrapper: a language model on your own GPU writes and refines them, or a picture is traced into colour shapes, and a checker guarantees the result is vector-only; see [docs/guides/svggen.md](docs/guides/svggen.md).

Making music or a narrator? `mbr-audiogen` has a port for each, with adapters for local ACE-Step and Kokoro servers, and `mbr-ffmpeg` puts the sound on a film; see [docs/guides/audiogen.md](docs/guides/audiogen.md).

Need to know a sound really came out? `mbr-audiotap` listens to one program for a few seconds and says what it heard, and `audioops` gives that to an agent over MCP; see [docs/guides/audio-listening.md](docs/guides/audio-listening.md).

Making a film with the same people in every shot? `mbr-storyboard` keeps characters and places, and turns a storyboard into prompts and numbered reference pictures; see [docs/guides/storyboard.md](docs/guides/storyboard.md).

Want to try them all? `make playground` opens a page on your own machine that chains words, pictures, stickers, clips and printable cards; see [docs/guides/playground.md](docs/guides/playground.md).

Running models locally? `mbr-models` keeps model files in your Hugging Face cache, downloads what is missing with resume and checksums, and lets the image and video generators load a model by name; see [docs/guides/models.md](docs/guides/models.md).

The TypeScript packages ship source (no build step) and install from the same git tag:

| Package | What it gives a frontend |
|---|---|
| [`@mbround18/contracts`](packages/contracts/llms.md) | Contract types, typed GraphQL documents and `CONTRACT_SDL_HASH`, generated from the Rust side |
| [`@mbround18/api-client`](packages/api-client/llms.md) | A urql client and fetch wrapper that report sign-in and access errors |
| [`@mbround18/auth-client`](packages/auth-client/llms.md) | `AuthGate`, `useMe`, sign-in redirects and passkey calls |
| [`@mbround18/vite-config`](packages/vite-config/llms.md) | `vitePreset`: API proxy, vendor chunks, Brotli, CSP check |
| [`@mbround18/playwright-config`](packages/playwright-config/llms.md) | `definePlaywrightConfig`: one project per feature area, env files, web server |
| [`@mbround18/wasm-loader`](packages/wasm-loader/llms.md) | `createLazyWasm` and `viteWasmAlias` for wasm-pack output |
| [`@mbround18/offline`](packages/offline/llms.md) | Offline outbox and resumable upload queue, React hooks, `registerOfflineShell` |
| [`@mbround18/a11y`](packages/a11y/llms.md) | WCAG 2.2 AA checks for Playwright: contrast maths, axe plus in-page probes, an exceptions list and a reporter that fails on stale entries |
| [`@mbround18/web-telemetry`](packages/web-telemetry/llms.md) | Cookie-free visitor telemetry as OTLP/JSON logs, a Faro starter, and an opt-in consent-aware core: definition allowlist, consent categories, scrubbing, logs or traces, web-vitals |
| [`@mbround18/k8s-sops-check`](packages/k8s-sops-check/llms.md) | Plaintext guard for Kubernetes trees: SOPS-only secrets to the agreed age recipients, no Secret manifests with data, no remote kustomize resources, prune protection on data kinds; a dependency-free CLI that never prints a value |
| [`@mbround18/release-signing`](packages/release-signing/llms.md) | `openRelease`, `isSigned` and `sha256`: check a release against its developer's `ssh-keygen` signature, with only `node:crypto` |

```json
"@mbround18/api-client": "github:mbround18/mbround18-shared#v0.6.7&path:packages/api-client"
```

See [docs/guides/adopting-ts-packages.md](docs/guides/adopting-ts-packages.md).

## Develop

```bash
make check   # fmt, clippy, tests, cargo-deny, llms.txt drift
make help
```

Details in [CONTRIBUTING.md](CONTRIBUTING.md). Licensed under the [Apache License 2.0](LICENSE).
