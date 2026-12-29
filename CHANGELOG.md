# Changelog

All notable changes to this repository are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions are git tags shared by every crate and package.

## [Unreleased]

Each change is a file in [`changelog.d`](changelog.d) until the next release.

## [0.6.7] - 2026-12-29

### Added

- `mbr-auth-passkeys-verify` (052): a program that doesn't trust the server can check by itself what someone approved with their passkey. It needs only the record, the assertion and the public key, and pulls in no store, async runtime or web framework.
- `mbr-auth-passkeys` (052): `signed_approval_start` and `signed_approval_finish` have the passkey sign the approved record itself and return the assertion. `approval_start`, `approval_finish` and `#[require_approval]` keep their API.
- `mbr-auth-testkit` (052): `SoftAuthenticator` can sign another client-data type, and claim to be in another site's frame.
- `mbr-auth-oidc` (053): with `OIDC_ALLOWED_ORIGINS`, a server can reach the issuer's token, JWKS and userinfo endpoints at an internal address, plain `http` included, while the origin lock stays on.

### Security

- `mbr-auth-passkeys`: passkey sign-in and `#[require_approval]` now refuse a passkey used while the page sits in another site's frame, as registration already did. An app that signs people in from inside another site's frame has to open its own page for that.

## [0.6.6] - 2026-12-28

### Added

- `mbr-server` (051): `ServeOptions` has `idle_timeout`, `http2_ping_interval`, `http2_ping_timeout` and `max_connections`. With `max_connections` set, further connections wait until one closes; it is unset by default.

### Changed

- `mbr-server` (051): a connection without an open request is closed after 60 s, and an HTTP/2 peer that doesn't answer a ping within 10 s is dropped. Event streams, long responses and WebSockets aren't idle.

### Security

- `mbr-server` (051): a client that sent only the HTTP/2 preface and settings stayed connected for good, so anyone who could reach the port could use up its file descriptors.

## [0.6.5] - 2026-12-27

### Added

- `mbr-mail` (048): `Message` takes a Reply-To, Cc, Bcc, another sender, attachments and inline pictures (`Attachment`), threading and other headers, over SMTP and Resend alike. A message that uses none of them is sent as before.
- `mbr-audiotap` (049): listens to one program's sound for up to 30 seconds, measures it (loudness, pitches, hits, clipping) and says whether it was a given recording. PipeWire on Linux; microphones are never recorded, and call apps are refused unless allowed by name.
- `audioops` (049): an MCP server over stdio with `list_streams`, `listen`, `compare` and `analyse_file`.
- `mbr-ffmpeg` (049): `Ffmpeg::decode_sound` gives the start of an audio file as mono samples.
- `mbr-release-signing` and `@mbround18/release-signing` (050): check that a release was signed by its developer, for the right repository, before installing it. Signatures come from `ssh-keygen` with an Ed25519 key.

### Changed

- `mbr-mail` (048): the cap of 50 recipients, and the `mail.recipients` count, cover To, Cc and Bcc together.
- `mbr-config` uses `figment` 0.11 (was 0.10). `ConfigError::Parse` holds a `figment::Error` and `LookupEnv` implements `figment::Provider`, so a project that also depends on `figment` directly has to move to 0.11 with it. Three unusual environment values read differently: `[ ]` is now an empty list (it was a list holding one empty string), `{ }` is now an empty table (it was text), and a value that doesn't parse as a list, table or quoted string loses the whitespace around it.

### Fixed

- `make k8s-check` validates against schemas kept in `templates/k8s-schemas`, so CI no longer fails when a schema download does.

## [0.6.4] - 2026-12-27

### Added

- `mbr-ffmpeg` (044): `Cut::camera` pushes in, pulls out, pans and tilts, `Entry::Whip` is a whip-pan, and `Soundtrack` has `ambience` (rain, wind, fire, engine, hum) and `effects` (click, whoosh, engine, beep, thunder), all made by ffmpeg.
- `mbr-storyboard` (044): `Character::face` for close-ups, `Character::thing` for a van or a sword, `Shot::camera`, `Shot::effect` and `Scene::ambience`.
- The playground (044) has all of these in the storyboard and in **Cast and places**, and a line can be your own recording instead of the narrator.
- `mbr-audiogen` (045): voices made from a written description. `VoiceDesigner` makes a `VoiceProfile` to save and read any line in, `QwenTts` is an adapter for a local Qwen3-TTS server, and `mem` does both for tests. No recording of a person goes in.
- `mbr-storyboard` (045): `Character::sounds`, `Character::voice_profile` and `Character::voice_prompt`.
- The playground (045) makes three voices for a character to choose from, and says any line in the one you keep. `make playground-voices` starts the voice maker, on the CPU.
- `mbr-auth-axum` (047): `AuthStateBuilder::invitations(store)` lets people in by a single-use link to register a passkey, through `POST /auth/invitations/redeem`. Off unless you call it. The memory, PostgreSQL and SQLite stores support it, with a new `auth_invitations` table (migration 0004).
- `mbr-auth-axum` (047): `AuthState::remove_user` removes a user and signs them out everywhere. `UserDirectory::remove` alone leaves their sessions running until they expire.
- `mbr-auth-passkeys` (047): `Ceremonies::forget` deletes a user's passkeys and recovery codes. Registering a passkey or making recovery codes now fails with `unknown_user`, and leaves nothing behind, if the user has left the directory.
- `mbr-auth-core` (047): `Invitations`, `InvitationStore` and `AuthError::InvitationGone`; `mbr-auth-testkit`: `invitation_store_conformance!`; `@mbround18/auth-client/passkeys`: `redeemInvitation`.

### Changed

- `mbr-auth-axum` (047): `invitations` is now a reserved provider id.
- `mbr-storyboard`: a character with a `face` is painted from their sheet and their face in every shot with room for both, not only from the face in close-ups, so an eye or a scar holds in medium shots too. In the playground, a new face now remakes all of that character's pictures.
- `mbr-ffmpeg`: **breaking.** `Cut` and `Soundtrack` have new public fields and `Entry` a new variant. `Cut::new` and `Soundtrack::default` are unchanged; a struct literal or a full match isn't.
- `mbr-storyboard`: **breaking** in the same way for `Character`, `Scene`, `Shot` and `Entry`. Saved JSON still reads.
- `mbr-audiogen`: **breaking.** `SpeechRequest::voice` is now `Option<Voice>`, a preset or a profile, so an adapter that reads it needs a change. `SpeechRequest::with_voice` still takes a preset's name.
- `mbr-videogen`: the H.264 encoder is `rusty_h264` 1.0, which its authors measure at 30–48% less work for the same video.

### Fixed

- The playground saves a run before showing it as done, so one that has just finished no longer comes back as cancelled after a restart.
- `@mbround18/playwright-config`, `vite-config`, `wasm-loader` and `a11y` (046) load in Node when installed from a git tag. Their exports were TypeScript, which Node refuses under `node_modules`; they are now JavaScript generated from the same source, and the types are unchanged.
- `@mbround18/api-client` (046) no longer depends on `@mbround18/contracts`, which it never used, so it installs from a tag without overrides.

## [0.6.3] - 2026-12-24

### Added

- `mbr-audiogen` (042): instrumental music from a description and lines read aloud, from models on your own machine (ACE-Step 1.5 and any OpenAI-style speech server, such as Kokoro).
- `mbr-ffmpeg` (042): `Ffmpeg::mix` puts music and spoken lines on a film, `JoinPlan::holding` holds a clip's last frame, and `Ffmpeg::sound_length` measures a recording.
- The playground (042) makes films with music, your own recordings and a narrator. `make playground-voice` and `make playground-music` start the servers.
- `mbr-storyboard` (043): characters and places that stay the same across shots, scenes and films. It turns a storyboard into prompts and the reference pictures each one needs, and has a character intro template.
- `mbr-imagegen` (043): `references` on a request paints from other pictures, and a new adapter talks to stable-diffusion.cpp's server.
- `mbr-ffmpeg` (043): joined films can have hits, slow motion, titles, dissolves and fades from black.
- The playground (043) has **Cast and places**, storyboards made of scenes, impacts and titles, one-click character intros, and films of up to 160 shots. `make playground-image` starts the painter.

