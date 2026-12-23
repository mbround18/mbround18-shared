//! The card step: a title, some words and a picture as a one-page PDF.

use std::collections::BTreeMap;
use std::time::Duration;

use mbr_typst::{
    Brand, Color, Logo, LogoFormat, Options, PngOptions, RenderError, Rendered, TemplateSet,
    render_pdf,
};

/// Lays out the card. Blocking: run it off the async threads.
///
/// # Errors
/// Whatever `mbr-typst` refuses, such as a picture it can't read.
pub(crate) fn render(
    title: &str,
    body: &str,
    picture: Option<(Vec<u8>, LogoFormat)>,
    now: jiff::Timestamp,
) -> Result<Rendered, RenderError> {
    let set = TemplateSet::new(
        BTreeMap::from([("/card.typ".into(), include_str!("card.typ").into())]),
        BTreeMap::from([("card".into(), "/card.typ".into())]),
        "1",
    )?;
    let accent = Color::parse("#8c2f1b").map_err(|e| RenderError::Input {
        message: e.to_string(),
    })?;
    let brand = Brand {
        name: "playground".into(),
        palette: BTreeMap::from([("accent".into(), accent)]),
        logo: picture.map(|(bytes, format)| Logo { bytes, format }),
        fonts: Vec::new(),
    };
    let paragraphs: Vec<&str> = body
        .split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let content = serde_json::json!({ "title": title.trim(), "paragraphs": paragraphs });
    let mut options = Options::at(now);
    options.max_pages = Some(4);
    options.timeout = Some(Duration::from_secs(20));
    options.png = Some(PngOptions { pixel_per_pt: 3.0 });
    render_pdf(&set, &brand, "card", &content, &options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_one_page_with_its_words() {
        let card = render(
            "Pip",
            "A tiny dragon.\n\nLikes *tea* #1.",
            None,
            jiff::Timestamp::UNIX_EPOCH,
        )
        .unwrap();
        assert!(card.pdf.starts_with(b"%PDF"));
        assert_eq!((card.pages.len(), card.images.len()), (1, 1));
        // Content is data, never markup.
        assert!(card.pages[0].contains("*tea* #1"), "{}", card.pages[0]);
    }
}
