# Contract: mbr-textcheck

```rust
pub const MAX_INPUT_BYTES: usize = 4096;
pub enum Finding { Email, Phone, Link, Word { category: String }, TooLong }
impl Finding { pub fn kind(&self) -> &'static str; pub fn detail(&self) -> Option<&str>; }
pub struct WordList; // parse(src) -> Result<Self, WordListError>, len(), is_empty(), categories()
pub fn check(text: &str) -> Vec<Finding>;
pub fn check_with(text: &str, words: &WordList) -> Vec<Finding>;
```

- The crate ships no term list, and `check` never reports `Word`.
- Results are deduplicated, sorted by kind, and never carry the matched text.
- The crate compiles for `wasm32-unknown-unknown`.
