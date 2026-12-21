//! The vector-only check: parse the raw document, keep only allow-listed content, rebuild it.
//!
//! Checking the raw text matters: a renderer normalises the document (resolving references,
//! dropping what it can't draw), which would hide what the input held. Document type
//! declarations are refused outright, which closes entity expansion.

mod allow;
mod css;

use std::collections::BTreeMap;

use quick_xml::Writer;
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};

use crate::error::{Result, SvgError};
use crate::types::{PolicyMode, Removed, RemovedKind, SvgDocument};

/// What a document may contain, and how large it may be. The allow-lists are fixed, so
/// "vector only" holds whatever the limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VectorPolicy {
    mode: PolicyMode,
    max_bytes: usize,
    max_elements: usize,
    max_depth: usize,
    max_paths: Option<usize>,
}

impl Default for VectorPolicy {
    /// Repair mode, 1 MB, 20,000 elements, depth 32, any number of paths.
    fn default() -> Self {
        Self {
            mode: PolicyMode::Repair,
            max_bytes: 1_000_000,
            max_elements: 20_000,
            max_depth: 32,
            max_paths: None,
        }
    }
}

impl VectorPolicy {
    /// The default policy, to adjust.
    #[must_use]
    pub fn builder() -> Self {
        Self::default()
    }

    /// Repair (remove and record) or strict (refuse).
    #[must_use]
    pub const fn mode(mut self, mode: PolicyMode) -> Self {
        self.mode = mode;
        self
    }

    /// The largest checked document, in bytes.
    #[must_use]
    pub const fn max_bytes(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes;
        self
    }

    /// The most elements.
    #[must_use]
    pub const fn max_elements(mut self, elements: usize) -> Self {
        self.max_elements = elements;
        self
    }

    /// The deepest nesting.
    #[must_use]
    pub const fn max_depth(mut self, depth: usize) -> Self {
        self.max_depth = depth;
        self
    }

    /// The most `<path>` elements.
    #[must_use]
    pub const fn max_paths(mut self, paths: usize) -> Self {
        self.max_paths = Some(paths);
        self
    }

    /// The policy itself; builders end here for symmetry with the crate's other builders.
    #[must_use]
    pub const fn finish(self) -> Self {
        self
    }

    /// The mode.
    #[must_use]
    pub const fn policy_mode(&self) -> PolicyMode {
        self.mode
    }

    /// Checks `svg` and rebuilds it from what the policy allows.
    ///
    /// # Errors
    /// - [`SvgError::BadOutput`] when it isn't well-formed XML or its root isn't `<svg>`;
    /// - [`SvgError::PolicyViolation`] for a document type declaration, or in strict mode for
    ///   anything removed;
    /// - [`SvgError::TooComplex`] over a limit.
    pub fn check(&self, svg: &str) -> Result<Checked> {
        if svg.len() > self.max_bytes.saturating_mul(4) {
            return Err(too_complex("bytes", svg.len()));
        }
        let options = roxmltree::ParsingOptions {
            allow_dtd: false,
            ..roxmltree::ParsingOptions::default()
        };
        let doc = match roxmltree::Document::parse_with_options(svg, options) {
            Ok(doc) => doc,
            Err(roxmltree::Error::DtdDetected) => {
                return Err(SvgError::PolicyViolation(vec![Removed::new(
                    RemovedKind::Doctype,
                    "DOCTYPE",
                    1,
                )]));
            }
            Err(e) => return Err(SvgError::BadOutput(format!("not well-formed XML: {e}"))),
        };
        let root = doc.root_element();
        if root.tag_name().name() != "svg" || root.tag_name().namespace() != Some(allow::SVG_NS) {
            return Err(SvgError::BadOutput("the root element is not <svg>".into()));
        }

        let mut rebuild = Rebuild {
            writer: Writer::new(Vec::with_capacity(svg.len())),
            removed: Removals::default(),
            elements: 0,
            paths: 0,
            policy: self,
        };
        rebuild.element(root, 1)?;
        let Rebuild {
            writer,
            removed,
            elements,
            paths,
            ..
        } = rebuild;

        if self.mode == PolicyMode::Strict && removed.total() > 0 {
            return Err(SvgError::PolicyViolation(removed.into_vec()));
        }
        let out = String::from_utf8(writer.into_inner())
            .map_err(|_| SvgError::BadOutput("rebuilt document is not UTF-8".into()))?;
        if out.len() > self.max_bytes {
            return Err(too_complex("bytes", out.len()));
        }
        if let Some(max) = self.max_paths
            && paths > max
        {
            return Err(too_complex("paths", paths));
        }
        Ok(Checked {
            svg: SvgDocument::new(out),
            removed: removed.into_vec(),
            elements,
            paths,
        })
    }
}

/// A checked document and what the check did.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Checked {
    /// The rebuilt document.
    pub svg: SvgDocument,
    /// What was removed (empty when nothing was).
    pub removed: Vec<Removed>,
    /// Elements kept.
    pub elements: usize,
    /// `<path>` elements kept.
    pub paths: usize,
}

