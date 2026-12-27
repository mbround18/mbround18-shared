//! Whether `compare` knows a recording when it hears it.
#![allow(
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

mod common;

use common::{RATE, noise, sound, tone, tune};
use mbr_audiotap::{Error, Samples, Verdict, compare};

fn from(mono: &[f32], start: f32, seconds: f32) -> Vec<f32> {
    let at = |s: f32| (s * RATE as f32) as usize;
    mono.iter()
        .copied()
        .cycle()
        .skip(at(start))
        .take(at(seconds))
        .collect()
}

#[test]
fn a_stretch_from_the_middle_is_found_at_any_volume() {
    let song = tune(3, 40.0);
    // 17.30007 s: between two samples of the rate sounds are compared at.
    for (start, volume) in [(0.0, 1.0), (17.300_07, 0.05), (33.9, -0.5)] {
        let mut heard = vec![0.0; RATE as usize / 2];
        heard.extend(from(&song, start, 4.0).iter().map(|s| s * volume));
        let c = compare(&sound(heard), &sound(song.clone())).unwrap();
        assert_eq!(c.verdict, Verdict::Same, "{c:?}");
        assert!(c.score > 0.95, "{c:?}");
        assert!((c.reference_at.unwrap() - start).abs() < 0.05, "{c:?}");
        assert!((c.heard_at - 0.5).abs() < 0.02, "{c:?}");
    }
}

#[test]
fn other_recordings_are_different() {
    let song = sound(tune(3, 40.0));
    for other in [
        tune(4, 4.0),
        tune(5, 4.0),
        noise(9, 0.3, 4 * RATE as usize),
        tone(440.0, 0.3, 4.0),
    ] {
        let c = compare(&sound(other), &song).unwrap();
        assert_eq!(c.verdict, Verdict::Different, "{c:?}");
        assert_eq!(c.reference_at, None);
    }
}

#[test]
fn noise_is_told_from_noise() {
    let rain = noise(1, 0.3, 20 * RATE as usize);
    let c = compare(&sound(from(&rain, 7.123_46, 3.0)), &sound(rain.clone())).unwrap();
    assert_eq!(c.verdict, Verdict::Same, "{c:?}");
    assert!((c.reference_at.unwrap() - 7.12).abs() < 0.02, "{c:?}");
    let c = compare(&sound(noise(2, 0.3, 3 * RATE as usize)), &sound(rain)).unwrap();
    assert_eq!(c.verdict, Verdict::Different, "{c:?}");
}

#[test]
fn a_loop_is_followed_round() {
    let song = tune(6, 5.0);
    let c = compare(&sound(from(&song, 4.0, 3.0)), &sound(song.clone())).unwrap();
    assert_eq!(c.verdict, Verdict::Same, "{c:?}");
    assert!((c.reference_at.unwrap() - 4.0).abs() < 0.05, "{c:?}");
    // Longer than the whole file.
    let c = compare(&sound(from(&song, 1.0, 12.0)), &sound(song)).unwrap();
    assert_eq!(c.verdict, Verdict::Same, "{c:?}");
}

#[test]
fn the_song_is_heard_under_other_noise() {
    let song = tune(3, 20.0);
    let mixed: Vec<f32> = from(&song, 5.0, 4.0)
        .iter()
        .zip(noise(8, 0.05, 4 * RATE as usize))
        .map(|(a, b)| a + b)
        .collect();
    let c = compare(&sound(mixed), &sound(song)).unwrap();
    assert_ne!(c.verdict, Verdict::Different, "{c:?}");
}

#[test]
fn nothing_to_compare_is_said_so() {
    let song = sound(tune(3, 5.0));
    let silence = sound(vec![0.0; 48_000]);
    for (a, b) in [
        (&silence, &song),
        (&song, &silence),
        (&Samples::new(48_000, vec![]), &song),
    ] {
        assert!(matches!(compare(a, b), Err(Error::TooShort(_))));
    }
    let odd = Samples::new(44_100, tune(3, 5.0));
    assert!(matches!(compare(&odd, &song), Err(Error::Backend(_))));
}
