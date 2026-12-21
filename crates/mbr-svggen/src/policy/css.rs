//! CSS in `style` attributes and `<style>` elements, reduced to presentation properties.

use super::Removals;
use super::allow;
use crate::types::RemovedKind;

/// Keeps the declarations of `text` (`prop: value; …`) whose property is a presentation
/// property and whose value loads nothing; records the rest.
pub(super) fn declarations(text: &str, removed: &mut Removals) -> String {
    let mut kept = Vec::new();
    for decl in strip_comments(text).split(';') {
        let decl = decl.trim();
        if decl.is_empty() {
            continue;
        }
        let Some((prop, value)) = decl.split_once(':') else {
            removed.add(RemovedKind::Css, "malformed");
            continue;
        };
        let prop = prop.trim().to_ascii_lowercase();
        let value = value.trim();
        if !allow::is_css_property(&prop) {
            removed.add(RemovedKind::Css, prop);
            continue;
        }
        if value.contains('\\')
            || value.contains('@')
            || value.to_ascii_lowercase().contains("expression(")
        {
            removed.add(RemovedKind::Css, prop);
            continue;
        }
        if !allow::references_are_local(value) {
            removed.add(RemovedKind::Reference, "url()");
            continue;
        }
        kept.push(format!("{prop}:{value}"));
    }
    kept.join(";")
}

/// Keeps the rules of a stylesheet whose selectors are plain and whose declarations survive
/// [`declarations`]; removes every at-rule (`@import`, `@font-face`, `@media` …).
pub(super) fn stylesheet(text: &str, removed: &mut Removals) -> String {
    let text = strip_comments(text);
    let mut out = String::new();
    let mut rest = text.as_str();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if let Some(after) = rest.strip_prefix('@') {
            let name: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            removed.add(RemovedKind::Css, format!("@{}", name.to_ascii_lowercase()));
            rest = skip_at_rule(after);
            continue;
        }
        let Some(open) = rest.find('{') else {
            removed.add(RemovedKind::Css, "malformed");
            break;
        };
        let selector = rest[..open].trim();
        let Some(close) = rest[open..].find('}') else {
            removed.add(RemovedKind::Css, "malformed");
            break;
        };
        let body = &rest[open + 1..open + close];
        rest = &rest[open + close + 1..];
        if !selector_is_plain(selector) {
            removed.add(RemovedKind::Css, "selector");
            continue;
        }
        let decls = declarations(body, removed);
        if !decls.is_empty() {
            out.push_str(selector);
            out.push('{');
            out.push_str(&decls);
            out.push('}');
        }
    }
    out
}

/// Skips an at-rule's prelude and its block or terminating `;`.
fn skip_at_rule(after_at: &str) -> &str {
    let mut depth = 0usize;
    for (i, c) in after_at.char_indices() {
        match c {
            ';' if depth == 0 => return &after_at[i + 1..],
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return &after_at[i + 1..];
                }
            }
            _ => {}
        }
    }
    ""
}

fn selector_is_plain(selector: &str) -> bool {
    !selector.is_empty()
        && selector.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    ' ' | '#' | '.' | ',' | '>' | '+' | '~' | ':' | '_' | '-' | '*'
                )
        })
}

fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = rest[start + 2..]
            .find("*/")
            .map_or("", |end| &rest[start + 2 + end + 2..]);
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_keep_presentation_only() {
        let mut r = Removals::default();
        let out = declarations(
            "fill: url(#g); stroke:red; background:url(http://x); behavior: url(x.htc); fill-opacity:.5 /* c */",
            &mut r,
        );
        assert_eq!(out, "fill:url(#g);stroke:red;fill-opacity:.5");
        assert_eq!(r.total(), 2);
    }

    #[test]
    fn stylesheet_drops_at_rules_and_remote_urls() {
        let mut r = Removals::default();
        let out = stylesheet(
            "@import url(http://x/a.css); @font-face { font-family: x; src: url(f.woff) } .a { fill: red } .b{fill:url(http://x)} [x]{fill:red}",
            &mut r,
        );
        assert_eq!(out, ".a{fill:red}");
        let names: Vec<_> = r.clone().into_vec().into_iter().map(|x| x.name).collect();
        assert!(names.contains(&"@import".to_owned()));
        assert!(names.contains(&"@font-face".to_owned()));
        assert!(names.contains(&"selector".to_owned()));
    }
}