### Changed

- `make playground-text-stop` is now `make playground-stop`, and stops every server.
- `mbr-ffmpeg`: **breaking.** `plan::join` takes the clips as a last argument, `Vec<Cut>` (`Cut::new(length_ms)` for a plain clip), and `JoinPlan::filter_complex` no longer takes a clip count.
- `mbr-imagegen`: `GenerateRequest` has a new public field, `references`. Code that builds it with `GenerateRequest::new` needs no change; a struct literal does.

## [0.6.2] - 2026-12-23

### Added

- `mbr-ffmpeg` (041): `plan::join` and `Ffmpeg::join` cut clips of any size and frame rate together into one film.
- `make playground` (040, 041): a local page for trying the generation crates. Type an idea and get a storyboard to edit, paint and turn into a film, or chain words, pictures, stickers, clips and cards step by step.

## [0.6.1] - 2026-12-22

### Added

- `mbr-dice` (039): `DiceFormula::parse_with` and `ParseOptions`.
  - `ParseOptions::THUNDERFORGE` reads formulas as `thunderforge-dice` did, so stored formulas need no rewriting. The newer notation works in it too.
  - `Limits` lowers the caps on length, depth, sides, dice and rolls per die.
  - `breakdown_with`, `replay_with` and `rewrite_dice_terms_with` take the same options, and `validateFormula`, `roll` and `replayRoll` take an optional dialect name.
  - `DieOutcome::natural_value()`: what the die showed, before `min` and `max`.

### Changed

- `mbr-dice`: the Rust functions `wasm::{validate_formula, roll, replay_roll}` have a new last argument, `dialect: Option<String>`. JavaScript callers can leave it out.

## [0.6.0] - 2026-12-22

### Added

- `mbr-dice` (036): tabletop dice notation, for native and wasm32.
  - `DiceFormula::parse` and `resolve`: dice, Fate dice, coins, arithmetic, placeholders and pools, with rerolls, explosions, clamps, keep/drop and success counting in one fixed order. The caller supplies the randomness, and every die comes back with its chain.
  - `breakdown`, `rewrite_dice_terms`, `replay` and `lowest_die` explain, reshape and replay a roll.
  - Limits on formula length, nesting, dice and rolls per die; going over one is an error.
  - Feature `wasm`: `validateFormula`, `roll`, `replayRoll` and `lowestDie`.
  - More notation (037): `d%`; dice with listed faces, `d{0,0,1,1,2,3}`; penetrating (`xp`) and compounding (`xs`) explosions; implosion (`i`); double successes (`ds`); and `!`, `!p`, `!!` as spellings of `x`, `xp`, `xs`.
  - Placeholders in modifiers, `cs>=(TARGET)`, and labels, `2d6[fire]`, on dice, numbers and placeholders (038). `DieOutcome`, `Addend` and `TermView` have a `label`.
  - `flip` is `1dc`. `dc` without a count is an error, so `1d20 + DC` can't add a coin by accident (038).
  - Guide: `docs/guides/dice.md`, with the differences from `thunderforge-dice` and `bubbles-game-system`.

## [0.5.0] - 2026-12-21

### Added

