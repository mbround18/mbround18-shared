## Purpose
Alpha stores things. It is the first fixture crate.

## When not to use
- When you do not need to store things.

## Features
- `postgres`: Postgres adapter.
- `redis`: Redis adapter.

## Environment
| Variable | Default | Meaning |
|---|---|---|
| `ALPHA_URL` | none | Where alpha connects. |

## Wiring example
```rust
let store = mbr_alpha::Store::connect(cfg).await?;
```

## Test adapter
`MemoryStore` — in-memory, `MemoryStore::default()`.
