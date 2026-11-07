/// Streaming CRC-32 (IEEE), as sent in `x-crc32`.
#[derive(Debug, Clone, Default)]
pub struct Crc32(crc32fast::Hasher);

impl Crc32 {
    /// A fresh checksum.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed bytes.
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// The checksum so far (the hasher can keep going).
    #[must_use]
    pub fn finish(&self) -> u32 {
        self.0.clone().finalize()
    }
}

/// One-shot CRC-32.
#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    crc32fast::hash(bytes)
}

/// Lowercase hex, zero-padded to 8 characters.
#[must_use]
pub fn crc32_hex(crc: u32) -> String {
    format!("{crc:08x}")
}
