//! schema.org `Event` markup (JSON-LD) in a web page, read into [`SchemaEvent`].
//!
//! Many venue sites say what is on in `<script type="application/ld+json">` blocks, because
//! search engines read them. The markup comes in several shapes, so the reading lives here and
//! callers get [`SchemaEvent`], never JSON:
//!
//! - one event object per block;
//! - a top-level array of them;
//! - an `@graph` holding events among other things (the site, the page);
//! - an `ItemList` whose `itemListElement`s are events, or `ListItem`s wrapping them in `item`.
//!
//! Any `@type` naming an event counts: `Event` and its subtypes (`MusicEvent`, `ComedyEvent`,
//! `TheaterEvent`, `Festival`, …), also when `@type` is a list or a full `https://schema.org/…`
//! URL.
//!
//! No networking: callers fetch the page and hand over its text. A block that is not valid JSON
//! is skipped, never fatal: one broken block must not lose the rest of the page. Nothing here
//! guesses a time zone: a start without an offset comes back as [`When::Local`] and the caller
//! decides, with the venue's zone.

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime};
use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::Value;

/// When something happens, as precisely as the page said it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum When {
    /// A date-time with an offset: an instant.
    Instant(DateTime<FixedOffset>),
    /// A date-time with no offset: wall-clock time wherever the event is.
    Local(NaiveDateTime),
    /// A date alone: no time was given.
    Date(NaiveDate),
}

impl When {
    /// Reads ISO 8601 as schema.org pages write it: `2026-10-20T20:00:00-07:00`,
    /// `2026-10-20T20:00Z`, `2026-10-20T20:00`, `2026-10-20 20:00`, `2026-10-20`.
    /// `None` when the text is none of these.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if let Ok(t) = DateTime::parse_from_rfc3339(s) {
            return Some(Self::Instant(t));
        }
        for f in [
            "%Y-%m-%dT%H:%M%:z",
            "%Y-%m-%dT%H:%M%z",
            "%Y-%m-%dT%H:%M:%S%z",
        ] {
            if let Ok(t) = DateTime::parse_from_str(s, f) {
                return Some(Self::Instant(t));
            }
        }
        if let Some(utc) = s.strip_suffix('Z').or_else(|| s.strip_suffix('z')) {
            for f in ["%Y-%m-%dT%H:%M", "%Y-%m-%dT%H:%M:%S"] {
                if let Ok(t) = NaiveDateTime::parse_from_str(utc, f) {
                    return Some(Self::Instant(t.and_utc().fixed_offset()));
                }
            }
        }
        for f in [
            "%Y-%m-%dT%H:%M:%S%.f",
            "%Y-%m-%dT%H:%M",
            "%Y-%m-%d %H:%M:%S",
            "%Y-%m-%d %H:%M",
        ] {
            if let Ok(t) = NaiveDateTime::parse_from_str(s, f) {
                return Some(Self::Local(t));
            }
        }
        NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .ok()
            .map(Self::Date)
    }
}

/// `eventStatus`, reduced to what a listing needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EventStatus {
    /// `EventScheduled`.
    Scheduled,
    /// `EventCancelled` (or `EventCanceled`).
    Cancelled,
    /// `EventPostponed`: no new date yet.
    Postponed,
    /// The date moved; the start already says the new one.
    Rescheduled,
    /// `EventMovedOnline`.
    MovedOnline,
    /// Absent, or a value this crate does not know.
    Unknown,
}

/// `offers.availability`, reduced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Availability {
    /// `InStock`, `LimitedAvailability`, `OnlineOnly` or `InStoreOnly` on any offer.
    InStock,
    /// `SoldOut`, and no offer in stock.
    SoldOut,
    /// Absent, or anything else (`PreOrder`, `LimitedAvailability`, …).
    #[default]
    Unknown,
}

