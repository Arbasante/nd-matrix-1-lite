//! `SynthLayer::all_controls` (D316, opt-in, default off): the controls the firmware-strip render
//! path leaves without effect act on every oscillator.
//!
//! Without it UNISON reaches the older Analog and Wavetable oscillators only, the `SAMPLES`
//! oscillator knows no pitch, glide, vibrato or oscillator envelope, the envelope does not move Osc
//! Ctrl of the Analog stages, and the firmware filter ignores its drive. The renders that are
//! compared with the hardware keep that state, so the switch is off unless a player asks for it.
//!
//! ASSUMED: all of it. The laws are those of the oscillators that have the control already
//! (`render.rs`), carried over; recordings of the hardware with a sample layer, vibrato and unison
//! would confirm or correct them.

use super::{FwStageState, UNISON_START_PHASES, UNISON_VOICES, UNISON_VOICE_COUNT};
use crate::phase_wrap::wrap_pos;
use std::f32::consts::TAU;

/// Phases and feedback of the three FM operators.
#[derive(Debug, Clone, Copy, Default)]
pub struct FmState {
    carrier: f32,
    modulator: f32,
    sub: f32,
    feedback: f32,
}

/// What one FM sample needs besides its phases.
#[derive(Debug, Clone, Copy)]
pub(super) struct FmKnobs {
    pub ratio: f32,
    pub sub_ratio: f32,
    pub feedback: f32,
    pub sub_amount: f32,
    /// Depth with its envelope.
    pub index: f32,
}

impl FmState {
    /// One sample at the increment `dt`; the same operators as `SynthOscMode::Fm` in `render.rs`.
    pub(super) fn next(&mut self, dt: f32, k: &FmKnobs) -> f32 {
        let sub = (TAU * self.sub).sin();
        let fb = k.feedback * 1.8 * self.feedback;
        let modulator = (TAU * self.modulator + fb + k.sub_amount * 3.5 * sub).sin();
        self.feedback = 0.5 * (self.feedback + modulator);
        let out = (TAU * self.carrier + 4.0 * k.index * modulator).sin();
        self.carrier = wrap_pos(self.carrier + dt, 1.0);
        self.modulator = wrap_pos(self.modulator + k.ratio * dt, 1.0);
        self.sub = wrap_pos(self.sub + k.sub_ratio * dt, 1.0);
        out
    }
}

/// Oscillator state of one unison partner.
#[derive(Debug, Clone, Copy, Default)]
pub struct Partner {
    pub stage: FwStageState,
    pub sample_pos: f64,
    pub fm: FmState,
}

impl Partner {
    /// The partners of a new note, spread over the cycle like the older unison.
    pub(super) fn start(stage: FwStageState) -> [Self; 4] {
        UNISON_START_PHASES.map(|at| {
            let mut p = Self {
                stage,
                ..Self::default()
            };
            (p.fm.carrier, p.fm.modulator) = (at, at);
            let turn = (f64::from(at) * 4_294_967_296.0) as u32;
            for phase in &mut p.stage.wb.phase {
                *phase = phase.wrapping_add(turn);
            }
            p
        })
    }
}

/// Sums the partners of unison `level`, each mostly in one channel. `osc(k, ratio)` renders
/// partner `k` at its detuned pitch; a stereo source gives its right channel as well.
pub(super) fn unison(
    level: usize,
    gain: f32,
    weak: f32,
    pan_norm: f32,
    mut osc: impl FnMut(usize, f32) -> (f32, Option<f32>),
) -> (f32, Option<f32>) {
    let mut sum = (0.0f32, 0.0f32);
    let count = UNISON_VOICE_COUNT[level];
    for (k, voice) in UNISON_VOICES[level][..count].iter().enumerate() {
        let (l, r) = osc(k, voice.ratio);
        let (gl, gr) = super::dsp::unison_pan(voice.strong_left, weak, pan_norm);
        sum.0 += l * gain * gl;
        sum.1 += r.unwrap_or(l) * gain * gr;
    }
    (sum.0, Some(sum.1))
}

