# Data Model: mbr-feed (035)

## RowStamp

| Field | Type | Rule |
|---|---|---|
| `id` | `i64` | Assigned in insert order (for example `BIGSERIAL`); ids may commit out of order |
| `at` | `SystemTime` | When the row was inserted, from the database's `clock_timestamp()` (R4) |

`Stamped` is implemented by the service's row type: `fn stamp(&self) -> RowStamp`.

## Batch<R>

| Field | Type | Rule |
|---|---|---|
| `rows` | `Vec<R>` | Rows with `id > after`, ascending by id, at most the batch size |
| `now` | `SystemTime` | The source's clock when it read the rows (the database's, for `PgSource`) |

## Relay

| Field | Type | Rule |
|---|---|---|
| `cursor` | `i64` | Every row with `id <= cursor` is settled: delivered, or never coming |
| `sent` | `BTreeSet<i64>` | Ids above `cursor` already delivered |

`absorb(batch, grace) -> Vec<R>` does three things:
1. Returns the rows not yet in `sent`, in id order, and adds them to `sent`.
2. Advances `cursor` through rows older than `now − grace`, in id order, stopping at the first younger one. Missing ids don't stop it, because a missing id was never seen.
3. Drops every entry in `sent` at or below the new `cursor`.

Invariants:
- `cursor` never decreases.
- Every entry in `sent` is above `cursor`.
- No row is returned twice while its id is above `cursor`.
- A row at or below `cursor` is never returned.

## FeedConfig

| Field | Default | Rule |
|---|---|---|
| `name` | required | `[a-z0-9_.-]{1,64}`, the metrics label |
| `poll_interval` | 100 ms | > 0 |
| `poll_timeout` | 15 s | ≥ `poll_interval` |
| `wake_gap` | 10 ms | ≤ `poll_interval` |
| `commit_grace` | 2 s | > 0 |
| `start` | `Start::AfterNewest` | or `Start::After(i64)` |

Invalid values fail `Feed::builder(..).spawn()` with `ConfigError`, before anything runs.

## FeedMetrics

The counters are `polls`, `sent`, `dropped`, `errors`, `panics`, `timeouts` and `wakes`, all `u64` and monotonic. Two gauges sit beside them: `cursor` (`i64`) and `started` (`bool`, true once the start position is known).

How to read them:
- `polls` rising while `sent` is flat: the table is idle.
- `polls` flat: the loop is stalled.
- `started` false: the loop is still waiting for the database.

## Feed lifecycle

```text
Waiting (no start position) --high_water ok--> Running --stop--> Stopped
Running: wait(interval | wake | stop) -> gap -> poll task (timeout) -> absorb -> publish -> reap
```

A poll that errors, panics or times out counts its kind and stays in Running.

## Notice (hub)

| Variant | Meaning |
|---|---|
| `Payload(String)` | One notification on the channel (at most 8,000 bytes, Postgres's limit) |
| `Gap` | The connection was (re)established; earlier notifications may be lost |

## TopicRouter<K, T>

It maps each `K` to a `broadcast::Sender<T>` with a fixed capacity.
- `publish` returns how many receivers it reached; 0 counts as `dropped`, not as an error.
- `reap` removes senders with no receivers.
