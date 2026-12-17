//! Open strings: what the strings of a held key add while other notes sound (D313).
//!
//! The recordings have this for the pedal only: the strikes with the dampers lifted hold the ring
//! of the whole harp. A held key lifts one damper, so its strings ring with every other note that
//! shares a partial with them, and stop when the key goes up. Each held key gets its first
//! partials as resonators, driven by all notes but its own.

use std::f32::consts::TAU;

/// Keys that can ring at once. ASSUMED: ten fingers, and a few that are still being damped.
pub(super) const STRINGS: usize = 16;
/// Partials of one string. ASSUMED: higher ones are weak and gone within a second.
const PARTIALS: usize = 8;
/// Highest partial. ASSUMED: above it a piano string has little energy left.
const TOP_HZ: f32 = 6000.0;
/// Level of a resonator in tune with its driver.
/// EMPIRICAL: with the strings of all 88 keys open the model was compared with what lifted dampers
/// add in the recordings of White Grand XL 6.3 and Velvet Grand Med 6.1 (notes 36 to 84). It stays
/// 3 to 4 dB under them at 0.1 to 0.3 s, 5 to 6 dB at 0.5 to 1 s and 12 to 17 dB at 2 to 3 s:
/// on the quiet side on purpose, `docs/research/npno-hifi-engine.md` s4.
const LEVEL: f32 = 0.30;
/// Time to -60 dB with the key up. EMPIRICAL: the key-up strokes of three pianos fall 20 dB in
/// 0.1 s (treble) to 0.45 s (bass).
const DAMPED_S: f32 = 0.5;
/// Square amplitude at which a damped string is given up (-100 dB).
const GONE: f32 = 1e-10;

/// Time to -60 dB of the first partial with the key held. ASSUMED: 20 s at note 36 to 3 s at note
/// 84, the order of a grand's late decay, raised until the comparison of [`LEVEL`] came close;
/// higher partials fall faster.
fn ring_s(key: f32, partial: f32) -> f32 {
    20.0 * ((36.0 - key) / 18.0).exp2() / partial.sqrt()
}

/// Frequency of a partial. ASSUMED: the stiffness of a medium grand (textbook, Fletcher and
/// Rossing), which the tuner follows so that octaves agree.
fn partial_hz(key: f32, n: f32, tune: f32) -> f32 {
    let stiff = 1.5e-4 * ((key - 48.0) / 12.0).exp2();
    440.0 * ((key - 69.0) / 12.0).exp2() * tune * n * (1.0 + stiff * n * n).sqrt()
}

#[derive(Debug, Clone, Copy, Default)]
struct OpenString {
    key: u8,
    held: bool,
    live: bool,
    pan: [f32; 2],
    re: [f32; PARTIALS],
    im: [f32; PARTIALS],
    /// Turn and fall per frame, held and damped, and the share of the driver.
    open: [[f32; PARTIALS]; 2],
    shut: [[f32; PARTIALS]; 2],
    drive: [f32; PARTIALS],
}

impl OpenString {
    fn new(key: u8, tune: f32, sample_rate: f32) -> Self {
        let k = f32::from(key);
        // Low strings left, high strings right, as the player hears them. ASSUMED: half the width.
        let side = ((k - 64.0) / 88.0).clamp(-0.5, 0.5);
        let mut s = Self {
            key,
            held: true,
            live: true,
            pan: [0.5 - 0.5 * side, 0.5 + 0.5 * side],
            ..Self::default()
        };
        for i in 0..PARTIALS {
            let n = i as f32 + 1.0;
            let hz = partial_hz(k, n, tune);
            if hz > TOP_HZ.min(0.45 * sample_rate) {
                break;
            }
            let (sin, cos) = (TAU * hz / sample_rate).sin_cos();
            let fall = |seconds: f32| (-6.907_755 / (seconds * sample_rate)).exp();
            let open = fall(ring_s(k, n));
            let shut = fall(DAMPED_S.min(ring_s(k, n)));
            (s.open[0][i], s.open[1][i]) = (open * cos, open * sin);
            (s.shut[0][i], s.shut[1][i]) = (shut * cos, shut * sin);
            s.drive[i] = 2.0 * LEVEL * (1.0 - open);
        }
        s
    }

    fn energy(&self) -> f32 {
        let squares = self.re.iter().chain(&self.im).map(|x| x * x);
        squares.sum()
    }

    /// Rings with `all` minus `own`, frame by frame.
    fn run(&mut self, all: &[f32], own: &[f32], out: &mut [[f32; 2]]) {
        let [c, s] = if self.held { self.open } else { self.shut };
        // Nothing new reaches strings under a damper.
        let gate = if self.held { 1.0 } else { 0.0 };
        for ((o, all), own) in out.iter_mut().zip(all).zip(own) {
            let x = (all - own) * gate;
            let mut y = 0.0;
            for i in 0..PARTIALS {
                let (re, im) = (self.re[i], self.im[i]);
                self.re[i] = c[i] * re - s[i] * im + self.drive[i] * x;
                self.im[i] = s[i] * re + c[i] * im;
                y += self.im[i];
            }
            o[0] += y * self.pan[0];
            o[1] += y * self.pan[1];
        }
    }
}