- `mbr-auth-server` (033): an OAuth 2.1 authorisation server for MCP services, following MCP authorization revision 2025-11-25.
  - `AuthorizationServer`, an HTTP-free core over the `GrantStore` and `Consent` ports. Tokens are opaque and stored only as hashes. It covers PKCE `S256`, RFC 8707 resources and RFC 9207 `iss`; dynamic registration; strict refresh rotation, where reusing a code or refresh token ends the grant; revocation seen within 2 s; and `sweep()`.
  - One scope model for every surface. `ScopeCatalog` declares scopes with inclusion. Tools take `mcp_scopes` / `mcp_public` tags, routes `require_scope`, and GraphQL fields `ScopeGuard`. Scopes the builder doesn't declare fail at start-up.
  - Feature `mcp`: `McpApp::builder(&authz).server(path, factory).finish()` mounts rmcp servers with the bearer layer, protected-resource metadata, filtered `tools/list` (`Scoped<S>`, JSON-RPC `-32003`), and the HTTP step-up answer (`403 insufficient_scope` naming held ∪ needed). A step-up approval supersedes the old grant.
  - Features `axum` (the OAuth router, bearer layers, the `GrantIdentity` extractor), `graphql` (`GrantContext`, `ScopeGuard`), `client-metadata` (client ID metadata documents behind SSRF guards), `mem` (`MemGrantStore`) and `otel` (`mbr_authz.*` counters).
  - `mbr-auth-store-postgres` feature `server`: `PgGrantStore` with its own migration history; `mbr-auth-testkit` feature `server`: `grant_store_conformance!`.
  - Example `mcp-demo` for Claude Code and MCP Inspector. Guide: `docs/guides/mcp-auth-server.md`.
  - `McpAppBuilder::server_with_tools(path, tools, factory)` mounts a server whose tool list is built at run time (such as `mbr-mcp-graphql`'s); `server` now delegates to it.
- `mbr-svggen` (028): pictures as real vector documents, never a raster in an SVG wrapper.
  - `SvgGenerator`, `DynSvgGenerator` (an `mbr-health` check named `svggen`), `SvgRequest`, `SvgRevision` and `VectorImage` with a PNG preview and provenance.
  - `VectorPolicy::check`: parses and rebuilds a document from an allow-list. Rasters, `foreignObject`, scripts, handlers, animation and external references are removed and recorded (repair) or refused (strict); DTDs are always refused; size, element, depth and path limits are errors.
  - Feature `author`: `AuthorGenerator` writes, renders, critiques and revises over several rounds and returns the best one; `revise` changes a picture and keeps the layers the request doesn't name. Models plug in through the vendor-neutral `LanguageModel` port; `author-chat` connects to a local chat-completions server (llama.cpp, Ollama, vLLM).
  - Feature `trace`: `TraceGenerator` traces a flat picture from any `mbr-imagegen` generator into colour layers with `vtracer`, and `trace_picture` traces a picture you have.
  - Features `render` (`render_png`, `outline_text` with `resvg`), `mem` and `testkit` (the suite, `ssim`, `groups`).
  - Guide: `docs/guides/svggen.md`.
- `mbr-models` (030): model files in the Hugging Face cache layout, checked before use.
  - `Manifest` (models, derived copies, adapters, assets; each file pinned by size and SHA-256), `Store` with `open`, `list`, `verify`, `remove`, `import` and `view`.
  - Feature `download`: `Store::ensure` downloads what is missing, resuming partial files, sharing the cache's lock files with other tools, checking free space, reporting progress and cancelling cleanly; the token goes only to the Hub's host. `Manifest::pin` makes a manifest from a repository.
  - `mbr-imagegen` and `mbr-videogen` feature `models`: `from_store` builders and pinned manifests for Z-Image-Turbo and LTX-Video 2B and 13B.
  - Guide: `docs/guides/models.md`.
- `mbr-mcp-graphql` (034): MCP tools generated from a GraphQL schema.
  - The `@mcp(scope, writes)` mark (`mcp` type directive, feature `async-graphql`; `MCP_DIRECTIVE_SDL` for SDL by hand). `McpSurface::from_schema` / `from_sdl` builds one tool per marked query or mutation field: snake-case name, the field's description, an input schema from its arguments, a default selection set, read-only annotations on queries and the scope in `_meta` `io.mbround18/scopes`. Every bad mark is reported at once.
  - `GraphQlToolServer`, an rmcp server: calls run as GraphQL operations with variables through the `ToolExecutor` port (`SchemaExecutor` for an in-process schema, with `request_context`; `FnExecutor`), output cut to a byte budget, GraphQL errors as error results. `ToolFilter` (`AllowAll`, `ScopeFilter`) hides tools per caller; hidden tools answer like unknown ones.
  - Feature `auth-server`: `McpApp::builder(&authz).graphql_tools(path, server)` and `GrantFilter` for spec 033.
  - `Classification` for a test that every root field is a tool or listed as not exposed; feature `testkit`: `assert_tool_matches_request`; feature `otel`: call and denial counters.
  - Guide: `docs/guides/mcp-graphql.md`.

### Fixed

- `mbr-telemetry`: the log filter (`log_filter`, `RUST_LOG`) now applies to the console. It sat in one layer `Vec` with the console layer, and a `Vec` caches each callsite at its most permissive member's interest, so under the global subscriber every event reached the console whatever the filter said. Reported by kicad-mcp, whose `--log` was ignored.

## [0.4.0] - 2026-12-21

### Added

- `mbr-imagegen` (022): pictures on your own GPU, with no Python, container or ComfyUI.
  - Feature `local`: `LocalGenerator` runs Z-Image-Turbo in-process behind the same `ImageGenerator` port. It runs one job at a time (a concurrent call is `Busy`), cancels at once and stops the GPU at its next step, reports `OutOfMemory` and recovers, keeps the models loaded, and reproduces a picture from its seed. On an RTX 3090 Ti, 1024 px takes 10.9 s at 9 steps and 8.3 s at 6.
  - `convert_to_bf16` (and `examples/convert_bf16.rs`) writes a bf16 copy of the model that loads in 8 s instead of 20 s.
  - Feature `local-cuda` runs it on an NVIDIA GPU; `local-flash-attn` adds fused attention (about 40 % faster at 1024 px; the first build takes about 45 minutes).
  - Feature `upscale`: `Upscaler` takes a picture to 4K (about 2½ min) or 8K (about 9 min) by tiled upscale-and-refine, with `RefineStrength` and a separate refine description. There are no tile seams.
  - Guide: `docs/guides/imagegen-local.md`.
- `mbr-imagegen` (023): building blocks for a second in-process generator on the same GPU.
  - `local::parts::GpuLock`: one GPU shared by several local generators, one job at a time (`Busy` at once, or after `with_wait`). With `Residency::Exclusive`, a generator taking the lock first makes the previous one release its models, so the image and video models never sit on a 24 GB card together.
  - `LocalGeneratorBuilder::gpu_lock` and `LocalGenerator::release`: drop the models now; the next request reloads them.
  - `local::parts` also makes public the safe weights loader, the fingerprint, device opening, device-error mapping, tiling and seeded noise.
  - `LoadError::Invalid(setting)` for an unusable builder setting.
- `mbr-videogen` (023): short clips behind a video port with the same error codes as `mbr-imagegen`.
  - `VideoGenerator`, `DynVideoGenerator` (an `mbr-health` check named `videogen`), `VideoRequest` (from a description, or from a picture and a description) and `GeneratedClip` (an H.264 MP4 that plays in every current browser).
  - Feature `mem`: `MemVideoGenerator`, a real 9-frame MP4 with delay, failure and unhealthy switches. Feature `testkit`: the conformance suite.
  - Feature `local`: `LocalVideoGenerator` runs LTX-Video 0.9.8 2B distilled in-process; `encode_mp4` encodes RGB frames to a fast-start MP4 in pure Rust. `local-cuda` and `local-flash-attn` run it on an NVIDIA GPU.

- `mbr-videogen` (024): clip length, looping and scenes.
  - `VideoRequest::with_duration` and `with_loop`, `plan()` and `ClipPlan`, `crossfade_loop`, `GeneratedClip::duration()`: ask for "10 s, looping" on any generator. `local` rounds up to a frame count LTX makes and cross-fades before encoding; `LocalVideoGeneratorBuilder::long_clips()` allows 265 frames.
  - `VideoError::TooLong` and `VideoError::Refused` (`workflow_refused`).
  - Feature `compose`: `Scene` describes a clip as a first picture (made by any `mbr-imagegen` generator, from up to 8 candidates and a chooser) and a motion, with progress, cancellation and a `videogen.scene` span.
  - `MemVideoGenerator::max_frames` and `requests()`; `testkit::loops_to_length` joins conformance.

- `mbr-videogen` (026): quality tiers, and LTX-Video 0.9.8 13B distilled.
  - `VideoTier` (`Draft`, `Preview`, `Final`), `VideoRequest::with_tier`, and provenance on every clip (`GeneratedClip::tier`, `GeneratedClip::model`) and generator (`VideoGeneratorInfo::tier`).
  - `local`: `LocalVideoGeneratorBuilder::tier`. Draft runs the 2B; preview and final run the 13B from Lightricks' official fp8 file (preview with `PREVIEW_STEPS` steps, so it keeps the final's shot). A request for the other model swaps them on the GPU inside that request; the text encoder is shared. The 13B is capped at 768 × 512 and 121 frames (`MAX_PIXELS_13B`, `MAX_FRAMES_13B`) and decodes in smaller tiles. `MODEL_2B`, `MODEL_13B`, `WEIGHTS_FILE_13B`.
  - `MemVideoGenerator::tier` and `tier_max_frames`; `testkit::reports_its_tier` joins conformance; `Scene::tier`.
  - Spans `videogen.generate` record `videogen.tier` and `videogen.model`; `videogen.local.load` events say which model loaded and why.
- `mbr-imagegen` (026): `local::parts::load_tensors_raw_fp8` keeps `F8_E4M3` tensors as their bytes, `f8e4m3_value` decodes one exactly, and `convert_to_bf16` converts fp8 files.

### Changed

- `scripts/gc-build-dir.sh` (and the mbr-gen template copy) also caps each build unit at its newest `GC_BUILD_KEEP` variants (default 3). Every variant was younger than `GC_DAYS` in a busy workspace, so the age rule alone let `target/debug/build` reach 152 GB; the cap brings that checkout down by about 106 GB.
- `make test`, `lint`, `doc` and `test-integration` build `mbr-imagegen` with its CPU features (`comfyui,mem,testkit,local,upscale`) instead of `--all-features`, because its CUDA features need the CUDA toolkit. `make test-gpu` runs its GPU tests by hand.
- The same goes for `mbr-videogen` (`mem,testkit,local,compose`); `make test-gpu` also runs its GPU tests.
- `mbr-imagegen`: `GenerateError::Invalid`'s message is now "the request's {field} is not valid", since it also covers sizes.
- `mbr-videogen` (026): `VideoRequest`, `GeneratedClip` and `VideoGeneratorInfo` each gained a public field (`tier`; the clip also `model`), so code that builds them with struct literals must set it. `local::MODEL` is deprecated in favour of `MODEL_2B` and `MODEL_13B`.
- `mbr-imagegen` (026): `local::parts::load_tensors` refuses a file with `F8_E4M3` tensors (`BadWeights` naming the tensor) instead of misreading it.
- Dependencies: `tokio` 1.55, `notify` 9.0.1 and `quick-xml` 0.43, plus compatible lockfile updates. `tokenizers` stays on 0.23: 1.0 pins `unicode-normalization` to 0.1.25, which `mbr-textcheck` is past.
- `mbr-export`, `mbr-annotations` and `mbr-tenancy` no longer depend on `mbr-contract-kit` outside their tests, so their `ts` feature no longer turns on `mbr-contract-kit/ts`. Call `mbr_contract_kit::export_ts` from your own crate, as before. `mbr-store-core` drops an unused `futures` dependency.

### Fixed

