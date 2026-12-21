# Data Model: mbr-cache-local (036)

## CacheConfig

| Field | Default | Rule |
|---|---|---|
| `name` | required | `[a-z0-9_]{1,40}`. Used as the namespace on the wire and as the metrics label |
| `ttl` | required | > 0, monotonic |
| `max_entries` | required | ≥ 1 |
| `max_load_time` | 30 s | > 0. Tickets older than this are refused (R2) |
| `salt` | none | 32 bytes (`SecretBox`). Required to attach a transport |

## Entry

| Field | Type | Rule |
|---|---|---|
| `digest` | `[u8; 16]` | The map key. The plain key is never stored |
| `value` | `V: Clone` | Returned by `get` as a clone |
| `stored_at` | `Instant` | The entry expires at `stored_at + ttl` |
| `seq` | `u64` | Insertion order, so eviction is unique and stable |

## Generations

| Field | Type | Rule |
|---|---|---|
| `generation` | `u64` | Bumped by every forget, local or remote, and every clear |
| `forgotten` | `HashMap<digest, (u64, Instant)>` | The generation and time of each key's last forget. Pruned after `max_load_time` |
| `cleared_at` | `u64` | The generation of the last clear |

## Ticket

| Field | Rule |
|---|---|
| `digest` | The key's digest |
| `issued` | `generation` at the time the ticket was issued |
| `issued_at` | `Instant`. A fill older than `max_load_time` is refused |

`Ticket` is not `Clone`, and `fill` takes it by value, so one read fills at most once.

### When a fill is accepted

A fill is accepted only when all three hold:
- `forgotten[digest].0 <= issued`
- `cleared_at <= issued`
- `now − issued_at < max_load_time`

Otherwise it is counted in `refused_fills`.

## Invalidation (wire)

`v1:<namespace>:<hex32>[,<hex32>…]`, ASCII, at most 8,000 bytes per payload.

Parsing is strict:
- The version must be `v1`.
- The namespace must match one this process attached.
- Every digest must be exactly 32 lowercase hex characters, with at most 190 per payload.

Anything else is counted in `bad_payloads` and dropped.

## Received

| Variant | Effect |
|---|---|
| `Payload(String)` | The cache parses it; for its own namespace it forgets each digest and counts `forgets_remote`, otherwise it counts `bad_payloads` |
| `Gap` (also a lagging receiver) | Every attached cache clears and counts `clears` |

## Lifecycle of a key

```text
absent --ticket--> (loading) --fill ok--> cached --ttl--> absent
                         \--forget/clear before fill--> fill refused (absent)
cached --forget (local or remote) / clear / evict--> absent
```