/// The event's place, as much as the page gave.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    /// `@id`, when the page gives the place one.
    pub id: Option<String>,
    /// `name`.
    pub name: Option<String>,
    /// `url`, when http(s).
    pub url: Option<String>,
    /// `address.streetAddress`, or the whole address when it is a plain string.
    pub street_address: Option<String>,
    /// `address.addressLocality`.
    pub locality: Option<String>,
    /// `address.addressRegion`.
    pub region: Option<String>,
    /// `address.postalCode`.
    pub postal_code: Option<String>,
    /// `geo.latitude`.
    pub latitude: Option<f64>,
    /// `geo.longitude`.
    pub longitude: Option<f64>,
}

/// The cheapest and dearest tickets, and where to buy.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offers {
    /// The first http(s) ticket link.
    pub url: Option<String>,
    /// In the currency's main unit, as written (`25`, `25.50`).
    pub low_price: Option<f64>,
    /// The dearest price, when it differs from the cheapest.
    pub high_price: Option<f64>,
    /// The first `priceCurrency`.
    pub currency: Option<String>,
    /// Across all offers: in stock anywhere beats sold out somewhere.
    pub availability: Availability,
}

/// One event as the page described it, in neutral terms.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaEvent {
    /// The most specific type given (`MusicEvent` over `Event`).
    pub kind: String,
    /// `@id` or `identifier`: the page's own key for the event, if any.
    pub id: Option<String>,
    /// `name`, whitespace collapsed and common HTML entities decoded.
    pub name: String,
    /// `url`, when http(s).
    pub url: Option<String>,
    /// `startDate`.
    pub start: When,
    /// `endDate`, when readable.
    pub end: Option<When>,
    /// `doorTime`, when readable.
    pub door_time: Option<When>,
    /// `eventStatus`.
    pub status: EventStatus,
    /// The first physical `location`; virtual ones are ignored.
    pub location: Option<Place>,
    /// `offers`, merged.
    pub offers: Option<Offers>,
    /// Performer names in the order given; the headliner first, usually.
    pub performers: Vec<String>,
    /// The first http(s) `image`.
    pub image: Option<String>,
    /// `description`, whitespace collapsed.
    pub description: Option<String>,
}

/// Why an event-shaped object was left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Skip {
    /// No `name`.
    NoName,
    /// No `startDate`.
    NoStart,
    /// `startDate` there but not a date.
    UnreadableStart(String),
}

/// Everything read from one page.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Extracted {
    /// The events read, in page order.
    pub events: Vec<SchemaEvent>,
    /// Event-shaped objects left out, in page order.
    pub skipped: Vec<Skip>,
    /// `ld+json` blocks that were not valid JSON.
    pub broken_blocks: usize,
}

/// Why a JSON-LD document could not be read.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SchemaError {
    /// The text is not valid JSON.
    #[error("invalid JSON-LD: {0}")]
    Json(#[from] serde_json::Error),
}

/// Every schema.org event in the page, in page order.
#[must_use]
pub fn extract(html: &str) -> Extracted {
    let doc = Html::parse_document(html);
    let mut out = Extracted::default();
    let Ok(selector) = Selector::parse(r#"script[type="application/ld+json"]"#) else {
        return out;
    };
    for script in doc.select(&selector) {
        let text: String = script.text().collect();
        match serde_json::from_str::<Value>(text.trim()) {
            Ok(v) => walk(&v, &mut out, 0),
            Err(_) => out.broken_blocks += 1,
        }
    }
    out
}

/// Every schema.org event in one JSON-LD document (a block's text).
///
/// # Errors
/// [`SchemaError::Json`] when `json` is not valid JSON.
pub fn extract_json(json: &str) -> Result<Extracted, SchemaError> {
    let v: Value = serde_json::from_str(json)?;
    let mut out = Extracted::default();
    walk(&v, &mut out, 0);
    Ok(out)
}

/// Deep enough for any page seen; a deeper one is not worth reading.
const MAX_DEPTH: usize = 6;

