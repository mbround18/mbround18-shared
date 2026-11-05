# Data Model: TypeScript Packages and Contract Kit

Public API surface per package. Everything listed is exported from `src/index.ts` unless a subpath
is named. No `any` anywhere; all option bags are `readonly` interfaces.

## crates/mbr-contract-kit (Rust)

```rust
// features: default = [] (serde-only, wasm32-clean); graphql; ts; wasm
pub mod error { #[non_exhaustive] pub enum Error { Io(std::io::Error), MissingRequired(Vec<String>),
  BigIntEmitted { file: PathBuf }, FileCollision { file: PathBuf, types: [String; 2] }, Ts(String) }
  pub type Result<T> = core::result::Result<T, Error>; }

#[cfg(feature = "ts")]
pub struct ExportConfig<'a> { pub required: &'a [&'a str], pub constants: Vec<(String, serde_json::Value)> }
#[cfg(feature = "ts")]
pub struct Report { pub files: Vec<PathBuf> }           // sorted; includes index.ts and constants.ts
#[cfg(feature = "ts")]
pub fn export_ts<T: ts_rs::TS + ?Sized>(out_dir: &Path, cfg: ExportConfig<'_>) -> Result<Report>; // via ts_rs::export_all_into with Config::with_large_int("number")

#[cfg(feature = "graphql")]
pub use mbr_graphql_axum::contract::{assert_sdl_matches, bless_or_assert}; // 010 FR-008
#[cfg(feature = "graphql")]
pub fn canonical_sdl(sdl: &str) -> Result<String>;      // the form hashed by 010 sdl_hash and TS contract-hash
#[cfg(feature = "graphql")]
pub fn sdl_hash_str(sdl: &str) -> Result<String>;       // hex SHA-256 of canonical_sdl

#[cfg(feature = "wasm")]
pub use tsify_next::Tsify; pub use wasm_bindgen;
#[cfg(feature = "wasm")]
pub fn json_serializer() -> serde_wasm_bindgen::Serializer; // .serialize_maps_as_objects(true).serialize_large_number_types_as_bigints(false)
```

`mk/bindings.mk` variables: `BINDINGS_CRATES` (default `example-contracts`), `WASM_CRATES`
(default `mbr-contract-kit example-contracts`), `CONTRACTS_PKG` (default `packages/contracts`),
`BINDINGS_PATHS` (default `$(CONTRACTS_PKG)/src/generated-ts $(CONTRACTS_PKG)/src/generated $(CONTRACTS_PKG)/src/contract-hash.ts $(CONTRACTS_PKG)/schema.graphql`).

## @mbround18/contracts

```ts
export * from "./generated/schema";        // scalar aliases, object/input/enum types (enumsAsTypes)
export * from "./generated/graphql";       // <Op>Document: TypedDocumentNode<<Op>Query, <Op>QueryVariables>
export * from "./bridge";                  // export type * from "./generated-ts" (ts-rs types) + constants
export { CONTRACT_SDL_HASH } from "./contract-hash";   // string, 64 lowercase hex chars
export { defineCodegen } from "../codegen";            // (opts: CodegenOptions) => CodegenConfig   [subpath "./codegen"]
export interface CodegenOptions { readonly schema: string; readonly documents: readonly string[]; readonly out: string }
```

Generated names: `src/generated-ts/<TypeName>.ts` (one per `#[derive(TS)]` type), `src/generated-ts/index.ts`,
`src/generated-ts/constants.ts` (`export const <NAME> = <json> as const;`), `src/generated/schema.ts`,
`src/generated/graphql.ts`, `src/contract-hash.ts`, `schema.graphql`.

## @mbround18/wasm-loader

```ts
export type InitFn = (input?: string | URL | Request | Response | BufferSource | WebAssembly.Module) => Promise<unknown>;
export type WasmModule<M> = M & { readonly default?: InitFn };
export function createLazyWasm<M extends object>(load: () => Promise<WasmModule<M>>, wasmUrl?: string | URL): () => Promise<M>;
// subpath "./vite"
export function viteWasmAlias(name: string, pkgPath: string, stubPath: string): import("vite").Plugin;
```

