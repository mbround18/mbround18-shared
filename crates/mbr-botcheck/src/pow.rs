//! The proof-of-work and pass-through drivers.

use sha2::{Digest, Sha256};

use crate::{BotCheck, Challenge, Verdict};

/// Length of a challenge salt in bytes.
pub const SALT_BYTES: usize = 16;
/// The longest nonce accepted: a `u64` in decimal.
pub const MAX_NONCE_LEN: usize = 20;
/// The lowest difficulty [`Pow`] accepts. Below this the check is decoration.
pub const MIN_BITS: u8 = 8;
/// The highest difficulty [`Pow`] accepts. Above this a phone takes minutes.
pub const MAX_BITS: u8 = 26;

/// The proof-of-work driver.
#[derive(Debug, Clone, Copy)]
pub struct Pow {
    bits: u8,
}

impl Pow {
    /// A driver at `bits` difficulty, or `None` when `bits` is outside
    /// the range [`MIN_BITS`] to [`MAX_BITS`] inclusive.
    #[must_use]
    pub fn new(bits: u8) -> Option<Self> {
        (MIN_BITS..=MAX_BITS)
            .contains(&bits)
            .then_some(Self { bits })
    }

    /// The difficulty this driver issues.
    #[must_use]
    pub const fn bits(&self) -> u8 {
        self.bits
    }
}

impl BotCheck for Pow {
    /// # Panics
    ///
    /// When the OS random source is unavailable.
    fn challenge(&self) -> Option<Challenge> {
        Some(Challenge {
            salt: crate::ledger::random_bytes(),
            bits: self.bits,
        })
    }

    fn check(&self, challenge: Option<&Challenge>, answer: Option<&str>) -> Verdict {
        match (challenge, answer) {
            (_, None) => Verdict::Missing,
            (Some(c), Some(nonce)) if verify(&c.salt, c.bits, nonce) => Verdict::Passed,
            (_, Some(_)) => Verdict::Failed,
        }
    }

    fn name(&self) -> &'static str {
        "pow"
    }
}

/// The driver that lets everything through. Never use it in production.
#[derive(Debug, Clone, Copy, Default)]
pub struct Off;

impl BotCheck for Off {
    fn challenge(&self) -> Option<Challenge> {
        None
    }

    fn check(&self, _: Option<&Challenge>, _: Option<&str>) -> Verdict {
        Verdict::Passed
    }

    fn name(&self) -> &'static str {
        "off"
    }
}

/// Whether `SHA-256(salt ‖ nonce)` starts with at least `bits` zero bits.
/// `nonce` must be 1 to [`MAX_NONCE_LEN`] ASCII digits; anything else fails
/// without hashing.
#[must_use]
pub fn verify(salt: &[u8], bits: u8, nonce: &str) -> bool {
    if nonce.is_empty() || nonce.len() > MAX_NONCE_LEN || !nonce.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    let digest = Sha256::new()
        .chain_update(salt)
        .chain_update(nonce.as_bytes())
        .finalize();
    leading_zero_bits(&digest) >= u32::from(bits)
}

fn leading_zero_bits(bytes: &[u8]) -> u32 {
    let mut count = 0;
    for &b in bytes {
        if b != 0 {
            return count + b.leading_zeros();
        }
        count += 8;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::leading_zero_bits;

    #[test]
    fn counts_leading_zero_bits_across_byte_boundaries() {
        assert_eq!(leading_zero_bits(&[0x80]), 0);
        assert_eq!(leading_zero_bits(&[0x01]), 7);
        assert_eq!(leading_zero_bits(&[0x00, 0xff]), 8);
        assert_eq!(leading_zero_bits(&[0x00, 0x7f]), 9);
        assert_eq!(leading_zero_bits(&[0x00, 0x00, 0x10]), 19);
        assert_eq!(leading_zero_bits(&[0x00, 0x00]), 16);
    }
}
