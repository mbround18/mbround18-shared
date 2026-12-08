# mbr-botcheck

Sign-up bot check: proof-of-work challenges kept server-side, single use, with expiry. No third party, no cookie, nothing to click.

```toml
[dependencies]
mbr-botcheck = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.2.0" }
```

Guide: [`docs/guides/botcheck.md`](../../docs/guides/botcheck.md).

## Server side

```rust
use mbr_botcheck::{ChallengeLedger, Verdict, botcheck_from_env};

fn main() -> Result<(), mbr_botcheck::BotCheckError> {
    // BOT_CHECK_PROVIDER=pow|off (default pow), BOT_CHECK_BITS=8..=26 (default 18).
    let ledger = ChallengeLedger::new(botcheck_from_env()?);

    // Render the sign-up form: hand the browser the id, salt and difficulty.
    let issued = ledger.issue().map(|(id, c)| (id.to_string(), c.salt_hex(), c.bits));

    // Handle the POST: parse the id the browser sent back and judge its nonce.
    let id = issued.as_ref().and_then(|(id, _, _)| id.parse().ok());
    let verdict = ledger.verify(id.as_ref(), Some("12345"));
    assert!(matches!(verdict, Verdict::Failed | Verdict::Passed));
    Ok(())
}
```

- `ChallengeLedger::verify` takes the entry out under a lock first, so a challenge is judged once however many requests race for it. A replay gets `Failed`.
- Entries older than the TTL (default 5 min, `with_ttl`) give `Expired`. The ledger holds at most 10,000 (`with_capacity`) and evicts the oldest.
- `Missing` (no answer) and `Failed` (wrong answer, unknown id) are separate so a broken browser shows up differently from a script.
- Every verify runs in a `botcheck.verify` span with `provider` and `verdict`. The nonce and the id are never recorded.
- With `BOT_CHECK_PROVIDER=off`, `issue` returns `None`, every verify passes, and startup logs a warning.

## Browser side

Find a decimal `nonce` (at most 20 digits) such that `SHA-256(salt ‖ nonce)` starts with `bits` zero bits, where `salt` is the 16 raw bytes and `nonce` its ASCII digits. A reference solver with WebCrypto:

```ts
export async function solve(saltHex: string, bits: number): Promise<string> {
  const salt = Uint8Array.from(saltHex.match(/../g) ?? [], (h) => parseInt(h, 16));
  const enc = new TextEncoder();
  for (let n = 0; ; n++) {
    const nonce = String(n);
    const msg = new Uint8Array([...salt, ...enc.encode(nonce)]);
    const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", msg));
    let zeros = 0;
    for (const b of digest) {
      zeros += b === 0 ? 8 : Math.clz32(b) - 24;
      if (b !== 0) break;
    }
    if (zeros >= bits) return nonce;
  }
}
```

At the default 18 bits that is about 260,000 hashes on average: a second or two on a laptop, a few on a phone. Run it in a Web Worker so the page stays responsive, and start it when the form opens rather than on submit.
