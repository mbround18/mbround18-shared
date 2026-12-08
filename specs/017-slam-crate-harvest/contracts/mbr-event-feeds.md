# Contract: mbr-event-feeds

```rust
pub mod ical {
    pub fn parse(feed: &str, default_tz: &str) -> Result<Vec<IcalEvent>, IcalError>;
    pub fn read(feed: &str, default_tz: &str) -> Result<Feed, IcalError>; // events + skipped
}
pub mod schemaorg {
    pub fn extract(html: &str) -> Extracted;
    pub fn extract_json(json: &str) -> Result<Extracted, SchemaError>;
}
```

## Time zones

- Zone names are resolved against jiff's bundled tzdb. Matching is exact-case, and aliases are accepted.
- `IcalError::Zone` is returned when `default_tz` is unknown.
- A `TZID` that is unknown causes that one event to be skipped with `SkipReason::UnknownZone`.
- Local times that fall in a DST gap move forward to the transition. Times in a fold take the earlier instant for a start and the later instant for an end.

## Recurrence

Events with `RRULE`, `RDATE` or `RECURRENCE-ID` are returned once, with `recurring = true`. They are not expanded.
