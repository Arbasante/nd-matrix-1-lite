//! The stored pan of a synth layer and the place in the stereo picture (D318).
//!
//! `SynthLayerDecoded::pan` keeps the 7 bits of the file as `raw / 127`. The firmware reads them
//! as a signed number with the centre at 0.
//!
//! VERIFIED: the range of the pan parameter = firmware message table `Fnc_Pan` min/max/default
//! `-64 / 63 / 0`, [arm-organ-messages](../../../../docs/research/arm-organ-messages.md); and 514
//! of 581 factory layers store 0 ([synth-fast-engine-audit](../../../../docs/research/synth-fast-engine-audit.md)),
//! so 0 is the centre, not the far left. Checked by `factory_sounds_are_in_the_middle`.
//! ASSUMED: negative is left, as on the piano channels of the rack.

/// Place `-1..=1` (left to right) of a stored pan.
pub fn place(stored: f32) -> f32 {
    // `SynthLayerDecoded::default` holds 0.5, which no file holds (files hold `k / 127`): a new
    // layer, in the middle.
    if stored == 0.5 || !stored.is_finite() {
        return 0.0;
    }
    let raw = (stored.clamp(0.0, 1.0) * 127.0).round() as i32;
    let signed = if raw >= 64 { raw - 128 } else { raw };
    (signed as f32 / 64.0).clamp(-1.0, 1.0)
}

/// Stored pan of a place `-1..=1`.
pub fn stored(place: f32) -> f32 {
    let place = if place.is_finite() { place } else { 0.0 };
    let signed = (place * 64.0).round().clamp(-64.0, 63.0) as i32;
    signed.rem_euclid(128) as f32 / 127.0
}

/// Fader position `0..=1` (bottom = left) of a stored pan, and back.
pub fn fader(stored_pan: f32) -> f32 {
    (place(stored_pan) + 1.0) / 2.0
}

pub fn from_fader(at: f32) -> f32 {
    stored(at * 2.0 - 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_sounds_are_in_the_middle() {
        assert_eq!(place(0.0), 0.0, "raw 0 is the centre");
        assert_eq!(place(0.5), 0.0, "a new layer");
        assert_eq!(place(64.0 / 127.0), -1.0, "raw 64 is -64: far left");
        assert!((place(96.0 / 127.0) + 0.5).abs() < 1e-6, "raw 96 is -32");
        assert!((place(32.0 / 127.0) - 0.5).abs() < 1e-6, "raw 32 is +32");
        assert!((place(63.0 / 127.0) - 63.0 / 64.0).abs() < 1e-6);
    }

    #[test]
    fn a_place_comes_back() {
        for signed in -64..=63 {
            let p = signed as f32 / 64.0;
            assert!((place(stored(p)) - p).abs() < 1e-6, "{signed}");
        }
        assert_eq!(stored(0.0), 0.0);
        assert!((fader(from_fader(0.5)) - 0.5).abs() < 1e-6);
        assert!(fader(from_fader(1.0)) > 0.99 && fader(from_fader(0.0)) == 0.0);
    }
}
