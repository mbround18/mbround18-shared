# Quickstart: validating mbr-feed (035)

## Prerequisites

- The workspace toolchain.
- Docker, for the `integration` tests only.

## Core, no database

```sh
cargo test -p mbr-feed-core --all-features
```

What the tests show:
- **`relay`**: every interleaving of out-of-order commits and rollback gaps delivers each row once, and the cursor never passes an unsettled id (US1).
- **`feed`**: on a paused clock:
  - a wake shortens the wait, a storm of wakes coalesces, and a wake during a poll isn't lost (US2);
  - a hang, an error and a panic each bump their counter and delivery continues;
  - start-up waits for the source instead of guessing (US3).
- **`router`**: fan-out by topic, a lagging subscriber, and reaping (US4).

## Postgres

```sh
cargo test -p mbr-feed-postgres --features integration
```

What the tests show:
- **`race`**: two transactions take ids N and N+1, N+1 commits first, a poll runs, then N commits. It is repeated 100 times, and every row is delivered once (SC-001).
- **`wake`**:
  - with a 1 s interval, a row arrives within 100 ms of commit;
  - 1,000 notifications cost a few polls;
  - killing the listener's backend with `pg_terminate_backend` gives subscribers a `Notice::Gap` and a reconnect, and rows still arrive by the timer meanwhile (SC-002).
- **`source`**: the core's conformance suite passes against `PgSource`.
- **`trigger`**: the generated trigger notifies on insert, and bad identifiers are refused.

Containers carry the label `org.mbround18.shared=test`; `make clean-house` removes them.

## By hand

The README example, pointed at a local database:
1. Insert into the table from `psql`.
2. Watch the subscriber print the row.
3. Stop the database for 10 s: the feed's `errors` count rises, and when the database is back it resumes, with no row lost and none repeated.
