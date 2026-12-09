//! The brand a render is drawn with: name, palette, logo and fonts.
//!
//! A template reads the brand from `/brand.json`:
//!
//! ```json
//! { "name": "Example Co", "palette": { "accent": "#1d4e89" }, "logo": "/logo.png", "fonts": ["House Sans"] }
//! ```
//!
//! `logo` is the virtual path of the logo (or `null`) and `fonts` the family
//! names the brand carries, in order.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::RenderError;

/// An sRGB colour, written `#rrggbb`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red, green and blue.
    pub rgb: [u8; 3],
}

/// A colour string that is not `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a colour is written #rrggbb")]
pub struct ColorError;

impl Color {
    /// Parses `#rrggbb` (hex digits in either case).
    ///
    /// # Errors
    ///
    /// [`ColorError`] for anything else, including `#rgb` and alpha.
    pub fn parse(s: &str) -> Result<Self, ColorError> {
        let hex = s.strip_prefix('#').ok_or(ColorError)?;
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ColorError);
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| ColorError);
        Ok(Self {
            rgb: [byte(0)?, byte(2)?, byte(4)?],
        })
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.rgb;
        write!(f, "#{r:02x}{g:02x}{b:02x}")
    }
}

impl FromStr for Color {
    type Err = ColorError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::parse(&s).map_err(serde::de::Error::custom)
    }
}

/// The logo's file format, which picks its virtual path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LogoFormat {
    /// `/logo.png`
    Png,
    /// `/logo.jpg`
    Jpeg,
    /// `/logo.svg`
    Svg,
}

impl LogoFormat {
    /// The virtual path the logo is served at.
    #[must_use]
    pub const fn path(self) -> &'static str {
        match self {
            Self::Png => "/logo.png",
            Self::Jpeg => "/logo.jpg",
            Self::Svg => "/logo.svg",
        }
    }
}

/// A logo, served at [`LogoFormat::path`]. Undecodable bytes are
/// [`RenderError::Asset`], never silently dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo {
    /// The file's bytes.
    pub bytes: Vec<u8>,
    /// Its format.
    pub format: LogoFormat,
}

/// A font family the brand carries: one or more faces (`.ttf`, `.otf` or a
/// collection). A face typst cannot parse is [`RenderError::Font`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFamily {
    /// The name listed in `/brand.json`. Templates select fonts by the family
    /// name inside the font file; keep the two the same.
    pub name: String,
    /// The font files.
    pub faces: Vec<Vec<u8>>,
}

/// A brand: name, palette, optional logo and fonts. The bundled Inter faces
/// are always available too, so `fonts` may be empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brand {
    /// The brand's display name.
    pub name: String,
    /// Colours by key; a key is `[a-z0-9-]+`.
    pub palette: BTreeMap<String, Color>,
    /// The logo, if any.
    pub logo: Option<Logo>,
    /// Fonts served after the bundled ones.
    pub fonts: Vec<FontFamily>,
}

impl Brand {
    /// Checks the palette keys.
    ///
    /// # Errors
    ///
    /// [`RenderError::Input`] for a key that is not `[a-z0-9-]+`.
    pub fn validate(&self) -> Result<(), RenderError> {
        for key in self.palette.keys() {
            if key.is_empty()
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return Err(RenderError::Input {
                    message: "a palette key is [a-z0-9-]+".to_owned(),
                });
            }
        }
        Ok(())
    }
}

/// Serialises to the `/brand.json` shape (see the module docs).
impl Serialize for Brand {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut st = s.serialize_struct("Brand", 4)?;
        st.serialize_field("name", &self.name)?;
        st.serialize_field("palette", &self.palette)?;
        st.serialize_field("logo", &self.logo.as_ref().map(|l| l.format.path()))?;
        let fonts: Vec<&str> = self.fonts.iter().map(|f| f.name.as_str()).collect();
        st.serialize_field("fonts", &fonts)?;
        st.end()
    }
}
