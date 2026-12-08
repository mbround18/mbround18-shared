//! ISO 6709 parsing and the recorded-point probe.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use mbr_ffmpeg::location::{Recorded, args, iso6709, parse};

#[test]
fn decimal_degrees_with_and_without_altitude_read() {
    assert_eq!(iso6709("+45.5152-122.6784/"), Some((45.5152, -122.6784)));
    assert_eq!(
        iso6709("+45.5152-122.6784+050.123/"),
        Some((45.5152, -122.6784))
    );
    assert_eq!(iso6709("-33.8688+151.2093"), Some((-33.8688, 151.2093)));
    assert_eq!(iso6709(" +00.0000+000.0000/ "), Some((0.0, 0.0)));
    assert_eq!(iso6709("+90.0000-180.0000/"), Some((90.0, -180.0)));
}

#[test]
fn anything_else_is_no_point() {
    for bad in [
        "",
        "/",
        "45.5152-122.6784/",    // no sign
        "+45.5152/",            // no longitude
        "+4530.912-12240.704/", // degrees and minutes
        "+5.5-122.6/",          // wrong width
        "+45.5-22.6/",          // wrong width
        "+91.0000-122.6784/",   // out of range
        "+45.0000-181.0000/",   // out of range
        "+45.5x52-122.6784/",
        "+45.5152-122.6784+1+2/", // too many parts
        "+45.5152-122.6784+/",
    ] {
        assert_eq!(iso6709(bad), None, "{bad:?}");
    }
}

#[test]
fn the_quicktime_key_wins_and_a_bad_tag_is_malformed() {
    let both = br#"{"format":{"tags":{"location":"+10.0000+010.0000/",
        "com.apple.quicktime.location.ISO6709":"+45.5152-122.6784+050.000/"}}}"#;
    assert_eq!(
        parse(both),
        Recorded::Point {
            lat: 45.5152,
            lng: -122.6784
        }
    );
    assert_eq!(
        parse(br#"{"format":{"tags":{"LOCATION":"+10.0000+010.0000/"}}}"#),
        Recorded::Point {
            lat: 10.0,
            lng: 10.0
        }
    );
    assert_eq!(
        parse(br#"{"format":{"tags":{"location":"nowhere"}}}"#),
        Recorded::Malformed
    );
    assert_eq!(parse(br#"{"format":{}}"#), Recorded::Nothing);
    assert_eq!(parse(br"{}"), Recorded::Nothing);
    assert_eq!(parse(b"not json"), Recorded::Malformed);
}

#[test]
fn the_probe_asks_for_the_two_tags_only() {
    let args = args(Path::new("/tmp/x"));
    let entries = args.iter().position(|a| a == "-show_entries").unwrap() + 1;
    assert_eq!(
        args[entries],
        "format_tags=location,com.apple.quicktime.location.ISO6709"
    );
}