- Tests that capture tracing with a thread-scoped subscriber, including the capture helpers in `mbr-events-testkit`, `mbr-telemetry` (`testing`) and `mbr-testkit-http`, no longer miss events when other tests run in parallel. `tracing`'s per-callsite interest cache could record "never" while another thread installed its capture.

## [0.3.0] - 2026-12-18

### Changed

- **Breaking**: `mbr-store-mongo` re-exports bson 3 (`mongodb` with its `bson-3` feature), so code using `mbr_store_mongo::bson` follows bson 3's renames: `to_document`/`from_document` are now `serialize_to_document`/`deserialize_from_document`, and value-access errors moved under `bson::error`. Stored documents are unchanged.
- **Breaking**: `mbr-events-nats` re-exports async-nats 0.53 (`mbr_events_nats::async_nats`, and the `HeaderMap` taken by `to_nats`/`from_nats`), so callers that name those types move to 0.53 too.
- TLS: the workspace's rustls crypto provider is now aws-lc-rs instead of ring, which rustls 0.23.48 deprecates because it has no post-quantum key exchange; aws-lc-rs negotiates X25519MLKEM768 by default. `mbr-server`, `mbr-events-nats`, `mbr-kube` and `mbr-mail` install aws-lc-rs as the process provider, sqlx uses `tls-rustls-aws-lc-rs`, ring is no longer built, and `deny.toml` bans it. A service that installs its own provider first keeps it.
- Dependencies: every Rust and Node dependency moved to its latest release, including jiff 1, async-nats 0.53, sha2 0.11, hmac 0.13 and nkeys 0.6; the toolchain is Rust 1.100.1 (MSRV stays 1.99.1) and CI runs Node 26. Two are held back: testcontainers at 0.27, since testcontainers-modules 0.15 (latest) requires it, and TypeScript at 6.0, since typescript-eslint does not yet support 7.
- **Breaking** (016): `mbr-auth-core`'s `Identity` gains a `memberships` field and `ClaimsConfig` gains `memberships`, so struct literals of either type must add the field or end with `..Default::default()`. Both types now derive `Default`. Stored sessions deserialize unchanged. With more than one provider registered, `mbr-auth-axum` serves `/auth/<id>/login` and `/auth/<id>/callback`, and bare `/auth/login` returns 400 `provider_required`. See `docs/guides/auth-migration.md`.

### Added

- `mbr-imagegen` (019): an image-generation port with no default features.
  - `ImageGenerator` has `describe`, `health` and `generate` with a `CancellationToken`. `DynImageGenerator` is the cloneable handle and an `mbr-health` check.
  - Error codes are stable (`generator_unreachable`, `workflow_refused`, `out_of_memory`, `bad_output`, `cancelled`, `timeout`, `other`), and messages never carry the prompt or the address.
  - The API-format workflow loader fills `$prompt`, `$negative_prompt`, `$seed`, `$width` and `$height` as typed values in the parsed tree, with a SHA-256 fingerprint and `_` metadata keys.
  - Feature `comfyui`: `ComfyUi` cancels only its own run (interrupt if executing, dequeue if waiting, nothing if the queue is unreadable) and streams the result under a byte cap.
  - Feature `mem`: `MemGenerator`, a fixed PNG with delay, failure, out-of-memory and unreachable switches.
  - Feature `testkit`: the conformance suite both adapters pass.
  - Moved from ThunderForgeVTT's `thunderforge-imagegen`; see `docs/guides/imagegen.md`.
- `mbr-seal`: `Sealer::seal_secret` / `Sealer::open_secret` for credentials users bring themselves (021), over a re-exported `secrecy::SecretString`, plus `masked_hint`. They use the same MS1 format, binding and rotation as `seal`.
- `mbr-store-postgres`: `PgStore::begin_as(user_id)` and `rls::set_current_user` set `app.current_user_id` for one transaction, for row-level security policies (021). The guide is `docs/guides/user-secrets.md`.
- `make gc-build-dir` (020, run by `make gc`) prunes cargo 1.100+ build output, `target/*/build/<crate>/<hash>/`, which cargo-sweep 0.8 misses: each `<hash>` dir with no file modified within `GC_DAYS` goes, under cargo's build locks so a running build is skipped. Old-layout `build/<crate>-<hash>/` dirs are left to cargo-sweep. `--dry-run` previews. Generated projects get the same script and target (template set revision 5), kept identical to `scripts/gc-build-dir.sh` by `tests/shared_templates.rs`.
- `mbr-typst` (018): sandboxed, deterministic Typst rendering. A caller's template set, `Brand` (fonts, colours, logo) and JSON content render to a PDF, page text and optional PNG pages. Templates cannot reach the network, host files, packages, the clock or CSL parsing (`bibliography` and `cite` are removed), and the same inputs give byte-identical PDFs. Inter (OFL) is bundled. See `docs/guides/typst.md`.
- `@mbround18/k8s-sops-check` (018): a dependency-free CLI that fails a Kubernetes tree on unencrypted secrets, wrong SOPS recipients, Secret manifests with data, remote kustomize resources and data kinds without prune protection (exit 0 / 1 / 2, plus a render mode). `make k8s-check` now runs it on `templates/k8s`. See `docs/guides/k8s-sops-check.md`.
- `@mbround18/web-telemetry` (018): an opt-in consent-aware core under new subpaths (`./definition`, `./consent`, `./scrub`, `./core`, `./adapters/browser`): a definition allowlist, per-category consent, personal-data scrubbing, a bounded batching buffer, OTLP logs (default) or traces, and web-vitals as an optional peer. The existing `.`, `./browser` and `./faro` exports are unchanged.
- (017) Six units harvested from slam-usa, relicensed Apache-2.0 by their owner:
  - `mbr-mail`: outbound mail with `smtp` (lettre, rustls), `resend` (direct HTTP) and `mem` adapters, selected by `MAIL_PROVIDER`.
  - `mbr-botcheck`: proof-of-work sign-up challenges with a single-use, expiring `ChallengeLedger`.
  - `mbr-textcheck`: contact, link and caller-supplied term detection that reports categories, never text. No word list ships.
  - `mbr-ffmpeg`: contained ffprobe/ffmpeg with probe refusals, ladder, poster and image plans, and timeouts.
  - `mbr-event-feeds`: iCalendar and schema.org Event readers, with zones from jiff.
  - `@mbround18/a11y`: WCAG 2.2 AA contrast, axe, probes, exceptions and a Playwright reporter.
- 016 declared auth providers, route guards and passkey approval:
  - `mbr-auth-providers`: the `#[auth_providers(oidc(name = "keycloak"), github, discord, google, passkeys)]` declaration. Its env loader reports every missing setting in one error and never prints values; `<ID>_ENABLED` switches a provider off.
  - `mbr-auth-macros`: the proc macros, used through the runtime crates. Declaration mistakes fail at compile time.
  - `mbr-auth-core`: `Memberships` (`ScopedRole` at provider or resource scope, normalised `GroupPath` with subgroup matching, capped at 256 entries), `MembershipMapping` with `keycloak` and `generic` presets, and `Requirement` (`Role`, `Group`, `Any`, `All`).
  - `mbr-auth-oidc`: a Keycloak-first claims preset (realm roles, client roles, groups) plus `google`, with an `hd` allow-list and verified-email check.
  - `mbr-auth-oauth`: opt-in GitHub org/team mapping (`<P>_MAP_ORGS`, `<P>_MEMBERSHIP_ORGS`) and Discord guild/role mapping (`<P>_MAP_GUILDS`). When off, neither requests extra scopes or makes extra calls.
  - `mbr-auth-axum`:
    - `AuthStateBuilder::providers(..)` and per-provider routes;
    - `GET /auth/providers`;
    - the `AuthedUser` and `Guard<R>` extractors, `RequireLayer`, and `#[require_role]`, `#[require_group]`, `#[require_any]` and `#[require_all]` (feature `macros`), which return 403 `insufficient_role` / `insufficient_group`;
    - per-route passkey approval: `#[require_approval]` and `ApprovalLayer`, bound to the user, session, method, path, query and body digest, in `request` or `window` mode, with bearer exemptions;
    - a startup requirement audit on target `mbr_auth::audit`;
    - feature `otel` adds the counters `mbr_auth.logins`, `mbr_auth.guard.denials` and `mbr_auth.approvals`, with low-cardinality labels only.
  - `mbr-auth-passkeys`: `approval_start` and `approval_finish`. Login snapshots carry memberships.
  - `@mbround18/auth-client`: `withApproval`.
  - See `docs/guides/auth-providers.md`.
