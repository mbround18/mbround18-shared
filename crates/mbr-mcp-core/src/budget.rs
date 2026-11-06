//! A byte budget for one response, and the footer that says what it left out.

/// The ceiling no request or flag may exceed.
pub const MAX_MAX_BYTES: usize = 400_000;

/// Bytes allowed, spent and refused for one response.
///
/// Deliberately not `Clone`: two copies would be two budgets.
#[derive(Debug)]
pub struct Budget {
    limit: usize,
    spent: usize,
    skipped: usize,
}

impl Budget {
    /// A fresh budget of `limit` bytes, clamped to [`MAX_MAX_BYTES`].
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.min(MAX_MAX_BYTES),
            spent: 0,
            skipped: 0,
        }
    }

    /// The limit after clamping.
    #[must_use]
    pub const fn limit(&self) -> usize {
        self.limit
    }

    /// Bytes counted so far.
    #[must_use]
    pub const fn spent(&self) -> usize {
        self.spent
    }

    /// `limit - spent`, never below zero.
    #[must_use]
    pub const fn remaining(&self) -> usize {
        self.limit.saturating_sub(self.spent)
    }

    /// Items refused or omitted.
    #[must_use]
    pub const fn skipped(&self) -> usize {
        self.skipped
    }

    /// Nothing more fits.
    #[must_use]
    pub const fn is_exhausted(&self) -> bool {
        self.remaining() == 0
    }

    /// Counts `n` bytes unconditionally: frames, headers and footers that are written anyway.
    pub const fn spend(&mut self, n: usize) {
        self.spent = self.spent.saturating_add(n);
    }

    /// Spends `n` if it fits in full; otherwise spends nothing, counts one skipped item and
    /// returns `false`.
    pub const fn try_spend(&mut self, n: usize) -> bool {
        if n > self.remaining() {
            self.skipped += 1;
            false
        } else {
            self.spent += n;
            true
        }
    }

    /// [`try_spend`](Self::try_spend) of `s.len()`.
    pub const fn try_spend_str(&mut self, s: &str) -> bool {
        self.try_spend(s.len())
    }

    /// Counts one omission unrelated to bytes, such as an unreadable target.
    pub const fn note_skipped(&mut self) {
        self.skipped += 1;
    }

    /// `[N skipped: raise max_bytes or narrow the request]`, or `None` when nothing was left out.
    #[must_use]
    pub fn footer(&self) -> Option<String> {
        (self.skipped > 0).then(|| {
            format!(
                "[{} skipped: raise max_bytes or narrow the request]",
                self.skipped
            )
        })
    }

    /// The effective limit for a request: `None` or `Some(0)` means `default`; anything else is
    /// capped at [`MAX_MAX_BYTES`], with a `warn!` when the cap applies.
    #[must_use]
    pub fn resolve(requested: Option<usize>, default: usize) -> usize {
        match requested {
            None | Some(0) => default,
            Some(n) if n > MAX_MAX_BYTES => {
                tracing::warn!(
                    target: "mbr_mcp_core::budget",
                    requested = n,
                    max = MAX_MAX_BYTES,
                    "max_bytes clamped"
                );
                MAX_MAX_BYTES
            }
            Some(n) => n,
        }
    }
}
