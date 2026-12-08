# Bot check on sign-up

`mbr-botcheck` makes bulk account creation expensive without a third-party captcha. The
browser spends a second or two finding a number; a script creating thousands of accounts
spends that per account. This guide is for operators and integrators; crate wiring is in
[`crates/mbr-botcheck/llms.md`](../../crates/mbr-botcheck/llms.md).

## How it works

1. The sign-up page asks the server for a challenge. The server stores it and returns an
   id, a 16-byte salt (hex) and a difficulty in bits.
2. The browser finds a decimal `nonce` such that `SHA-256(salt ‖ nonce)` starts with that
   many zero bits. The crate's README has a 15-line TypeScript solver.
3. The form posts the id and the nonce with the rest of the sign-up.
4. The server takes the stored challenge out, checks its age, then checks the nonce.

Each challenge can be judged once. A second attempt with the same id is refused, and so is a
challenge older than five minutes.

## Settings

| Variable | Default | Meaning |
|---|---|---|
| `BOT_CHECK_PROVIDER` | `pow` | `pow` runs the check. `off` lets everything through and logs a warning at startup. Any other value stops the service at startup. |
| `BOT_CHECK_BITS` | `18` | Difficulty, from 8 to 26. Each step doubles the average work. |

Choosing the difficulty:

| Bits | Average hashes | Typical laptop | Typical phone |
|---|---|---|---|
| 14 | 16 thousand | instant | under a second |
| 18 | 260 thousand | 1 to 2 s | 2 to 5 s |
| 20 | 1 million | 4 to 8 s | 10 to 20 s |

Start at 18. Raise it while an attack is underway and lower it again afterwards; it is a
runtime setting, so a restart with a new value is enough.

## Outcomes

| Verdict | Meaning | Usual cause |
|---|---|---|
| `passed` | The nonce solves the challenge | A real browser |
| `missing` | No nonce was sent | Script disabled, solver failed, an old form |
| `failed` | Wrong nonce, unknown id, or a replay | A script, or a second submit of the same form |
| `expired` | The challenge is older than the TTL | The form sat open too long; ask for a fresh challenge |

Each verification emits a `botcheck.verify` span with `provider` and `verdict`. Watch the
ratio of `failed` to `passed`: a jump means someone is scripting the form. The nonce and the
challenge id are never recorded.

## Limits

- The ledger is in memory, per process, holding up to 10,000 live challenges (oldest
  evicted). Behind several replicas, route a visitor's sign-up to one replica, or store
  challenges in a shared store and call the driver's `check` directly.
- Proof of work raises the cost of abuse; it does not tell people from machines. Keep rate
  limits and email verification in place.
- `off` is for local development and tests only.
