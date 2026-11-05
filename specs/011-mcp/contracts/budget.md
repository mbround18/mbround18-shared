# Contract: Budget (`mbr-mcp-core::budget`)

| Item | Behaviour |
|---|---|
| `MAX_MAX_BYTES` | `400_000`. No request or flag may exceed it. |
| `Budget::new(limit)` | `limit` clamped to `MAX_MAX_BYTES`; `spent = skipped = 0`. |
| `limit()` / `spent()` / `remaining()` | `remaining = limit.saturating_sub(spent)`. |
| `is_exhausted()` | `remaining() == 0`. |
| `spend(n)` | Always counts (`saturating_add`); for frames/headers/footers that must be written. |
| `try_spend(n) -> bool` | All-or-nothing: if `n > remaining()` returns `false` and increments `skipped`; else spends. |
| `try_spend_str(&str) -> bool` | `try_spend(s.len())`. |
| `note_skipped()` | `skipped += 1` for omissions unrelated to bytes (e.g. unreadable target). |
| `skipped()` | Count of refused/omitted items. |
| `footer()` | `None` when `skipped == 0`; otherwise `[N skipped: raise max_bytes or narrow the request]`. Servers may append this to their own footers. |
| `resolve(requested, default)` | `None` or `Some(0)` → `default`; otherwise `min(requested, MAX_MAX_BYTES)`; `warn!` (target `mbr_mcp_core::budget`) once per call when clamping. |
| `Clone` | Not implemented (two copies would be two budgets). |

Migration notes:
- fileops: `Budget::new(Option)` → `Budget::new(Budget::resolve(req, DEFAULT))`; `exhausted()` → `is_exhausted()`.
- dockerops: `try_spend(&str)` → `try_spend_str`; `Budget::new(Some(0))` previously meant "nothing fits"; now resolve to default first. dockerops has no zero-budget callers (verified in `server.rs`); documented anyway.
