//! RFC 4180 CSV with OWASP formula defusing (FR-601, contracts/csv.md).
//!
//! A cell whose first character is `=`, `+`, `-`, `@`, tab or carriage return gets a leading
//! `'`, so a spreadsheet shows it as text instead of evaluating it. Defusing runs first; the
//! result is quoted when it contains `,`, `"`, CR or LF, with quotes doubled. Every record,
//! the last included, ends with CRLF. UTF-8, no BOM.

use std::borrow::Cow;
use std::fmt;

/// First characters a spreadsheet may treat as a formula (OWASP CSV injection).
pub const FORMULA_LEADS: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

/// One output column: a header and how to render a record's cell.
pub struct Column<R> {
    /// The header text (also defused and quoted).
    pub header: &'static str,
    /// The record's raw cell text; [`write()`] defuses and quotes it.
    pub cell: fn(&R) -> String,
}

impl<R> Column<R> {
    /// A column.
    #[must_use]
    pub const fn new(header: &'static str, cell: fn(&R) -> String) -> Self {
        Self { header, cell }
    }
}

impl<R> Clone for Column<R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R> Copy for Column<R> {}

impl<R> fmt::Debug for Column<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Column")
            .field("header", &self.header)
            .finish_non_exhaustive()
    }
}

/// A product's column spec.
pub type ColumnSpec<R> = Vec<Column<R>>;

/// Prefix `'` when `value` starts with a [`FORMULA_LEADS`] character; borrowed otherwise.
#[must_use]
pub fn defuse(value: &str) -> Cow<'_, str> {
    if value.starts_with(FORMULA_LEADS) {
        Cow::Owned(format!("'{value}"))
    } else {
        Cow::Borrowed(value)
    }
}

/// [`defuse`], then quote when the value contains `,`, `"`, CR or LF (quotes doubled).
#[must_use]
pub fn cell(value: &str) -> Cow<'_, str> {
    let defused = defuse(value);
    if defused.contains([',', '"', '\r', '\n']) {
        Cow::Owned(format!("\"{}\"", defused.replace('"', "\"\"")))
    } else {
        defused
    }
}

fn line<S: AsRef<str>>(out: &mut String, cells: impl Iterator<Item = S>) {
    for (i, c) in cells.enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(c.as_ref());
    }
    out.push_str("\r\n");
}

/// The header line, then one line per row; every line ends with CRLF.
#[must_use]
pub fn write<R>(columns: &[Column<R>], rows: &[R]) -> String {
    let mut out = String::new();
    line(&mut out, columns.iter().map(|c| cell(c.header)));
    for row in rows {
        line(
            &mut out,
            columns.iter().map(|c| cell(&(c.cell)(row)).into_owned()),
        );
    }
    out
}
