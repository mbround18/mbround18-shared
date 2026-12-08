# Contract: mbr-botcheck

```rust
pub trait BotCheck: Send + Sync {
    fn challenge(&self) -> Option<Challenge>;
    fn check(&self, challenge: Option<&Challenge>, answer: Option<&str>) -> Verdict;
    fn name(&self) -> &'static str;
}
pub struct Pow;  // Pow::new(bits) -> Option<Self>
pub struct Off;
pub fn verify(salt: &[u8], bits: u8, nonce: &str) -> bool;   // SHA-256(salt ‖ nonce) has >= bits leading zero bits

pub struct ChallengeLedger<C: Clock = SystemClock>;
impl ChallengeLedger { pub fn new(check: Arc<dyn BotCheck>) -> Self; pub fn with_ttl(..); pub fn with_capacity(..); }
pub fn issue(&self) -> Option<(ChallengeId, Challenge)>;
pub fn verify(&self, id: Option<&ChallengeId>, answer: Option<&str>) -> Verdict;

pub fn botcheck_from_env() -> Result<Arc<dyn BotCheck>, BotCheckError>;
```

## Environment

| Variable | Default | Meaning |
|---|---|---|
| `BOT_CHECK_PROVIDER` | `pow` | `pow` or `off`. Any other value is an error. `off` logs a startup warning. |
| `BOT_CHECK_BITS` | `18` | Difficulty, from 8 to 26 |

## Browser side

The browser must find a `nonce` (decimal digits, at most 20 characters) such that `SHA-256(salt ‖ nonce)` starts with `bits` zero bits. The README includes a 15-line reference solver in TypeScript.
