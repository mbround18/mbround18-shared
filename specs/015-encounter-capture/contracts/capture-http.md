# Contract: example-service capture endpoints

Demo wiring only (products live in their own repos). Mem stores, one demo tenant and one demo gathering (`SEMA 2026`, `America/Los_Angeles`, always open in the example). Errors are `application/problem+json` (003) with codes from each crate's `codes` module.

| Method and path | Body | Response |
|---|---|---|
| `POST /api/capture/encounters` | `{ context?, raw?, name?, organization?, occurred_at, ended_at? }` (FR-306); `context` defaults to the demo gathering | `201 { encounter, person?, again }`; a repeat on the natural key is `200` with `again: true`; `422` `invalid` (the message names the field and the rule: empty encounter, too long, ends before it starts) |
| `GET /api/capture/encounters` | | `200 [{ encounter, person?, annotations }]`, newest first |
| `PUT /api/capture/encounters/{id}/annotations` | `{ tags?, note?, done? }` | `200 annotations`; `422` `unknown-tag`, or `invalid` for a note that is too long; `404` `not-found` for an unknown encounter |
| `GET /api/capture/export.csv` | | `text/csv` with the lead column spec (contracts/csv.md) |
| `GET /api/capture/now` | | `200 { gathering? }` from `select_now` |
| `GET /api/capture/tags` | | `200 ["hot", "samples", "collab", "shoot", "quote"]` |

- POST runs behind `IdempotencyLayer` (014): the client's `Idempotency-Key` is the FR-305 key from `encounterKey`.
- `occurred_at` is clamped to the server's now (FR-304).
- `encounters_recorded_total{how}` is on `/metrics`.
- `POST` and `PUT` honour `Idempotency-Key` (014): a retried request replays the stored response.
- Tags are matched exactly: `HOT` is an unknown tag, not `hot`.
