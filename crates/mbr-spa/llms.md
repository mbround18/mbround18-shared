## Purpose
Serve a built single-page app from the API's port as the router fallback. `StaticSite::new(dir)?` (requires `dir/index.html`) → `router.fallback_service(site.into_service())`. Per `GET`/`HEAD`: hidden or `..` segments → 404; API prefixes (`/api/`, `/graphql`, ... `DEFAULT_API_PREFIXES`) → JSON 404 `route_not_found`, never HTML; existing file → served with `Cache-Control` (`/assets/` immutable one year; HTML and service workers `sw.js`/`service-worker.js` `no-cache`; others 1 h), precompressed `.br`/`.gz` siblings when `Accept-Encoding` allows; missing file with an extension → 404; otherwise `<path>.html`, then `404.html` (status 404), then `index.html` (history fallback). Other methods → 405. Paths are canonicalised, so symlinks cannot escape `dir`.

## When not to use
- Do not use it for user uploads or anything written at runtime; it is for an immutable build output.
- Do not put it before `Hardening::apply` or ahead of API routes; it is a fallback.
- Do not use it when the frontend is served from its own origin (Vite dev server, CDN); set `CORS_ALLOWED_ORIGINS` in `mbr-server-layers` instead.

## Features
- `clap`: `StaticSite::from_args(&StaticDirArgs)` and `try_from_args` (`Ok(None)` when the default `./dist` is absent, logged at `info` under target `mbr_spa`) via `mbr-config`'s arg group.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `STATIC_DIR` | `./dist` | Read by `mbr-config` `StaticDirArgs` (`--static-dir`); an explicit directory must contain `index.html` or startup fails with exit 2 (`SiteError` → `StartError::Config`) |

## Wiring example
```rust
use axum::{Router, routing::get};
use mbr_config::args::StaticDirArgs;
use mbr_spa::StaticSite;

fn app(args: &StaticDirArgs) -> Result<Router, mbr_config::StartError> {
    let mut router = Router::new().route("/api/hello", get(|| async { "hi" }));
    if let Some(site) = StaticSite::try_from_args(args)? {           // feature `clap`
        let site = site.api_prefixes(["/api/", "/graphql"])?;        // JSON 404s under these
        router = router.fallback_service(site.into_service());
    }
    Ok(router)                                                        // then Hardening::apply(..)
}
```

## Test adapter
Point `StaticSite::new` at a `tempfile::tempdir()` holding `index.html` (and whatever assets the test needs) and drive the router with `mbr_testkit_http::get_bytes` / `oneshot`; `SiteService::site()` exposes the resolved `dir()`. No clock, environment or network is involved, so the service is deterministic as is.
