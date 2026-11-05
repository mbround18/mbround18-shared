## Purpose
Reference wiring of the mbround18-shared crates into one axum service. Read its `main.rs` to see how config, telemetry, health, auth and storage are stitched together; copy what you need.

## When not to use
- Never depend on this crate. It is a worked example, not a library.

## Features
None.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `PORT` | `8080` | Listen port (arrives with feature 002). |

## Wiring example
```rust
fn main() {
    println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
}
```

## Test adapter
None. The service is exercised by `templates/Dockerfile` and CI.