## @mbround18/api-client

```ts
// constants.ts
export const MARKER_HEADER = "X-Requested-With" as const;
export const MARKER_VALUE = "@mbround18/api-client" as const;
export const REQUEST_ID_HEADER = "X-Request-Id" as const;
export const CSRF_HEADER = "x-csrf-token" as const;
export const CONTRACT_HASH_HEADER = "X-Contract-Hash" as const;
export const UNAUTHENTICATED_CODE = "unauthenticated" as const;      // 006 problem code
export const GRAPHQL_UNAUTHENTICATED_CODE = "UNAUTHENTICATED" as const; // 010 extensions.code

// errors.ts
export interface ProblemBody { readonly error: string; readonly loginUrl?: string; readonly requestId?: string; readonly [k: string]: unknown }
export class AccessError extends Error { readonly code: "unauthenticated" | "forbidden" | "unavailable"; readonly status: 401 | 403 | 503; readonly body: ProblemBody; readonly requestId: string }
export class HttpError extends Error { readonly status: number; readonly bodyText: string; readonly requestId: string }
export class GraphQLError extends Error { readonly errors: readonly GraphQLFormattedError[]; readonly extensions: Readonly<Record<string, unknown>>; readonly requestId: string }

// request.ts
export interface AccessEvents {
  onUnauthenticated(loginUrl: string): void;
  onForbidden(body: ProblemBody): void;
  onUnavailable(body: ProblemBody): void;
  onContractMismatch?(serverHash: string): void;
}
export interface RequestOptions {
  readonly markerHeader?: { readonly name: string; readonly value: string };
  readonly csrfToken?: () => string | undefined;
  readonly contractHash?: string;
  readonly requestId?: () => string;   // default crypto.randomUUID
}
export type FetchLike = (input: RequestInfo | URL, init?: RequestInit) => Promise<Response>;
export function createRequest(events: AccessEvents, fetchImpl?: FetchLike, opts?: RequestOptions): FetchLike;

// document.ts
export function document<R, V = Record<string, never>>(source: string): TypedDocumentNode<R, V>;

// lite.ts (imports graphql + ./request only, never urql)
export function request<R, V>(doc: TypedDocumentNode<R, V>, vars: V, signal?: AbortSignal, transport?: { url?: string; fetch?: FetchLike }): Promise<R>;

// urql.ts
export interface ApiClientOptions { readonly url?: string; readonly events: AccessEvents; readonly exchanges?: readonly Exchange[]; readonly request?: RequestOptions; readonly fetch?: FetchLike }
export function createApiClient(opts: ApiClientOptions): Client;   // [cacheExchange, errorExchange(events), fetchExchange], preferGetMethod: false
export function errorExchange(events: AccessEvents): Exchange;
```

## @mbround18/auth-client

