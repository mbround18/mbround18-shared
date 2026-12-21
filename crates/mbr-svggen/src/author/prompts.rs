//! The prompts of the authoring loop (research R5).

use std::fmt::Write as _;

use crate::types::SvgRequest;

/// The size the author is asked to stay under, in bytes.
pub const SIZE_BUDGET: usize = 200_000;

/// The author's instructions.
pub(crate) fn author_system(width: u32, height: u32, palette: u16) -> String {
    format!(
        "You are an illustrator who draws in SVG. You write one complete, standalone SVG \
document for each request.\n\
\n\
Rules:\n\
- The root is <svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\">.\n\
- Group the picture into named layers with ids that say what they are, back to front: \
<g id=\"sky\">, <g id=\"sun\">, <g id=\"bird-1\">, and so on.\n\
- Use at most {palette} colours, chosen to suit the style. Gradients, clip paths, masks and \
filters are fine.\n\
- Vector shapes only: no <image>, no <foreignObject>, no scripts, no event handlers, no \
animation, no external links or fonts, no data: URLs. References are local (#id) only.\n\
- Stay under {SIZE_BUDGET} bytes.\n\
- Answer with the document in one fenced ```svg block and nothing after it."
    )
}

/// The first request: the description and its styles.
pub(crate) fn author_request(req: &SvgRequest) -> String {
    let mut text = format!("Draw: {}", req.prompt.trim());
    if !req.style.is_empty() {
        let _ = write!(text, "\nStyle: {}", req.style.join(", "));
    }
    text
}

/// A later round: the last document, its render (attached) and the critique.
pub(crate) fn improve(request: &str, svg: &str, issues: &[String]) -> String {
    let mut text = format!(
        "{request}\n\nYour last document is below, and its render is attached. A reviewer \
found these issues:\n"
    );
    if issues.is_empty() {
        text.push_str("- none named; make it more finished and polished.\n");
    }
    for issue in issues {
        let _ = writeln!(text, "- {issue}");
    }
    let _ = write!(
        text,
        "\nFix them and write the whole document again, keeping the layer ids.\n\n```svg\n{svg}\n```"
    );
    text
}

/// A change to an existing document.
pub(crate) fn revise(instruction: &str, svg: &str) -> String {
    format!(
        "Change this document: {instruction}\n\nChange only what that asks for. Keep every \
other layer (<g id>) exactly as it is, and keep the layer ids. Write the whole document \
again.\n\n```svg\n{svg}\n```"
    )
}

/// The retry after an answer whose document couldn't be used.
pub(crate) fn retry(error: &str) -> String {
    format!(
        "That answer could not be used: {error}. Write the whole document again, in one \
fenced ```svg block."
    )
}

/// The critic's instructions.
pub(crate) const CRITIC_SYSTEM: &str = "You review illustrations. You get a request and a render of \
the picture made for it. Judge how well it matches the request and how finished and \
attractive it looks. Answer with JSON only, in this form: {\"score\": <1 to 10>, \
\"issues\": [\"<one concrete, fixable problem>\", ...]}. List at most five issues, most \
important first.";

/// The critic's request; the render is attached.
pub(crate) fn critic_request(request: &str) -> String {
    format!("{request}\n\nThe render is attached.")
}
