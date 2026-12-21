# mbr-feed-core

Follow an append-only table and deliver each new row once per process, including rows whose
transactions commit out of id order. Wakes (database notifications) only shorten the wait; a
regular poll does the delivering, so a lost wake costs latency, never a row.

```toml
[dependencies]
mbr-feed-core = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0" }
mbr-feed-postgres = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.5.0" }
```

- `Feed::builder(name, source, sink).spawn()` runs the loop. Each read runs in its own task under
  a timeout, so a hung, failing or panicking source is counted and the feed carries on.
- `Relay` is the delivery rule on its own: rows go out as soon as they are seen, and the cursor
  only passes rows older than the commit grace (2 s by default).
- `TopicRouter` and `RouterSink` fan rows out to subscribers by key (a world, a room, a user).
- `FeedHandle` gives `wake`, `wake_on`, `metrics`, `health` (an `mbr-health` check) and `stop`.

Guide: [`docs/guides/feed.md`](../../docs/guides/feed.md). Spec:
[`specs/035-pg-change-feed`](../../specs/035-pg-change-feed/spec.md). The Postgres adapter is
[`mbr-feed-postgres`](../mbr-feed-postgres/README.md).
