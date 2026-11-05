//! Parsing and validation of per-member `llms.md` fragments.
//!
//! Contract: `specs/001-workspace-foundation/contracts/llms-fragment.md`.

use std::fmt;

use pulldown_cmark::{Event, HeadingLevel, Parser, Tag, TagEnd};

/// The six H2 headings every fragment must carry, in this order.
pub(crate) const REQUIRED_SECTIONS: [&str; 6] = [
    "Purpose",
    "When not to use",
    "Features",
    "Environment",
    "Wiring example",
    "Test adapter",
];

/// A parsed fragment: one body per required section, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fragment {
    sections: Vec<(String, String)>,
}

/// Why a fragment was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FragmentError {
    /// A heading was missing, misspelt or out of order.
    Heading {
        /// Zero-based position of the offending heading.
        position: usize,
        /// Heading expected at that position.
        expected: &'static str,
        /// Heading actually found, if any.
        found: Option<String>,
    },
    /// A section had no content.
    EmptySection(&'static str),
    /// The wiring example carried no fenced code block.
    NoCodeFence,
}

impl fmt::Display for FragmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Heading {
                position,
                expected,
                found: Some(found),
            } => write!(
                f,
                "heading {} should be `## {expected}` but found `## {found}`",
                position + 1
            ),
            Self::Heading {
                position,
                expected,
                found: None,
            } => {
                write!(f, "missing heading {} `## {expected}`", position + 1)
            }
            Self::EmptySection(name) => write!(f, "section `## {name}` is empty"),
            Self::NoCodeFence => {
                write!(f, "section `## Wiring example` has no fenced code block")
            }
        }
    }
}

impl std::error::Error for FragmentError {}

impl Fragment {
    /// Parse and validate a fragment.
    ///
    /// # Errors
    /// Returns the first structural problem found.
    pub(crate) fn parse(text: &str) -> Result<Self, FragmentError> {
        let headings = h2_headings(text);
        for (position, expected) in REQUIRED_SECTIONS.iter().enumerate() {
            match headings.get(position) {
                Some((found, _)) if found == expected => {}
                found => {
                    return Err(FragmentError::Heading {
                        position,
                        expected,
                        found: found.map(|(name, _)| name.clone()),
                    });
                }
            }
        }

        let mut sections = Vec::with_capacity(REQUIRED_SECTIONS.len());
        for (i, (name, start)) in headings.iter().enumerate() {
            let end = headings.get(i + 1).map_or(text.len(), |(_, s)| *s);
            let body = text[*start..end].trim_matches('\n');
            // Strip the heading line itself.
            let body = body
                .split_once('\n')
                .map_or("", |(_, rest)| rest)
                .trim_matches('\n');
            if body.is_empty() {
                return Err(FragmentError::EmptySection(
                    REQUIRED_SECTIONS[i.min(REQUIRED_SECTIONS.len() - 1)],
                ));
            }
            sections.push((name.clone(), body.to_owned()));
        }

        if !sections[4].1.contains("```") {
            return Err(FragmentError::NoCodeFence);
        }
        Ok(Self { sections })
    }

    /// Body of a named section, if present.
    pub(crate) fn section(&self, name: &str) -> Option<&str> {
        self.sections
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, b)| b.as_str())
    }

    /// First sentence of the Purpose section: the index one-liner.
    pub(crate) fn one_liner(&self) -> String {
        let purpose = self.section("Purpose").unwrap_or_default();
        let first_paragraph = purpose.split("\n\n").next().unwrap_or_default();
        let flat = first_paragraph
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        flat.find(". ").map_or_else(
            || flat.trim_end_matches('.').to_owned() + ".",
            |idx| flat[..=idx].to_owned(),
        )
    }

    /// The fragment re-rendered with every H2 demoted to H3, for `llms-full.txt`.
    pub(crate) fn demoted(&self) -> String {
        let mut out = String::new();
        for (name, body) in &self.sections {
            out.push_str("### ");
            out.push_str(name);
            out.push('\n');
            out.push_str(body);
            out.push_str("\n\n");
        }
        out
    }
}

/// `(heading text, byte offset of the heading line)` for every H2.
fn h2_headings(text: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut current: Option<(String, usize)> = None;
    for (event, range) in Parser::new(text).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading {
                level: HeadingLevel::H2,
                ..
            }) => {
                current = Some((String::new(), range.start));
            }
            Event::Text(t) | Event::Code(t) => {
                if let Some((name, _)) = current.as_mut() {
                    name.push_str(&t);
                }
            }
            Event::End(TagEnd::Heading(HeadingLevel::H2)) => {
                if let Some(h) = current.take() {
                    out.push(h);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "## Purpose\nDoes a thing. More detail.\n\n## When not to use\n- x\n\n## Features\nNone.\n\n## Environment\nNone.\n\n## Wiring example\n```rust\nfoo();\n```\n\n## Test adapter\n`Fake`.\n";

    #[test]
    fn parses_and_extracts_one_liner() {
        let f = Fragment::parse(GOOD).unwrap();
        assert_eq!(f.one_liner(), "Does a thing.");
        assert_eq!(f.section("Test adapter"), Some("`Fake`."));
    }

    #[test]
    fn one_liner_without_trailing_period_gets_one() {
        let f =
            Fragment::parse(&GOOD.replace("Does a thing. More detail.", "Does a thing")).unwrap();
        assert_eq!(f.one_liner(), "Does a thing.");
    }

    #[test]
    fn rejects_misordered_heading() {
        let bad = GOOD.replace("## Features", "## Feats");
        assert_eq!(
            Fragment::parse(&bad),
            Err(FragmentError::Heading {
                position: 2,
                expected: "Features",
                found: Some("Feats".into())
            })
        );
    }

    #[test]
    fn rejects_missing_trailing_heading() {
        let bad = GOOD.split("## Test adapter").next().unwrap();
        assert!(matches!(
            Fragment::parse(bad),
            Err(FragmentError::Heading {
                position: 5,
                found: None,
                ..
            })
        ));
    }

    #[test]
    fn rejects_empty_section_and_missing_fence() {
        assert_eq!(
            Fragment::parse(&GOOD.replace("- x\n", "")),
            Err(FragmentError::EmptySection("When not to use"))
        );
        assert_eq!(
            Fragment::parse(&GOOD.replace("```rust\nfoo();\n```", "foo();")),
            Err(FragmentError::NoCodeFence)
        );
    }

    #[test]
    fn demoted_uses_h3() {
        let f = Fragment::parse(GOOD).unwrap();
        assert!(f.demoted().starts_with("### Purpose\nDoes a thing."));
    }
}
