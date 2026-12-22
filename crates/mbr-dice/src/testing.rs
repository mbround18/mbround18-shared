//! Scripted randomness for the unit tests.

use std::convert::Infallible;

/// Answers fixed draws over and over. A small draw `v` is the face `v + 1`.
pub(crate) struct Cycle {
    values: Vec<u32>,
    pos: usize,
}

impl Cycle {
    pub(crate) const fn new(values: Vec<u32>) -> Self {
        Self { values, pos: 0 }
    }

    pub(crate) const fn drawn(&self) -> usize {
        self.pos
    }
}

impl rand_core::TryRng for Cycle {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        let value = self.values[self.pos % self.values.len()];
        self.pos += 1;
        Ok(value)
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        self.try_next_u32().map(u64::from)
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), Infallible> {
        for byte in dest {
            *byte = self.try_next_u32()?.to_le_bytes()[0];
        }
        Ok(())
    }
}