/// Saturation in front of the filter, `amount` `0..=1`; untouched at zero. The gain law is the one
/// of the older filter (`dsp.rs`).
pub(super) fn drive(x: f32, amount: f32) -> f32 {
    if amount > 0.0 {
        ((1.0 + 2.0 * amount.min(1.0)) * x).tanh()
    } else {
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::{SynthLayer, SynthOscMode, SynthSampleSound, VaWaveform, VibratoMode};
    use std::sync::Arc;

    const MODES: [SynthOscMode; 4] = [
        SynthOscMode::Analog,
        SynthOscMode::Wavetable,
        SynthOscMode::Fm,
        SynthOscMode::Sample,
    ];

    fn layer(mode: SynthOscMode, all: bool) -> SynthLayer {
        let tone: Vec<f32> = (0..9600).map(|n| (n as f32 * 0.05).sin() * 0.5).collect();
        let sound =
            SynthSampleSound::new_synthetic("Tone", 60, &tone, 48_000.0, Some((0, 9_599)), 0);
        let mut s = SynthLayer::new(48_000.0);
        s.osc_mode = mode;
        s.waveform = VaWaveform::Saw;
        s.all_controls = all;
        s.load_sample(Some(Arc::new(sound)));
        s
    }

    fn play(mut s: SynthLayer, notes: &[u8]) -> Vec<[f32; 2]> {
        let mut out = Vec::new();
        for note in notes {
            s.note_on(*note, 100);
            out.extend((0..4_800).map(|_| s.render_frame()));
        }
        assert!(out.iter().flatten().all(|x| x.is_finite() && x.abs() < 4.0));
        out
    }

    type Set = fn(&mut SynthLayer);

    /// Every control the older paths leave out on one oscillator or another.
    const CONTROLS: [(&str, Set); 6] = [
        ("unison", |s| s.unison = 2),
        ("pitch", |s| s.pitch_cents = 300.0),
        ("glide", |s| (s.mono, s.glide_sec) = (true, 0.3)),
        ("vibrato", |s| {
            (s.vibrato_mode, s.vibrato_depth_cents) = (VibratoMode::On, 50.0)
        }),
        ("envelope to pitch", |s| {
            (s.osc_env_to_pitch, s.osc_env_amount) = (true, 0.5)
        }),
        ("drive", |s| (s.filter_on, s.filter_drive) = (true, 1.0)),
    ];

    #[test]
    fn every_control_is_heard_on_every_oscillator() {
        for mode in MODES {
            for (name, set) in CONTROLS {
                let mut plain = layer(mode, true);
                let mut turned = layer(mode, true);
                // What else the control needs stays the same on both sides.
                (plain.mono, plain.filter_drive) = (name == "glide", 0.0);
                turned.filter_drive = 0.0;
                set(&mut turned);
                plain.filter_on = turned.filter_on;
                let (a, b) = (play(plain, &[60, 67]), play(turned, &[60, 67]));
                assert!(a != b, "{name} on {mode:?}");
            }
        }
    }

    #[test]
    fn the_switch_alone_changes_nothing() {
        for mode in MODES {
            let set = |all| {
                let mut s = layer(mode, all);
                s.filter_drive = 0.0;
                play(s, &[60, 64])
            };
            assert!(set(false) == set(true), "{mode:?}");
        }
    }

    #[test]
    fn a_sample_is_tuned_like_an_oscillator() {
        // An octave by PITCH is the octave of the keyboard, and legato moves a sounding sample.
        let up = |cents: f32, note: u8| {
            let mut s = layer(SynthOscMode::Sample, true);
            s.pitch_cents = cents;
            s.note_on(note, 100);
            s.render_frame();
            s.voices[0].sample_pos
        };
        assert!((up(1200.0, 60) - up(0.0, 72)).abs() < 1e-6);
        let mut s = layer(SynthOscMode::Sample, true);
        (s.mono, s.legato) = (true, true);
        s.note_on(60, 100);
        s.render_frame();
        s.note_on(72, 100);
        let before = s.voices[0].sample_pos;
        s.render_frame();
        assert!((s.voices[0].sample_pos - before - 2.0).abs() < 1e-4);
    }

    #[test]
    fn no_drive_is_the_signal_itself() {
        assert_eq!(drive(0.7, 0.0), 0.7);
        assert!(drive(0.2, 1.0) > 0.5 && drive(9.0, 1.0) <= 1.0);
    }
}