fn too_complex(limit: &'static str, value: usize) -> SvgError {
    SvgError::TooComplex {
        limit,
        value: u64::try_from(value).unwrap_or(u64::MAX),
    }
}

/// Counts of what was removed, by kind and name.
#[derive(Debug, Clone, Default)]
pub(crate) struct Removals(BTreeMap<(RemovedKind, String), u32>);

impl Removals {
    pub(crate) fn add(&mut self, kind: RemovedKind, name: impl Into<String>) {
        *self.0.entry((kind, name.into())).or_default() += 1;
    }

    pub(crate) fn total(&self) -> u32 {
        self.0.values().sum()
    }

    pub(crate) fn into_vec(self) -> Vec<Removed> {
        self.0
            .into_iter()
            .map(|((kind, name), count)| Removed::new(kind, name, count))
            .collect()
    }
}

struct Rebuild<'p> {
    writer: Writer<Vec<u8>>,
    removed: Removals,
    elements: usize,
    paths: usize,
    policy: &'p VectorPolicy,
}

impl Rebuild<'_> {
    fn element(&mut self, node: roxmltree::Node<'_, '_>, depth: usize) -> Result<()> {
        if depth > self.policy.max_depth {
            return Err(too_complex("depth", depth));
        }
        let tag = node.tag_name();
        let name = tag.name();
        if tag.namespace() != Some(allow::SVG_NS) {
            self.removed.add(RemovedKind::Element, name);
            return Ok(());
        }
        if allow::is_unwrapped(name) {
            self.removed.add(RemovedKind::Element, name);
            return self.children(node, depth);
        }
        if !allow::is_element(name) {
            self.removed.add(RemovedKind::Element, name);
            return Ok(());
        }
        self.elements += 1;
        if self.elements > self.policy.max_elements {
            return Err(too_complex("elements", self.elements));
        }
        if name == "path" {
            self.paths += 1;
        }

        let mut start = BytesStart::new(name);
        if depth == 1 {
            start.push_attribute(("xmlns", allow::SVG_NS));
        }
        let mut has_view_box = false;
        for attr in node.attributes() {
            let local = attr.name();
            let value = attr.value();
            let out_name = match attr.namespace() {
                None if allow::is_attribute(local) => local.to_owned(),
                Some(allow::XLINK_NS) if local == "href" => "href".to_owned(),
                Some(allow::XML_NS) if local == "space" => "xml:space".to_owned(),
                _ => {
                    self.removed.add(RemovedKind::Attribute, local);
                    continue;
                }
            };
            let value = if out_name == "href" {
                if !allow::is_local_href(value) {
                    self.removed.add(RemovedKind::Reference, "href");
                    continue;
                }
                value.trim().to_owned()
            } else if out_name == "style" {
                let kept = css::declarations(value, &mut self.removed);
                if kept.is_empty() {
                    continue;
                }
                kept
            } else {
                if !allow::references_are_local(value) {
                    self.removed.add(RemovedKind::Reference, out_name);
                    continue;
                }
                value.to_owned()
            };
            has_view_box |= out_name == "viewBox";
            start.push_attribute((out_name.as_str(), value.as_str()));
        }
        if depth == 1 && !has_view_box {
            let w = node.attribute("width").and_then(parse_px);
            let h = node.attribute("height").and_then(parse_px);
            if let (Some(w), Some(h)) = (w, h) {
                start.push_attribute(("viewBox", format!("0 0 {w} {h}").as_str()));
            }
        }

        let text = if name == "style" {
            let raw: String = node.children().filter_map(|c| c.text()).collect();
            Some(css::stylesheet(&raw, &mut self.removed))
        } else {
            None
        };
        if text.as_deref() == Some("") {
            return self.write(Event::Empty(start));
        }
        // Children may all be removed: write the start tag, and fall back to an empty element
        // if nothing followed it.
        let before = self.writer.get_ref().len();
        self.write(Event::Start(start.borrow()))?;
        let after_start = self.writer.get_ref().len();
        if let Some(text) = text {
            self.write(Event::Text(BytesText::new(&text)))?;
        } else {
            self.children(node, depth)?;
        }
        if self.writer.get_ref().len() == after_start {
            self.writer.get_mut().truncate(before);
            return self.write(Event::Empty(start));
        }
        self.write(Event::End(BytesEnd::new(name)))
    }

    fn children(&mut self, node: roxmltree::Node<'_, '_>, depth: usize) -> Result<()> {
        let keep_text = allow::keeps_text(node.tag_name().name());
        for child in node.children() {
            if child.is_element() {
                self.element(child, depth + 1)?;
            } else if keep_text
                && child.is_text()
                && let Some(text) = child.text()
            {
                self.write(Event::Text(BytesText::new(text)))?;
            }
        }
        Ok(())
    }

    fn write(&mut self, event: Event<'_>) -> Result<()> {
        self.writer
            .write_event(event)
            .map_err(|e| SvgError::BadOutput(format!("rebuild failed: {e}")))
    }
}

/// A plain or `px` length as a number.
fn parse_px(value: &str) -> Option<f64> {
    let v = value.trim().trim_end_matches("px").trim();
    v.parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0)
}
