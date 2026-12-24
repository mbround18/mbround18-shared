//! The words over a clip, as a picture the size of the film that is clear everywhere else.

use std::collections::BTreeMap;
use std::time::Duration;

use mbr_ffmpeg::plan::Size;
use mbr_typst::{Brand, Options, PngOptions, RenderError, TemplateSet, render_pdf};

/// Draws the title. Blocking: run it off the async threads.
///
/// # Errors
/// Whatever `mbr-typst` refuses.
pub(crate) fn render(
    title: &str,
    size: Size,
    now: jiff::Timestamp,
) -> Result<Vec<u8>, RenderError> {
    let set = TemplateSet::new(
        BTreeMap::from([("/title.typ".into(), include_str!("title.typ").into())]),
        BTreeMap::from([("title".into(), "/title.typ".into())]),
        "1",
    )?;
    let brand = Brand {
        name: "playground".into(),
        palette: BTreeMap::new(),
        logo: None,
        fonts: Vec::new(),
    };
    let content = serde_json::json!({
        "title": title,
        "width": size.width,
        "height": size.height,
    });
    let mut options = Options::at(now);
    options.max_pages = Some(1);
    options.timeout = Some(Duration::from_secs(20));
    options.png = Some(PngOptions { pixel_per_pt: 1.0 });
    let made = render_pdf(&set, &brand, "title", &content, &options)?;
    made.images
        .into_iter()
        .next()
        .ok_or_else(|| RenderError::Input {
            message: "no picture was made".into(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_clear_around_its_words() {
        let now = jiff::Timestamp::UNIX_EPOCH;
        for title in [
            "EMBER",
            "The kobold who would not stay at home, whatever he was told",
        ] {
            let png = render(title, Size::new(768, 512), now).expect("title");
            if let Ok(dir) = std::env::var("TITLES") {
                std::fs::write(format!("{dir}/title{}.png", title.len()), &png).expect("write");
            }
            let picture = image::load_from_memory(&png).expect("png").to_rgba8();
            assert_eq!(picture.dimensions(), (768, 512));
            assert_eq!(picture[(5, 5)].0[3], 0, "the corner is clear");
            let solid = picture.pixels().filter(|p| p.0[3] == 255).count();
            assert!((2_000..150_000).contains(&solid), "{solid}");
        }
    }
}
