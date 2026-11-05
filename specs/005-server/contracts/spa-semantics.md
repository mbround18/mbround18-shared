# Contract: `StaticSite` request semantics

## API
```rust
let site = StaticSite::new("./dist")?;                      // requires dist/index.html
let site = StaticSite::from_config(&static_dir_config)?;
let site = StaticSite::try_from_args(&cli.static_dir)?;     // feature clap; Ok(None) when default dir absent and flag not given
let router = router.fallback_service(site.into_service());
```
Defaults: `api_prefixes = ["/api", "/graphql", "/auth", "/healthz", "/readyz", "/metrics"]`, `immutable_prefixes = ["/assets/"]`, `other_max_age = 3600 s`.

## Decision table (evaluated top to bottom)
| # | Condition | Response |
|---|---|---|
| 1 | method ∉ {GET, HEAD} | 405, `Allow: GET, HEAD`, empty body |
| 2 | percent-decoded path contains a segment equal to `..` or starting with `.` (e.g. `/.env`, `/.git/config`, `/a/../b`) | 404 `application/problem+json` code `not_found` |
| 3 | path equals an API prefix or starts with `<prefix>/` | 404 `application/problem+json` code `route_not_found` (never HTML) |
| 4 | path (other than `/`) resolves to a regular file under `dir` | 200 file; precompressed `.br`/`.gz` sibling if `Accept-Encoding` allows (`Content-Encoding`, `Vary: Accept-Encoding`); `Content-Type` by extension; `Last-Modified`, `ETag` as `ServeDir` sets them |
| 5 | not found and last segment has an extension (`/missing.js`, `/img/x.png`) | 404 `application/problem+json` code `not_found` |
| 6 | `/` or extensionless and `<dir>/<path>.html` exists (`/about` → `about.html`) | 200 HTML |
| 7 | extensionless and `<dir>/404.html` exists | **404** HTML (`404.html` body) |
| 8 | otherwise | 200 `index.html` (SPA fallback) |

`/` is served as `index.html` with 200 (row 6 behaviour: `index.html` is the `.html` file for the empty path). Directory paths other than `/` (`/docs/`) are treated as extensionless (`/docs/index.html` via row 6, else rows 7–8). Symlinks resolving outside `dir` are refused (404) by comparing canonical paths.

## Cache headers (added to every 2xx and to the 404 from row 7)
| Class | Rule | `Cache-Control` |
|---|---|---|
| Hashed asset | path starts with an `immutable_prefixes` entry | `public, max-age=31536000, immutable` |
| HTML | response `Content-Type` is `text/html` (rows 6–8, any `.html` file) | `no-cache` |
| Other | everything else (`/favicon.ico`, `/robots.txt`, `/manifest.webmanifest`) | `public, max-age=3600` |

Problem-body responses (rows 2, 3, 5) and the 405 carry `Cache-Control: no-store`.

## Startup
| Condition | Result |
|---|---|
| `dir` missing / not a directory | `SiteError::NotADirectory` → exit 2 |
| `dir/index.html` missing | `SiteError::MissingIndex` → exit 2 |
| `try_from_args`, flag not given, default `./dist` absent | `Ok(None)`; `info!("no static dir; API only")` |
| prefix not starting with `/` | `SiteError::InvalidPrefix` |

## Fixture (`crates/mbr-spa/tests/fixtures/dist/`)
`index.html`, `about.html`, `404.html`, `assets/app-abc123.js`, `assets/app-abc123.js.br`, `assets/app-abc123.js.gz`, `assets/style.css`, `favicon.ico`, `robots.txt`, `.hidden`, `docs/index.html`. A second fixture `dist-no-404/` omits `404.html` for row 8.

## Test obligations (`crates/mbr-spa/tests/spa_rules.rs`, via `mbr_testkit_http::oneshot`)
Every row of both tables, plus: `HEAD` returns headers without body; `Accept-Encoding: br` serves `.br` with `Content-Encoding: br`; no `Accept-Encoding` serves plain; `/api` and `/api/` and `/api/x` → problem 404, `/apix` → SPA fallback; `/assets/../index.html` → 404; `classify()` unit table in `src/path.rs`.