- `mbr-auth-store-mongo` (from 0.2.0, now on `main`): `MongoAuthStore` implements the 016 `UserDirectory::assigned`/`assign` memberships.

## [0.2.0] - 2026-11-24

### Added

- `mbr-auth-store-mongo`: `MongoAuthStore`, the `mbr-auth-core` `SessionStore`, `UserDirectory` and `ChallengeStore` ports over an existing `mbr-store-mongo` `MongoStores` (no second client). `MongoAuthStore::new(&stores)` reconciles its indexes (`user_id_created_at`, and the TTL indexes `gc_at_ttl` and `expires_at_ttl`) on `auth_sessions`, `auth_users`, `auth_user_epochs` and `auth_challenges`. Only token hashes are stored. Challenge `take` is one `findOneAndDelete`, and `touch` and epoch bumps are single atomic updates, so a standalone server is enough. Health check `auth-store-mongo`. Passkeys and recovery codes are not implemented yet. `mbr-auth-axum` gains a `mongo` feature (`mbr_auth_axum::store::mongo`), `mbr-auth-testkit` a `mongo` feature (`DebugDump`), and `cargo test -p mbr-auth-store-mongo --features integration` runs the session conformance suite against MongoDB 7.

## [0.1.0] - 2026-11-09

### Changed

- Relicensed the repository and every crate and package under Apache-2.0 only (was `MIT OR Apache-2.0`). `LICENSE` holds the Apache 2.0 text; `LICENSE-MIT` is removed.

### Security

- `mbr-graphql-axum`: `POST` now rejects bodies that are not `application/json` or
  `application/*+json` with 415 (a missing `Content-Type` included). Before, a `text/plain`
  body was parsed as JSON, so a cross-site form could run a mutation if the session cookie was
  sent. Multipart uploads (feature `upload`) now need an `apollo-require-preflight` or
  `x-requested-with` header, else 400. Clients sending JSON with the right header are
  unaffected; `@mbround18/api-client` already does.

