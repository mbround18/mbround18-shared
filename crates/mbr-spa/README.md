# mbr-spa

Serve a single-page app's `dist` directory as an axum fallback: history fallback to `index.html`,
`404.html`, immutable caching for `/assets/`, precompressed `.br`/`.gz`, JSON 404s for API
prefixes and traversal-safe paths.

```toml
[dependencies]
mbr-spa = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0", features = ["clap"] }
```

```rust
use mbr_spa::StaticSite;

let mut router = api_router();
if let Some(site) = StaticSite::try_from_args(&cli.static_dir)? {   // ./dist optional, STATIC_DIR must exist
    router = router.fallback_service(site.into_service());
}
```

Feature `clap` adds `from_args`/`try_from_args` over `mbr-config`'s `StaticDirArgs`. Decision
table for where the frontend lives: [`docs/guides/server.md`](../../docs/guides/server.md).