/// The strings of the held keys. Allocation free.
#[derive(Debug, Clone, Default)]
pub(super) struct Strings {
    items: [OpenString; STRINGS],
}

impl Strings {
    /// Follows the keyboard: `held` tells whether a key is down. `tune` is the pitch factor.
    pub(super) fn follow(&mut self, held: impl Fn(u8) -> bool, tune: f32, sample_rate: f32) {
        for s in self.items.iter_mut().filter(|s| s.live) {
            s.held = held(s.key);
            s.live = s.held || s.energy() > GONE;
        }
        for key in (21..=108).filter(|k| held(*k)) {
            if self.slot(key).is_some() {
                continue;
            }
            let free = self.items.iter_mut().find(|s| !s.live);
            if let Some(s) = free {
                *s = OpenString::new(key, tune, sample_rate);
            }
        }
    }

    /// Place of the strings of `key`, whose own notes must not drive them.
    pub(super) fn slot(&self, key: u8) -> Option<usize> {
        self.items.iter().position(|s| s.live && s.key == key)
    }

    pub(super) fn is_silent(&self) -> bool {
        self.items.iter().all(|s| !s.live)
    }

    /// Adds the ring of every string to `out`: `all` is the sum of the notes, `own` the notes of
    /// each string's key.
    pub(super) fn run(&mut self, all: &[f32], own: &[impl AsRef<[f32]>], out: &mut [[f32; 2]]) {
        let live = self.items.iter_mut().zip(own).filter(|(s, _)| s.live);
        for (s, own) in live {
            s.run(all, own.as_ref(), out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    fn tone(key: f32, frames: usize) -> Vec<f32> {
        let step = TAU * partial_hz(key, 1.0, 1.0) / FS;
        (0..frames).map(|i| (i as f32 * step).sin()).collect()
    }

    /// Loudest side of the ring of a held C3 over the last quarter of `x`.
    fn ring(x: &[f32], own: bool) -> f32 {
        let mut s = Strings::default();
        s.follow(|k| k == 48, 1.0, FS);
        assert_eq!(s.slot(48), Some(0));
        let silence = vec![0.0; x.len()];
        let own = vec![if own { x.to_vec() } else { silence }; STRINGS];
        let mut out = vec![[0.0f32; 2]; x.len()];
        s.run(x, &own, &mut out);
        let tail = &out[x.len() * 3 / 4..];
        tail.iter()
            .fold(0.0, |m, f| m.max(f[0].abs()).max(f[1].abs()))
    }

    #[test]
    fn a_held_key_rings_with_its_octave_and_not_with_a_semitone_or_itself() {
        let octave = tone(60.0, 48_000);
        let wrong = tone(61.0, 48_000);
        let heard = ring(&octave, false);
        assert!(heard > 0.05, "{heard}");
        assert!(ring(&wrong, false) < 0.2 * heard, "{}", ring(&wrong, false));
        assert_eq!(ring(&octave, true), 0.0, "its own note is recorded");
    }

    #[test]
    fn the_damper_stops_the_strings_and_frees_their_place() {
        let mut s = Strings::default();
        s.follow(|k| k == 48 || k == 52, 1.0, FS);
        let x = tone(60.0, 48_000);
        let own = vec![vec![0.0; 48_000]; STRINGS];
        s.run(&x, &own, &mut vec![[0.0; 2]; 48_000]);
        s.follow(|k| k == 52, 1.0, FS);
        assert!(s.slot(48).is_some(), "still ringing");
        s.run(&x, &own, &mut vec![[0.0; 2]; 48_000]);
        s.follow(|k| k == 52, 1.0, FS);
        assert_eq!((s.slot(48), s.slot(52)), (None, Some(1)));
        s.follow(|_| false, 1.0, FS);
        s.run(&x, &own, &mut vec![[0.0; 2]; 48_000]);
        s.follow(|_| false, 1.0, FS);
        assert!(s.is_silent());
    }

    #[test]
    fn the_whole_keyboard_held_stays_finite_and_within_its_places() {
        let mut s = Strings::default();
        s.follow(|_| true, 1.0, FS);
        assert!(s.slot(21).is_some() && s.slot(108).is_none());
        let x = vec![1.0; 48_000];
        let own = vec![vec![0.0; 48_000]; STRINGS];
        let mut out = vec![[0.0; 2]; 48_000];
        s.run(&x, &own, &mut out);
        assert!(out.iter().flatten().all(|v| v.is_finite() && v.abs() < 4.0));
    }
}
