//! Where a handler writes: a buffer for MCP calls, stdout for the CLI itself.

use std::io::{self, Write};

use serde_json::Value;

/// A handler's output: text through [`io::Write`], plus an optional structured value.
///
/// [`Output::buffer`] keeps the text for the tool result; [`Output::stdout`] writes it
/// straight through, so the same handler serves the shell and MCP.
#[derive(Debug)]
pub struct Output {
    text: Vec<u8>,
    structured: Option<Value>,
    stdout: bool,
}

impl Output {
    /// Collects text in memory (what an MCP call uses).
    #[must_use]
    pub const fn buffer() -> Self {
        Self {
            text: Vec::new(),
            structured: None,
            stdout: false,
        }
    }

    /// Writes text to the process's stdout (what the CLI uses).
    #[must_use]
    pub const fn stdout() -> Self {
        Self {
            text: Vec::new(),
            structured: None,
            stdout: true,
        }
    }

    /// Sets the tool result's `structuredContent`. Ignored on stdout.
    pub fn set_structured(&mut self, value: Value) {
        self.structured = Some(value);
    }

    /// The structured value, if set.
    #[must_use]
    pub const fn structured(&self) -> Option<&Value> {
        self.structured.as_ref()
    }

    /// The buffered text (empty for [`Output::stdout`]) and the structured value.
    #[must_use]
    pub fn into_parts(self) -> (String, Option<Value>) {
        (
            String::from_utf8_lossy(&self.text).into_owned(),
            self.structured,
        )
    }
}

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.stdout {
            io::stdout().write(buf)
        } else {
            self.text.extend_from_slice(buf);
            Ok(buf.len())
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.stdout {
            io::stdout().flush()
        } else {
            Ok(())
        }
    }
}