```ts
export const SIGNED_IN_BEFORE_KEY = "mbr:signedInBefore" as const;
export { UNAUTHENTICATED_CODE, GRAPHQL_UNAUTHENTICATED_CODE } from "@mbround18/api-client";

export interface LocationLike { readonly origin?: string; readonly pathname: string; readonly search: string; readonly hash: string }
export function signInHref(loginUrl: string, location: LocationLike): string;   // same-origin only; return_to encoded once; no nesting

export interface UnauthenticatedStore { signal(loginUrl: string): void; subscribe(cb: (loginUrl: string) => void): () => void; readonly count: number }
export function createUnauthenticatedStore(): UnauthenticatedStore;

export function urqlAuthExchange(store: UnauthenticatedStore, fallbackLoginUrl?: string): Exchange;   // default "/auth/login"
export function accessEventsFor(store: UnauthenticatedStore, extra?: Partial<AccessEvents>): AccessEvents; // wires api-client onUnauthenticated -> store.signal

export interface AuthGateProps { readonly store: UnauthenticatedStore; readonly fallback?: ReactNode; readonly children: ReactNode; readonly assign?: (href: string) => void }
export function AuthGate(props: AuthGateProps): ReactElement;   // location.assign(signInHref(...)) once per page load
export function resetAuthGateForTests(): void;

export interface UseMeResult<T> { readonly me: T | undefined; readonly loading: boolean; readonly error: CombinedError | undefined }
export function useMe<T>(query?: TypedDocumentNode<{ me: T }, Record<string, never>>): UseMeResult<T>;

export function signedInBefore(): boolean;       // false when localStorage unavailable
export function markSignedInBefore(): void;      // no-op when unavailable
export function clearSignedInBefore(): void;

export function signOut(fetchImpl?: FetchLike, path?: string): Promise<void>;   // POST /auth/logout via createRequest

// subpath "./passkeys"
export { browserSupportsWebAuthn } from "@simplewebauthn/browser";
export interface PasskeyClientOptions { readonly fetch?: FetchLike; readonly prefix?: string /* "/auth" */ }
export interface PasskeySummary { readonly id: string; readonly nickname: string | null; readonly createdAt: string; readonly transports: readonly string[]; readonly backupEligible: boolean; readonly backupState: boolean }
export interface RegisterResult { readonly credentialId: string; readonly recoveryCodes?: readonly string[] }
export function registerPasskey(nickname: string, opts?: PasskeyClientOptions): Promise<RegisterResult>;
export function loginWithPasskey(opts?: PasskeyClientOptions): Promise<void>;
export function listPasskeys(opts?: PasskeyClientOptions): Promise<readonly PasskeySummary[]>;
export function renamePasskey(id: string, nickname: string, opts?: PasskeyClientOptions): Promise<void>;
export function deletePasskey(id: string, opts?: PasskeyClientOptions): Promise<void>;
export function recoverWithCode(code: string, opts?: PasskeyClientOptions): Promise<void>;
```

## @mbround18/vite-config

```ts
export interface VitePresetOptions {
  readonly apiOrigin: string;
  readonly proxyPaths?: readonly string[];               // default ["/graphql", "/auth"]
  readonly codeSplitting?: { readonly d3?: boolean; readonly extra?: Readonly<Record<string, readonly string[]>> };
  readonly csp?: { readonly check?: boolean };
  readonly warmup?: readonly string[];
  readonly command?: "build" | "serve";                 // from defineConfig((env) => ...)
}
export function vitePreset(opts: VitePresetOptions): UserConfig;
export function brotliPlugin(opts?: { readonly minSize?: number; readonly quality?: number }): Plugin;
export function cspCheckPlugin(): Plugin;
export const VENDOR_GROUPS: Readonly<Record<"react" | "urql" | "d3", readonly string[]>>;
```

## @mbround18/playwright-config

```ts
export interface ProjectsOptions { readonly testRoot?: string /* "tests/e2e" */; readonly browsers?: readonly ("chromium" | "firefox" | "webkit")[]; readonly gpu?: "none" | "angle" }
export function defineProjects(featureAreas: readonly string[], opts?: ProjectsOptions): Project[];
export interface PlaywrightPresetOptions extends ProjectsOptions {
  readonly featureAreas: readonly string[];
  readonly port: number;
  readonly command: string;                              // e.g. "pnpm exec vite preview"
  readonly baseURL?: string;                             // default process.env.BASE_URL ?? `http://localhost:${port}`
  readonly globalSetup?: string; readonly globalTeardown?: string;
}
export function definePlaywrightConfig(opts: PlaywrightPresetOptions): PlaywrightTestConfig;
export function loadE2eEnv(project?: string, dir?: string /* ".e2e-env" */): { readonly path: string; readonly loaded: boolean };
```

## State and lifecycle notes

- `UnauthenticatedStore` is the only shared mutable state between urql and React; `count`
  increments on every `signal`, the gate redirects on the first and ignores the rest.
- The lazy WASM promise has three states: `undefined` → in-flight → resolved; rejection returns it
  to `undefined`.
- `CONTRACT_SDL_HASH` is immutable at runtime; a mismatch is reported, never acted on.