fn walk(v: &Value, out: &mut Extracted, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    match v {
        Value::Array(items) => {
            for item in items {
                walk(item, out, depth + 1);
            }
        }
        Value::Object(o) => {
            if let Some(graph) = o.get("@graph") {
                walk(graph, out, depth + 1);
            }
            let types = types(v);
            if let Some(kind) = event_kind(&types) {
                match event(v, kind) {
                    Ok(e) => out.events.push(e),
                    Err(skip) => out.skipped.push(skip),
                }
            } else if types.iter().any(|t| t == "ItemList") {
                if let Some(items) = o.get("itemListElement") {
                    walk(items, out, depth + 1);
                }
            } else if types.iter().any(|t| t == "ListItem")
                && let Some(item) = o.get("item")
            {
                walk(item, out, depth + 1);
            }
        }
        _ => {}
    }
}

/// `@type`, as short names: `"https://schema.org/MusicEvent"` → `MusicEvent`.
fn types(v: &Value) -> Vec<String> {
    let short = |s: &str| s.rsplit(['/', ':']).next().unwrap_or(s).to_owned();
    match v.get("@type") {
        Some(Value::String(s)) => vec![short(s)],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(short).collect(),
        _ => Vec::new(),
    }
}

/// The most specific event type among `types`, if any is one.
fn event_kind(types: &[String]) -> Option<&str> {
    let is_event = |t: &&String| t.ends_with("Event") || t.as_str() == "Festival";
    types
        .iter()
        .filter(is_event)
        .max_by_key(|t| usize::from(t.as_str() != "Event"))
        .map(String::as_str)
}

/// A string, or the first string of a list, trimmed and non-empty.
fn text(v: Option<&Value>) -> Option<String> {
    let s = match v? {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => return text(a.first()),
        Value::Object(o) => return text(o.get("@value").or_else(|| o.get("name"))),
        _ => return None,
    };
    let s = decode_entities(s.split_whitespace().collect::<Vec<_>>().join(" ").as_str());
    (!s.is_empty()).then_some(s)
}

/// The handful of HTML entities CMSs leave inside JSON-LD strings.
fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    s.replace("&amp;", "&")
        .replace("&#038;", "&")
        .replace("&#38;", "&")
        .replace("&quot;", "\"")
        .replace("&#8217;", "\u{2019}")
        .replace("&#8211;", "\u{2013}")
        .replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace(',', "").parse().ok(),
        _ => None,
    }
    .filter(|n: &f64| n.is_finite())
}

/// A URL kept only when it is http(s): `javascript:` and the like are not links.
fn link(v: Option<&Value>) -> Option<String> {
    let url = match v? {
        Value::Object(o) => text(o.get("url").or_else(|| o.get("@id"))),
        other => text(Some(other)),
    }?;
    (url.starts_with("https://") || url.starts_with("http://")).then_some(url)
}

fn event(v: &Value, kind: &str) -> Result<SchemaEvent, Skip> {
    let name = text(v.get("name")).ok_or(Skip::NoName)?;
    let raw_start = text(v.get("startDate")).ok_or(Skip::NoStart)?;
    let start = When::parse(&raw_start).ok_or(Skip::UnreadableStart(raw_start))?;
    let when = |key: &str| text(v.get(key)).and_then(|s| When::parse(&s));
    let status = match text(v.get("eventStatus"))
        .as_deref()
        .map(|s| s.rsplit('/').next().unwrap_or(s))
    {
        Some("EventScheduled") => EventStatus::Scheduled,
        Some("EventCancelled" | "EventCanceled") => EventStatus::Cancelled,
        Some("EventPostponed") => EventStatus::Postponed,
        Some("EventRescheduled") => EventStatus::Rescheduled,
        Some("EventMovedOnline") => EventStatus::MovedOnline,
        _ => EventStatus::Unknown,
    };
    Ok(SchemaEvent {
        kind: kind.to_owned(),
        id: text(v.get("@id")).or_else(|| text(v.get("identifier"))),
        name,
        url: link(v.get("url")),
        start,
        end: when("endDate"),
        door_time: when("doorTime"),
        status,
        location: location(v.get("location")),
        offers: offers(v.get("offers")),
        performers: performers(v.get("performer").or_else(|| v.get("performers"))),
        image: link(v.get("image")),
        description: text(v.get("description")),
    })
}

