use serde::{Deserialize, Serialize};

/// Which recogniser produced a [`Reading`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    /// SEMA/AAPEX 2026 badges: `badge$code$first$last$company...`.
    Sema2026,
    /// vCard 2.1, 3.0 or 4.0.
    Vcard,
    /// Docomo MECARD.
    Mecard,
    /// An `http(s)` URL.
    Url,
    /// Nothing recognised (opaque, encrypted or empty).
    Unknown,
}

impl Format {
    /// Every format, in the default sniffing order, then `Unknown`.
    pub const ALL: [Self; 5] = [
        Self::Sema2026,
        Self::Vcard,
        Self::Mecard,
        Self::Url,
        Self::Unknown,
    ];

    /// The serde name, e.g. `sema2026`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sema2026 => "sema2026",
            Self::Vcard => "vcard",
            Self::Mecard => "mecard",
            Self::Url => "url",
            Self::Unknown => "unknown",
        }
    }
}

/// What a code says. Every field is whitespace-collapsed; empty means absent (FR-101).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Reading {
    /// The issuer's id for the holder (a badge number).
    pub id: Option<String>,
    /// Display name.
    pub name: Option<String>,
    /// Company or organisation.
    pub organization: Option<String>,
    /// First email.
    pub email: Option<String>,
    /// First phone.
    pub phone: Option<String>,
    /// A link.
    pub url: Option<String>,
    /// Which recogniser read it.
    pub format: Format,
}

impl Reading {
    /// Nothing read.
    #[must_use]
    pub const fn empty(format: Format) -> Self {
        Self {
            id: None,
            name: None,
            organization: None,
            email: None,
            phone: None,
            url: None,
            format,
        }
    }

    /// No field is set (the format may still be known).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.id.is_none()
            && self.name.is_none()
            && self.organization.is_none()
            && self.email.is_none()
            && self.phone.is_none()
            && self.url.is_none()
    }

    /// Collapse whitespace in every field and drop empty ones.
    #[must_use]
    pub fn normalised(self) -> Self {
        Self {
            id: self.id.as_deref().and_then(clean),
            name: self.name.as_deref().and_then(clean),
            organization: self.organization.as_deref().and_then(clean),
            email: self.email.as_deref().and_then(clean),
            phone: self.phone.as_deref().and_then(clean),
            url: self.url.as_deref().and_then(clean),
            format: self.format,
        }
    }
}

/// Collapse runs of whitespace to one space and trim; `None` when nothing is left.
#[must_use]
pub fn clean(s: &str) -> Option<String> {
    let out = s.split_whitespace().collect::<Vec<_>>().join(" ");
    (!out.is_empty()).then_some(out)
}
