//! What `analyse` says about generated sounds.
#![allow(
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

mod common;

use common::{RATE, noise, sound, tone, tune};
use mbr_audiotap::{Samples, analyse};

#[test]
fn silence_is_silent() {
    for quiet in [vec![0.0; 48_000], noise(1, 0.0002, 48_000), Vec::new()] {
        let a = analyse(&sound(quiet));
        assert!(a.silent, "{a:?}");
        assert!(a.pitches.is_empty() && a.rises.is_empty() && a.loudness_lufs.is_none());
        // Every number can be written as JSON.
        assert!(!serde_json::to_string(&a).unwrap().contains("null,\"rms"));
    }
}

#[test]
fn a_tone_has_its_pitch_and_level() {
    for hz in [60.0, 440.0, 1000.0, 5003.0] {
        let a = analyse(&sound(tone(hz, 0.5, 2.0)));
        assert!(!a.silent);
        assert!((a.peak_dbfs + 6.0).abs() < 0.2, "{a:?}");
        assert!((a.rms_dbfs + 9.0).abs() < 0.2, "{a:?}");
        assert_eq!(a.pitches.len(), 1, "{a:?}");
        let p = a.pitches[0];
        assert!((p.hz - hz).abs() < 2.0, "{hz}: {p:?}");
        assert!(p.share > 95.0 && p.from < 0.01 && p.to > 1.9, "{p:?}");
    }
}

#[test]
fn loudness_matches_the_standard() {
    // EBU Tech 3341: 1 kHz at -23 dBFS peak on both speakers is -23 LUFS.
    let a = analyse(&sound(tone(1000.0, 10f32.powf(-23.0 / 20.0), 5.0)));
    assert!((a.loudness_lufs.unwrap() + 23.0).abs() <= 0.2, "{a:?}");
}

#[test]
fn a_change_of_pitch_is_two_stretches() {
    let mut s = tone(300.0, 0.4, 2.0);
    s.extend(tone(900.0, 0.4, 2.0));
    let a = analyse(&sound(s));
    let (first, last) = (a.pitches[0], a.pitches[a.pitches.len() - 1]);
    assert!((first.hz - 300.0).abs() < 2.0 && (last.hz - 900.0).abs() < 2.0);
    assert!((first.to - 2.0).abs() < 0.6, "{a:?}");
}

#[test]
fn energy_lands_in_its_band() {
    let share = |hz| analyse(&sound(tone(hz, 0.3, 1.0))).bands;
    assert!(share(100.0).bass > 98.0);
    assert!(share(700.0).mid > 98.0);
    assert!(share(3000.0).treble > 98.0);
    assert!(share(9000.0).air > 98.0);
}

#[test]
fn hits_are_found_when_they_happen() {
    let mut s = vec![0.0; RATE as usize * 3];
    for at in [0.5, 1.25, 2.0] {
        let from = (at * RATE as f32) as usize;
        s[from..from + 4800].copy_from_slice(&noise(7, 0.5, 4800));
    }
    let a = analyse(&sound(s));
    assert_eq!(a.rises.len(), 3, "{a:?}");
    for (got, want) in a.rises.iter().zip([0.5, 1.25, 2.0]) {
        assert!((got - want).abs() <= 0.02, "{a:?}");
    }
    // A steady sound has none.
    assert_eq!(analyse(&sound(tone(440.0, 0.5, 2.0))).rises, [] as [f32; 0]);
}

#[test]
fn flat_tops_are_clipping_and_peaks_are_not() {
    let loud: Vec<f32> = tone(440.0, 2.0, 1.0)
        .iter()
        .map(|s| s.clamp(-1.0, 1.0))
        .collect();
    assert!(analyse(&sound(loud)).clipped_samples > 1000);
    assert_eq!(analyse(&sound(tone(440.0, 0.98, 1.0))).clipped_samples, 0);
}

#[test]
fn odd_input_does_no_harm() {
    for (rate, mono) in [
        (0, vec![1.0; 10]),
        (1, vec![1.0; 10]),
        (48_000, vec![f32::NAN, f32::INFINITY, 0.5]),
        (4_000_000_000, vec![0.5; 100]),
    ] {
        let a = analyse(&Samples::new(rate, mono));
        assert!(a.peak_dbfs.is_finite() && a.rms_dbfs.is_finite(), "{a:?}");
    }
    assert_eq!(Samples::from_f32le(48_000, &[0; 7]).mono().len(), 1);
}

#[test]
fn recordings_stay_out_of_logs() {
    let text = format!("{:?}", sound(tune(1, 1.0)));
    assert_eq!(text, "Samples { rate: 48000, length: 1s, .. }");
}

#[cfg(feature = "spectrogram")]
#[test]
fn a_picture_shows_the_pitch_as_a_line() {
    use image::GenericImageView;
    let png = mbr_audiotap::spectrogram_png(&sound(tone(1000.0, 0.5, 3.0))).unwrap();
    let picture = image::load_from_memory(&png).unwrap();
    assert_eq!(picture.height(), 256);
    let column = picture.width() / 2;
    let brightness = |y| {
        let p = picture.get_pixel(column, y).0;
        p[..3].iter().map(|c| u32::from(*c)).sum::<u32>()
    };
    let brightest = (0..256).max_by_key(|y| brightness(*y)).unwrap();
    // 1 kHz is 4.64 of the 9.23 octaves between 40 Hz and 24 kHz.
    let want = 255.0 - 256.0 * (25.0f32).log2() / (600.0f32).log2();
    assert!((brightest as f32 - want).abs() < 6.0, "{brightest} {want}");
    assert!(brightness(brightest) > 2 * brightness(10));
    assert!(mbr_audiotap::spectrogram_png(&Samples::default()).is_err());
}
