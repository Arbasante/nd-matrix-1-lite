//! What the organ and synth layers sound now, for their meters (D317).
//!
//! The engine measures every layer after its effects and fader and publishes it with the rest of
//! its telemetry (`Telemetry::layer_peak`); the window reads it lock-free once per picture.

use nord_gui::audio::AudioHandle;
use std::ops::Range;

/// Engine layers of the organ (A, B) and the synth (A, B, C).
pub const ORGAN: Range<usize> = 0..2;
pub const SYNTH: Range<usize> = 4..7;

/// Below this a meter shows nothing and the window may rest. ASSUMED: -80 dB, under any meter cell.
pub const SILENT: f32 = 1e-4;

/// Peak of the seven layers, full scale 1.0; silence while the engine publishes nothing.
pub fn peaks(audio: &AudioHandle) -> [f32; 7] {
    audio
        .telemetry()
        .latest()
        .get()
        .map_or([0.0; 7], |t| t.layer_peak)
}

/// The loudest of `layers`.
pub fn loudest(peaks: &[f32; 7], layers: Range<usize>) -> f32 {
    peaks[layers].iter().fold(0.0, |m, p| m.max(*p))
}

/// `true` while some layer of the organ or synth sounds.
pub fn sounding(peaks: &[f32; 7]) -> bool {
    loudest(peaks, ORGAN) > SILENT || loudest(peaks, SYNTH) > SILENT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sections_read_their_own_layers() {
        let mut p = [0.0; 7];
        assert!(!sounding(&p));
        p[2] = 0.9;
        assert!(!sounding(&p), "the pianos have meters of their own");
        p[5] = 0.3;
        p[6] = 0.1;
        assert_eq!((loudest(&p, ORGAN), loudest(&p, SYNTH)), (0.0, 0.3));
        assert!(sounding(&p));
        let (audio, _rx) = AudioHandle::new();
        assert_eq!(peaks(&audio), [0.0; 7], "no engine yet");
    }
}