fn location(v: Option<&Value>) -> Option<Place> {
    let v = match v? {
        Value::Array(a) => a
            .iter()
            .find(|p| types(p).iter().any(|t| t != "VirtualLocation"))?,
        other => other,
    };
    if let Value::String(name) = v {
        let name = text(Some(&Value::String(name.clone())))?;
        return Some(Place {
            name: Some(name),
            ..Place::default()
        });
    }
    if types(v).iter().any(|t| t == "VirtualLocation") {
        return None;
    }
    let address = v.get("address");
    let (street_address, locality, region, postal_code) = match address {
        Some(a @ Value::Object(_)) => (
            text(a.get("streetAddress")),
            text(a.get("addressLocality")),
            text(a.get("addressRegion")),
            text(a.get("postalCode")),
        ),
        Some(other) => (text(Some(other)), None, None, None),
        None => (None, None, None, None),
    };
    let geo = v.get("geo");
    let place = Place {
        id: text(v.get("@id")),
        name: text(v.get("name")),
        url: link(v.get("url")),
        street_address,
        locality,
        region,
        postal_code,
        latitude: number(geo.and_then(|g| g.get("latitude"))),
        longitude: number(geo.and_then(|g| g.get("longitude"))),
    };
    (place != Place::default()).then_some(place)
}

fn offers(v: Option<&Value>) -> Option<Offers> {
    let list: Vec<&Value> = match v? {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    };
    let mut out = Offers::default();
    let mut prices = Vec::new();
    for o in list {
        if !o.is_object() {
            continue;
        }
        out.url = out.url.or_else(|| link(o.get("url")));
        out.currency = out.currency.or_else(|| text(o.get("priceCurrency")));
        prices.extend(number(o.get("price")));
        prices.extend(number(o.get("lowPrice")));
        prices.extend(number(o.get("highPrice")));
        let availability = match text(o.get("availability"))
            .as_deref()
            .map(|s| s.rsplit('/').next().unwrap_or(s))
        {
            Some("InStock" | "LimitedAvailability" | "OnlineOnly" | "InStoreOnly") => {
                Availability::InStock
            }
            Some("SoldOut") => Availability::SoldOut,
            _ => Availability::Unknown,
        };
        // In stock anywhere beats sold out somewhere.
        out.availability = match (out.availability, availability) {
            (Availability::InStock, _) | (_, Availability::InStock) => Availability::InStock,
            (Availability::SoldOut, _) | (_, Availability::SoldOut) => Availability::SoldOut,
            _ => Availability::Unknown,
        };
    }
    prices.retain(|p| *p >= 0.0);
    out.low_price = prices.iter().copied().reduce(f64::min);
    out.high_price = prices
        .iter()
        .copied()
        .reduce(f64::max)
        .filter(|h| Some(*h) != out.low_price);
    (out != Offers::default()).then_some(out)
}

fn performers(v: Option<&Value>) -> Vec<String> {
    let list: Vec<&Value> = match v {
        None => return Vec::new(),
        Some(Value::Array(a)) => a.iter().collect(),
        Some(other) => vec![other],
    };
    let mut out: Vec<String> = Vec::new();
    for p in list {
        let name = match p {
            Value::Object(o) => text(o.get("name")),
            other => text(Some(other)),
        };
        if let Some(name) = name
            && !out.contains(&name)
        {
            out.push(name);
        }
    }
    out
}