### Added
- `@mbround18/web-telemetry`: visitor telemetry for websites, generalised from offroad's. The core (`createTracker`, `otlpLogs`, `noopTracker`, the `Transport` port) has no DOM and now takes the scope name as an option; `./browser` adds `beaconTransport`, `optedOut`, `visitId`, `autoFlush`, `observeSections` and `referrerAttrs`; `./faro` is `startFaro` with `@grafana/faro-web-sdk` as an optional peer. `docs/guides/web-telemetry.md` has the same-origin nginx intake.
- 015 encounter capture: `mbr-tenancy` (tenants, members and roles, `authorize`, the shared ids with `ContextRef`/`SubjectRef`, and `Privacy` export, delete and retention purge over every `PersonalData` store), `mbr-codes` (raw scanner text to a `Reading`: SEMA 2026 badges, vCard, MECARD, URLs; `ReadPolicy`, `reread`, the `CodeResolver` port), `mbr-people` (people with per-field provenance where typed values win, and merge suggestions on strong keys only), `mbr-encounters` (encounters keyed one per scanned code per context, `Capture` to link or create the person, `record_pg` in one transaction with its outbox event, `encounters_recorded_total`), `mbr-gatherings` (gatherings with DST-correct opening hours and `select_now`), `mbr-annotations` (tags from a tag set, a note and a follow-up on any `SubjectRef`), `mbr-export` (OWASP formula-defused CSV and the `ExportSink` port), and `mbr-capture-wasm` with the `@mbround18/capture` package (on-device reading, FR-305 keys, outbox mutations, `barcodeDetectorSource`, `RepeatWindow`). Each storage crate has a `postgres` feature and an in-memory store; without `postgres` none pulls sqlx (`make deps-check`). `make capture-wasm` and `make capture-wasm-test` build and test the WASM; `make integration` runs the capture Postgres tests. The example service serves `/api/capture/*` and `/metrics`, with the crate migrations copied in as `0003`–`0007`, and example-web has a Capture page with the Playwright area `capture`. See `docs/guides/encounter-capture.md`.
- Opt-in sccache: this repo's Makefile and generated Makefiles export `RUSTC_WRAPPER=sccache` when `sccache` is on `PATH` and `RUSTC_WRAPPER` is not already set; nothing installs it, and builds without it are unchanged. Template set revision 4.
- 014 offline sync: `mbr-offline` (the client policy core, shipped to the browser as WASM: `Policy` with the send-outcome classifier, `Backoff` with full jitter and `parse_retry_after`, `ChunkPlan`, the AIMD upload `Limiter` (start 4, min 1, max 6), `Meter`, `Crc32` and `upload_id`; `wasm` and `ts` features), `mbr-idempotency` (`Idempotency-Key` replay for mutations: `IdempotencyStore` with `MemIdempotencyStore` and `PgIdempotencyStore` behind `postgres`, an axum layer, `idempotent_insert`/`Created<T>`, and the `auth` feature to key records by principal), `mbr-resumable` (out-of-order chunked uploads with per-chunk CRC32, a filesystem staging store, a `BlobStoreSink`, expiry `sweep`, and an axum router behind `axum`), and the `@mbround18/offline` package (IndexedDB outbox and upload queue, React hooks `useQueue`, `useWakeLock`, `useLeaveWarning`, `instrumentQueue` for OpenTelemetry, `registerOfflineShell`). `@mbround18/vite-config` gains `offlineShell`. `make offline-wasm` builds the WASM for the browser and for vitest, and `make offline-wasm-test` runs the policy fixtures through it. The example service serves `/api/uploads` (`UPLOADS_DIR`, default a temp directory) with an origin policy that accepts octet-stream bodies only on chunk PUTs, and accepts browser telemetry at `/otel/v1/logs` and `/otel/v1/metrics` (204, discarded). CI installs a pinned wasm-pack in the `bindings` and `e2e` jobs. Device data is not encrypted at rest; see `docs/guides/offline.md`.
- `make gc-incremental` (run before `build`, `test` and `lint`, and by `make gc`) caps `target/*/incremental`: the newest 2 builds per crate, then a 20 GiB per-profile limit, pruned under cargo's build locks so a running build is skipped. Tune with `GC_INCREMENTAL_KEEP` and `GC_INCREMENTAL_MAX_MB`. Generated projects get the same script and target (template set revision 3), kept identical to `scripts/gc-incremental.sh` by `tests/shared_templates.rs`.
- This repo's CI and `templates/ci.yml` run through paws: fmt, clippy, bindings, deny, llms, probe and web are `paws run … -- make <targets>`, and the image build is `paws docker` on pull requests. `test`, `integration`, `integration-events`, `e2e` and `k8s-check` stay on the runner (they need Docker, browsers or kubeconform).
- 013 generated CI through paws: the `ci.yml` template runs `paws ci` / `paws run` / `paws docker` through `mbround18/paws/actions/paws-up`, a generator-owned `paws.toml` pins the toolchains, and `make ci` runs the same pipeline locally. Template set revision 2, so `mbr sync --apply` brings existing projects across.
- 013 generator (complete): `mbr-toolchain` (`detect`/`detect_all` through `mbr-mcp-runner`, `judge` with the Node-LTS / Rust-within-3-minors / pnpm-latest-major / end-of-life policy, `resolve` with `prefer_lts` and `strict`, `doctor` rows, an embedded release snapshot plus a 24 h file cache, and endoflife.date and GitHub feeds behind `fetch`), `mbr-mcp-clap` (a clap CLI's leaf subcommands as MCP tools with JSON Schema from clap args, `Bridge::annotate`, `confirm` for destructive tools, `MCP_READ_ONLY`, in-process and subprocess modes, and `mcp install|uninstall` for Claude, Gemini and Copilot configs), `mbr-gen` (spec validation, minijinja templates for six kinds and twelve capabilities, `mbr.toml` ownership manifest, `plan_new`/`apply`, `plan_sync`/`adopt`, `add` merging into `Cargo.toml` and `compose.yaml`), and the `mbr` binary with `new`, `add`, `sync`, `upgrade`, `doctor` and `mcp`; `docs/guides/generator.md`; `make deps-check` asserts `mbr-toolchain` has no `reqwest` without `fetch`.
- 012 TypeScript packages: `mbr-contract-kit` (`canonical_sdl`/`sdl_hash_str` shared byte-for-byte with the TypeScript side, `export_ts` for ts-rs bindings behind `ts`, a `wasm` feature with `Tsify`/`wasm_bindgen` re-exports, and `mk/bindings.mk` with `bindings`, `bindings-check` and `wasm-check` driven by `BINDINGS_CRATES`/`WASM_CRATES`/`WASM_FEATURES_<crate>`), `example-contracts` under `apps/example-service/contracts` (reference `Me`, `Note`, `PublicFlags` and constants), and six source-only packages pinned by git tag: `@mbround18/contracts` (generated schema types, typed documents, ts-rs types, `CONTRACT_SDL_HASH`, `./canonical`, `./codegen` with `defineCodegen`), `@mbround18/api-client` (`createApiClient` over urql with an access-event error exchange, `createRequest` and the lite `request` with CSRF, marker header and contract hash), `@mbround18/auth-client` (`createUnauthenticatedStore`, `urqlAuthExchange`, `AuthGate` with a single redirect per page load, `useMe` over `MeDocument`, `signInHref` limited to same-origin login URLs, `signOut`, passkey helpers under `./passkeys`), `@mbround18/vite-config` (`vitePreset` with `/graphql` and `/auth` proxy, vendor chunk groups, Brotli on build, CSP check), `@mbround18/playwright-config` (`definePlaywrightConfig` with one project per feature area, a serial project, `.e2e-env` files) and `@mbround18/wasm-loader` (`createLazyWasm`, `viteWasmAlias`); a `bindings_mk` integration test (ignored, needs pnpm); `docs/guides/adopting-ts-packages.md` and the nats-map dry run `docs/guides/migration-nats-map-web.md`.
- 011 MCP (complete): `mbr-mcp-core` (`serve_stdio` with stderr-only logging, `CommonCli`/`common_cli!`, `server_info!`, result helpers `failed`/`with_structured`/`respond`/`internal`, `schema::compact`, `Budget` with the `[N skipped: …]` footer and `MAX_MAX_BYTES` 400 000, `text` helpers, `guard` (`ReadOnly`, `require_confirm`, `annotations::set`), shared `CwdParam`/`EngineParams`, `testing::assert_all_tools_served`, the `minimal-stdio` example), `mbr-mcp-runner` (`CommandRunner`/`DynRunner`/`SystemRunner` with deadline kill, `ScriptedRunner` behind `testing`), `mbr-mcp-http` (`MountTable` over rmcp streamable HTTP with loopback-only hosts, 1 MiB body limit and auth required by default, constant-time `bearer_auth`, `identity_from_context`, `Tokens`), `mbr-mcp-testkit` (`StdioClient`, `duplex_client`, `FakeBin`, `assert_tools_advertised`, `assert_tools_match_snapshot` with `MBR_UPDATE_SNAPSHOTS`, `build_example`), `mbr-mcp-install` (atomic, idempotent `mcpServers` merge for Claude, Gemini and Copilot; `cli` bin), `mk/mcp.mk`, and `docs/guides/mcp.md`. Adopting `text`/`budget` changes fileops output to dockerops' format; `Budget::resolve(Some(0))` means the default budget, not zero.
- 010 graphql + flags (complete): `mbr-graphql-axum` (`GraphqlApp` builder with POST/GET batch execution, WebSocket subscriptions with a `connection_init` hook closing `4403`, `GraphiQL` behind `GRAPHQL_PLAYGROUND`, depth/complexity limits from `GRAPHQL_MAX_*`, introspection off in release, upper-case `extensions.code` with masked `INTERNAL` errors, `RequestContext`, `export-schema` clap args; feature `flags` injects one `mbr-flags` snapshot per operation; feature `contract` (wasm-compatible) adds `CanonicalSdl`, `assert_sdl_matches`, `bless_or_assert` and `build::sdl_hash` served at `<path>/schema-hash` and `X-Contract-Hash`), `mbr-flags` (typed `FlagStore<F>` with all-or-nothing `reload()`, `MemSource`/`FileSource`/`EnvSource`, scope overrides, `axum` `FlagsLayer`/`FlagsSnapshot`, `watch` file reloads, `testkit::assert_source_contract`), `packages/contracts/schema.graphql`, `make schema-check`/`schema-bless`/`wasm-check` (the last in `make check` and a CI `wasm` job), `docs/guides/graphql-and-flags.md`, and the example service's `/graphql`, `/api/flags` and `export-schema`.
- 009 kube (complete): `mbr-kube` (`PodEnv` from the Downward API with no features; `client` with `client()`, `KubeClient::builder()`, `LazyClient`, `is_in_cluster()`; `controller` with `watch::reflect_into`, `controller::ControllerRun` (bounded concurrency, `default_error_policy`, graceful shutdown, `gate_on`) and `finalizer`; `crd` with `crd::print_yaml`, `crd::write_all` and the `CrdArgs` clap group; `leader` with `lease::LeaderElection` (client-go algorithm and defaults, local-clock expiry, `ControllerRun::when_leader`); `flux` with read-only `Kustomization`/`HelmRelease` and `FluxObject::is_ready`; `events` with the `recorder::Events` publisher; `testkit` with `MockApiServer`/`mock_client`), the `mbr-probe` static binary for distroless health probes, `templates/k8s` (Kustomize base for `fluxified`: hardened Deployment, Service, probes, NetworkPolicy, SOPS secret generator), `make k8s-check` (render, hardening grep, kubeconform when installed), `make probe-build`, `make kind-integration` (ignored tests against a kind cluster), `make deps-check` asserting `mbr-kube --no-default-features` pulls no kube crates, `docs/guides/kubernetes.md`, and the `controller` example with a `crd` subcommand plus a committed CRD guarded by a drift test.
- Housekeeping: `scripts/clean-house.sh` removes only containers labelled `org.mbround18.shared=test` (every testkit helper and integration test now sets it), skips while this checkout's tests run and never fails; the Makefile test targets run it after every run, `make clean-house` adds `gc`, and the Spec Kit `after_implement` hook (`.specify/extensions.yml`, skill `speckit-housekeeping`) runs it after `/speckit-implement`.
- 008 events (complete): `mbr-events-core` (`Event`/`Envelope<T>` with UUID v7 ids and `Mbr-*` headers, `Publisher`/`Subscriber` ports with `DynPublisher`/`DynBus`, `Backoff` tables, `ConsumerSpec` with `NATS_CONSUMER_*` overlay, `ConsumerLoop` with ack/nak/term, dead-lettering to `<subject>.dead`, consumer recreation and bounded drain, `Memory` bus behind `mem`), `mbr-events-nats` (`ConnectionManager` with TLS required by default, exactly-one-family `CredentialSpec` from `NATS_*`, `HealthCheck` `nats`, `NatsBus` publisher and durable pull consumers, `ensure_stream`/`StreamSpec` with `StreamConflict` drift reporting, `Bus::from_env` with the debug-only `Memory` fallback, `NatsArgs` behind `clap`, W3C trace propagation behind `otel`, `Kv` trait with `JetStreamKv`/`MemoryKv`, `Lease` and `Switches`), `mbr-events-outbox` (`Outbox::enqueue` in the caller's `sqlx` transaction, `spawn_relay`/`relay_once` with `FOR UPDATE SKIP LOCKED`, `RelayConfig` from `OUTBOX_*`, `RelayWaker`, `OutboxHealth`), `mbr-events-testkit` (`publisher_suite`, `subscriber_suite`, `consumer_loop_suite`, `outbox_suite`, `ScriptedHandler`, `AckRecorder`, `ReplayLog`, `tracing_capture`, `containers::nats` with token/user-password/NKey/creds variants and a restartable server); `ConnectionManager::connect` installs `ring` as the rustls provider so trees that also carry reqwest (`aws-lc-rs`) do not panic on the first handshake; `docs/guides/events.md`; `make integration-events` and the matching CI job; `example-service` publishes `OrderPlaced` from `POST /orders` (through the outbox when Postgres is configured), runs the `mailer` consumer and reports `nats`, `outbox` and `consumer:mailer` in readiness.
- 007 storage (complete): nine crates `mbr-store-core`, `mbr-store-postgres`, `mbr-store-mongo`, `mbr-blob-core`, `mbr-blob-s3`, `mbr-blob-fs`, `mbr-seal`, `mbr-cache-redis`, `mbr-store-testkit`; `docs/guides/storage.md` (choosing a store, environment table, TLS rule, health registration, migration recipes for finops/fathom/viki/offroad, LISTEN/NOTIFY deferred); `make deps-check` (no `sqlx`/`tokio-postgres` in the non-Postgres crates, every storage crate builds with `--no-default-features`) wired into `make check` and the clippy CI job. `mbr-seal` writes the `MS1` envelope (XChaCha20-Poly1305, `chacha20poly1305` 0.11, `MASTER_KEY_V<n>` rotation); Postgres crates pin `sqlx` 0.9 so one driver version unifies across adopters.
- 007 storage Mongo (Phase 8): `mbr-store-mongo` `MongoConfig` (`new`/`from_env`/`from_lookup` over `MONGODB_URI`, `MONGODB_URI_FILE`, `MONGODB_URI_BASE64`, `MONGODB_DANGER_PLAINTEXT`; `check` requires a database in the URI path and TLS off loopback with `mongodb+srv://` counting as TLS, names only the host, never echoes the URI; redacted `Debug`), `MongoArgs` behind `clap` (`--mongodb-uri[-file]`, hidden `_BASE64`/danger flag, `into_config`), `MongoStores::connect` (one `Client`, `server_selection_timeout`/`connectTimeoutMS` 5 s default, connect-time `ping`, `client`/`database`/`collection<T>`, `ensure_indexes(&[IndexSpec])` with named indexes so re-runs are no-ops and a conflicting definition is `Config`, `HealthCheck` `mongodb` with `ping` within 2 s and span `db.ready_check` `db.system="mongodb"`, redacted `Debug`), `IndexSpec` (`unique`/`sparse`/`expire_after`/`partial_filter`/`model`), `MongoKv<V, C: Clock>` (`KvStore` over `{_id, value, expires_at}` with `ttl_index`/`ensure_indexes`, read-side expiry against the injected clock, anchored `$regex` + `_id > cursor` paging, `db.kv.*` spans), `classify`/`ResultExt` (duplicate key → `Conflict` with the index name from write, insert-many, bulk-write and command errors; server selection, I/O, DNS, pool cleared, retryable labels and codes → `Unavailable`; authentication, invalid argument, TLS config and index conflicts → `Config` with fixed text); integration tests cover the closed-port timeout, TTL/unique/partial index reconciliation, duplicate keys, expiry, health after `stop` and the kv conformance rows.
- 007 storage cache (Phase 7): `mbr-cache-redis` feature `redis` with `RedisConfig` (`new`/`from_env`/`from_lookup` over `REDIS_URL`, `REDIS_URL_FILE`, `REDIS_URL_BASE64`, `REDIS_DANGER_PLAINTEXT`, `REDIS_DEGRADE_ON_ERROR`; `check_tls` requires `rediss://`/`valkeys://` off loopback and names only the host; redacted `Debug`), `RedisCache::builder(service)`/`RedisCacheBuilder` (`degrade_on_error`, `danger_plaintext`, `response_timeout`, `connect`, `connect_env`) over exactly one `redis::aio::ConnectionManager` (exponential reconnect capped at 5 s, 2 s response timeout) shared by every clone, JSON values with `SET EX` TTLs rounded up to seconds, `SET NX EX` locks with 16-byte random tokens released by a compare-and-delete Lua script, `LPUSH`/`BRPOP` queues on a dedicated connection per blocking pop, degraded `get`/`set`/`delete` with a `warn!` when opted in, `classify` (`RedisError` → `Unavailable`/`Config`/`Other`), `HealthCheck` `redis` (`PING` within 1 s, otherwise `Degraded("redis: unreachable")`), `cache.*` spans with `db.system="redis"`; integration tests pin one connection per instance, pause/unpause recovery and the TLS rule.
- 007 storage sealing (Phase 6): `mbr-seal` `MS1` envelope format (`Sealer::seal`/`open`/`rewrap`/`key_version`, `RecordBinding` canonical AAD binding table/id/tenant/schema version, XChaCha20-Poly1305 data keys wrapped under versioned master keys), `MasterKey` (`from_bytes`/`from_file` with Unix mode check and `allow_permissive_mode` warn/`from_env`/`from_lookup`; hex, raw or base64 material; zeroised, redacted), `KeyRing` (`new`/`with_retired`/`from_env`/`from_lookup` over `MASTER_KEY`, `MASTER_KEY_FILE`, `MASTER_KEY_BASE64`, `MASTER_KEY_VERSION`, `MASTER_KEY_V<n>`), `SealerBuilder::random` for deterministic tests, committed known-answer vectors `tests/vectors/ms1.json`; feature `legacy` (`open_finops_v1`, `open_fathom_ks1`) and `unbound-aad` (`Legacy::viki_v1`, `Sealer::open_viki_v1` after `unbound_aad()`); `example-service` gains `--master-key-file`/`MASTER_KEY_FILE` with a startup seal/open self-test.
- 007 storage blobs (Phase 5): `mbr-blob-fs` `FsBlobStore`/`FsBlobStoreBuilder` (atomic temp+fsync+rename writes, 0700/0600 modes, `write_once`, `.mbrmeta` sidecars, weak inode/size/mtime etags, root-escape and symlink rejection, `HealthCheck` `blob_fs`; feature `digest` with `sha256_file`/`blake3_file`/`content_key` and BLAKE3 etags); `mbr-blob-s3` `S3Config::from_env`/`from_lookup` (`S3_*`), `BucketPrefix`, `S3BlobStore` over `object_store` (single put ≤ 16 MiB, 8 MiB × 4 multipart otherwise with abort on failure, conditional create, segment-aware prefix listing, `delete_prefix`, `HealthCheck` `s3`), `Presign` for GET/PUT/`upload_ticket` signed for `S3_PUBLIC_ENDPOINT`, `classify`/`scrub_text` so no error carries a signature, and behind `bucket-admin` `ensure_bucket(create)`/`apply_cors`/`CorsRule`/`default_cors` via SigV4; `mbr-store-testkit::containers::minio` now waits for RustFS to answer HTTP; `example-service` gains `--blob-dir`/`BLOB_DIR` with the hard health check `blob`.
- 007 storage Postgres (Phase 4): `mbr-store-postgres` `paging::fetch_page` (keyset paging via row-value predicates on Postgres and SQLite, tuple keysets up to arity 4), `lock::{advisory_xact_lock, key_for}` and `jobs::PgJobQueue` (`JobQueue` over `mbr_jobs` with `FOR UPDATE SKIP LOCKED` claims, SQL-side backoff, injectable clock, validated table name; `jobs::JOBS_MIGRATION`); `mbr-store-testkit` conformance `ignore` flag now carries the Docker reason.
- 007 storage Postgres (Phase 3): `mbr-store-postgres` `PgStore`/`PgStoreBuilder` (TLS enforcement for non-loopback hosts, owner-connection migrations, `app_role` validation and per-connection `SET ROLE`/`statement_timeout`, eager acquire, `HealthCheck`, redacted `Debug`), `classify`/`ResultExt` SQLSTATE → `StoreError` mapping, `migrate!`/`migrations_build_script!`, `SqliteStore` (feature `sqlite`), `SchemaHarness` (feature `testkit`); `example-service` gains `build.rs`, `migrations/0001_init.sql` and the hard health check `postgres` for `postgres://` URLs.
- 007 storage core (Phase 2): `mbr-store-core` (`StoreError`, keyset `Cursor`/`Page`/`Limit`, `KvStore` and `JobQueue` ports, `MemoryKv`/`MemoryJobQueue` behind `mem`), `mbr-blob-core` (`BlobKey`, `Body`, `BlobStore`/`Presign` traits, `BlobError` with `scrub_url`, `Prefixed`, `DynBlobStore`, `MemoryBlobStore` behind `mem`), `mbr-cache-redis` core (`KeyNamespace`, `Cache` trait, `LockGuard`, `get_or_compute_with`, `CacheError`, `MemoryCache` behind `mem`) and `mbr-store-testkit` (five conformance macros/suites, `bytes`/`stream_of`, and behind `integration` the `containers::{postgres, mongo, redis, minio}` helpers that share a container while held and remove it on the last drop).
- 007 storage skeletons: `mbr-store-core`, `mbr-store-postgres`, `mbr-store-mongo`, `mbr-blob-core`, `mbr-blob-s3`, `mbr-blob-fs`, `mbr-seal`, `mbr-cache-redis`, `mbr-store-testkit` (APIs land task by task); `make test-integration` runs every `#[ignore]` container test.
- `mbr-server`: `serve`/`serve_with` (hyper-util auto HTTP/1.1 + HTTP/2, `ConnectInfo`, header-read timeout, accept backoff), `ServeOptions` (`SHUTDOWN_DRAIN_TIMEOUT`, `on_shutdown`, `health`, `telemetry`), `HealthRoutes` with the `serving` readiness flag, `shutdown_signal`, `ServeError` → `StartError`, `spawn`/`ServerHandle` for tests, and (feature `tls`) `TlsListener` (TLS 1.3, ring, ALPN, bounded handshakes, PROXY protocol v2 from trusted CIDRs), `TlsAcceptorConfig::from_config`, `RedirectListener`/`redirect_router`. Guide: `docs/guides/server.md`.
- `mbr-server-layers`: `Hardening` stack (body limit, load shed + concurrency limit, rate limit, timeout, metrics, trace, security headers with `Csp`, compression, `x-request-id`, CORS allow-list, `OriginGate`) configured from `BODY_LIMIT_BYTES`, `CONCURRENCY_LIMIT`, `REQUEST_TIMEOUT_SECS`, `REQUEST_TIMEOUT_STATUS`, `HSTS`, `CSP`, `CORS_ALLOWED_ORIGINS`, `FRONTEND_URL`, `RATE_LIMIT_RPS`/`RATE_LIMIT_BURST`; `tests/env_docs.rs` keeps the guide in step.
- `mbr-spa`: `StaticSite`/`SiteService` fallback for a built SPA (history fallback, `404.html`, immutable `/assets/`, `.br`/`.gz`, JSON 404 under API prefixes, traversal-safe) and (feature `clap`) `from_args`/`try_from_args`.
- `example-service`: binds its port with `mbr-server`, hardened by `mbr-server-layers`, optional `mbr-spa` fallback and TLS + redirect listener; process-level tests for graceful shutdown and telemetry degradation.
- `mbr-telemetry`: `TelemetryConfig` from `OTEL_*`/`<P>_*` variables through `Lookup`, `init`/`try_init` that never fail (console-only without a collector, degrade with one warning on exporter trouble), OTLP traces/metrics/logs over HTTP (`otlp-http`) or gRPC (`otlp-grpc`) with rustls, `Guard::shutdown().await`, exporter-noise throttling, panic hook, `<P>_OTEL_REQUIRE_PRIVATE` endpoint check, (feature `axum`) `trace_layer()` with OTel HTTP semantic conventions and redaction, W3C propagation helpers, (feature `metrics-text`) `TextMetricsBridge`, (feature `config-clap`) `From<OtelConfig>`, and (feature `testing`) `testing::in_memory()`. `example-service` calls `init`/`shutdown`. Guide: `docs/guides/telemetry.md`.
- `mbr-metrics-text`: dependency-light Prometheus text registry with declared label values (`Registry`, counters/gauges/histograms, `Typed*` with `LabelValue`, deterministic `render`, `snapshot`) and (feature `axum`) `metrics_router`. Guide: `docs/guides/telemetry.md`.
- `mbr-config`: `Loader::env_ignore(keys)` / `LookupEnv::ignore` keep another crate's `PREFIX_*` variables (such as `mbr_telemetry::env::PREFIXED_KEYS`) out of a `deny_unknown_fields` settings struct.
- `mbr-errors`: `ApiError` with simple or RFC 9457 problem-details bodies, exactly-once logging with `error.kind`, task-local `request_id::scope`, `From` impls for `serde_json`, `sqlx`, `reqwest`, axum rejections and an async-graphql `ErrorExtensions` + `classify`. Guide: `docs/guides/errors.md`.
- `mbr-health`: `HealthCheck` trait with object-safe `DynHealthCheck`, `HealthChecks` registry (hard/soft, per-check timeout, panic isolation, `health.check` spans), `Report` text/JSON, `Readiness` flags with `max_cycle_age`, `testkit::assert_check_contract`, and (feature `axum`) `health_router` for `/healthz`, `/health/live`, `/readyz`, `/health/ready`. Guide: `docs/guides/health.md`.
- `mbr-testkit`: `Clock`/`RandomSource` traits with `SystemClock`/`OsRandom` and deterministic `FakeClock`/`FakeRandom`.
- `mbr-testkit-http`: `oneshot`/`send_json`/`get_json`/`get_bytes`, `RequestBuilderExt`, real-port `spawn`, `capture_logs`; re-exports `mbr-testkit`. `example-service` gains `app()` with `health_router` and `GET /api/boom`, tested in memory.
- `mbr-config`: `NAME`/`NAME_FILE`/`NAME_BASE64` secret resolution over injectable `Lookup` + `FileReader`, figment `Loader` (defaults < TOML < `PREFIX_SECTION__KEY` env < CLI) with validation, standard clap arg groups (listen, static files, telemetry, database, TLS), `check-config` subcommand body with redacted TOML output, `StartError`/`Exit` with exit codes 0/1/2/3. `example-service` wires it and gains `check-config`. Guide: `docs/guides/config.md`.
- Workspace foundation: Cargo + pnpm workspaces, toolchain pin (1.99.1 / edition 2024), lint, deny and fmt policy, Makefile with `gc`, CI with SHA-pinned actions, cargo-chef distroless Dockerfile template, `xtask llms` generator with drift check, `example-service` placeholder.
