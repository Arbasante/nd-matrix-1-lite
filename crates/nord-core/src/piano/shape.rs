//! What the layer does to the sum of its voices: pedal noise, timbre, soft pedal, dynamics
//! compressor and sympathetic string resonance. Shared by both render paths of the layer.

use super::{PianoCategory, PianoLayer, PianoTimbre};
use std::f32::consts::TAU;

/// Filter memory of the timbre contour for one signal.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct TimbreState {
    lp: f32,
    low_lp: f32,
    bp: [f32; 2],
}

impl TimbreState {
    /// What the contour adds to `x`.
    #[inline]
    fn delta(&mut self, x: f32, timbre: PianoTimbre, electric: bool, inv_fs: f32) -> f32 {
        let lp_hz = match timbre {
            PianoTimbre::Soft => 1800.0,
            PianoTimbre::Bright => 2500.0,
            _ => 3800.0,
        };
        let lp_a = (TAU * lp_hz * inv_fs).clamp(0.02, 0.75);
        self.lp += lp_a * (x - self.lp);
        let high = x - self.lp;

        // Low-warmth shelf (120 Hz) for Dyno preamps
        let low_a = (TAU * 120.0 * inv_fs).clamp(0.005, 0.25);
        self.low_lp += low_a * (x - self.low_lp);

        // Resonant midrange presence bell (1.2 kHz for Mid, 800 Hz scoop for Dyno2). On the
        // Electric type SOFT/MID/BRIGHT are tailored (manual p.26): the bell sits in the upper
        // mid-range (ASSUMED 2.2 kHz: tine "bell"/presence band; confirm by a sweep of the
        // hardware TIMBRE steps on an EP model).
        let bell_hz = if timbre == PianoTimbre::Dyno2 {
            800.0
        } else if electric {
            2200.0
        } else {
            1200.0
        };
        let w = (TAU * bell_hz * inv_fs).clamp(0.01, 0.45);
        self.bp[0] += w * (x - self.bp[0] - 0.65 * self.bp[1]);
        self.bp[1] += w * self.bp[0];
        let mid_bell = self.bp[0];

        match timbre {
            PianoTimbre::Off => 0.0,
            // Electric SOFT: less treble and bell, ASSUMED gains (manual p.26 wording only).
            PianoTimbre::Soft if electric => -0.55 * high - 0.30 * mid_bell,
            // Electric MID: upper-mid presence boost, ASSUMED gain.
            PianoTimbre::Mid if electric => 0.60 * mid_bell,
            // Electric BRIGHT: presence plus treble, ASSUMED gains.
            PianoTimbre::Bright if electric => 0.50 * mid_bell + 0.65 * high,
            PianoTimbre::Soft => -0.50 * high,
            PianoTimbre::Mid => 0.50 * mid_bell,
            PianoTimbre::Bright => 0.65 * high,
            PianoTimbre::Dyno1 => 0.42 * self.low_lp + 0.75 * high,
            PianoTimbre::Dyno2 => 0.45 * self.low_lp - 0.35 * mid_bell + 0.90 * high,
        }
    }
}

impl PianoLayer {
    #[inline]
    fn next_noise(&mut self) -> f32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x;
        ((x as i32) as f32) * (1.0 / i32::MAX as f32)
    }

    /// The contour of `timbre`. With `stereo` each side is filtered by itself and the width of the
    /// recording stays; otherwise both sides get what the mono sum gives.
    pub(super) fn process_timbre(
        &mut self,
        [l, r]: [f32; 2],
        stereo: bool,
        inv_fs: f32,
    ) -> [f32; 2] {
        if self.firmware_timbre_mode().is_some() {
            return [l, r];
        }
        let electric = self.category == PianoCategory::Electric;
        let [a, b] = &mut self.timbre_state;
        if stereo {
            if self.timbre == PianoTimbre::Off {
                return [l, r];
            }
            let l = l + a.delta(l, self.timbre, electric, inv_fs);
            return [l, r + b.delta(r, self.timbre, electric, inv_fs)];
        }
        let delta = a.delta(0.5 * (l + r), self.timbre, electric, inv_fs);
        [l + delta, r + delta]
    }

    /// Bit `n` is set while a key of pitch class `n` is held (MIDI 24 to 107).
    pub(super) fn held_pitch_classes(&self) -> u16 {
        let keys = self.undamped_keys[24..108].iter().enumerate();
        keys.fold(0, |m, (i, &on)| m | u16::from(on) << (i % 12))
    }

    /// One frame of the layer from the sum of its voices. `held` is
    /// [`Self::held_pitch_classes`], `None` for an engine with its own string resonance; `stereo` see [`Self::process_timbre`].
    #[inline]
    pub(super) fn finish_frame(
        &mut self,
        [mut sum_l, mut sum_r]: [f32; 2],
        stereo: bool,
        held: Option<u16>,
    ) -> [f32; 2] {
        let inv_fs = 1.0 / self.sample_rate;
        // Dynamic pedal thump + felt brush transient (CC64/CC66/CC67) without FM pitch chirp
        let mut brush_excite = 0.0f32;
        if self.pedal_noise_env > 1e-5 || self.pedal_brush_env > 1e-5 {
            let noise = self.next_noise();
            let raw_thump = self.pedal_noise_env * (0.55 + 0.45 * noise) * 0.30
                + noise * self.pedal_brush_env * 0.25;
            let lp_a = (TAU * self.pedal_cutoff_hz * inv_fs).clamp(0.005, 0.35);
            self.pedal_lp_state += lp_a * (raw_thump - self.pedal_lp_state);
            sum_l += self.pedal_lp_state * self.pedal_noise_gain;
            sum_r += self.pedal_lp_state * self.pedal_noise_gain;
            brush_excite = self.pedal_brush_env * 0.18 * noise;
            self.pedal_noise_env *= (-inv_fs / 0.045).exp();
            self.pedal_brush_env *= (-inv_fs / 0.030).exp();
        }

        // Timbre spectral contour (Soft, Mid, Bright, Dyno1, Dyno2)
        let [mut shaped_l, mut shaped_r] = self.process_timbre([sum_l, sum_r], stereo, inv_fs);

        // Una Corda subtle hammer warmth when soft_pedal_down is active
        if self.soft_pedal_down {
            shaped_l *= 0.90;
            shaped_r *= 0.90;
        }

        // Dynamic Range Compression (`DYN COMP` 1, 2, 3)
        if self.dyn_comp > 0 {
            let peak = shaped_l.abs().max(shaped_r.abs());
            let atk_tau = 0.004;
            let rel_tau = 0.090;
            let coeff = if peak > self.dyn_comp_env {
                (inv_fs / atk_tau).min(1.0)
            } else {
                (inv_fs / rel_tau).min(1.0)
            };
            self.dyn_comp_env += coeff * (peak - self.dyn_comp_env);
            let amt = f32::from(self.dyn_comp.min(3)) / 3.0;
            let comp_gain = if self.dyn_comp_env > 0.12 {
                1.0 / (1.0 + amt * 2.8 * (self.dyn_comp_env - 0.12))
            } else {
                1.0 + 0.35 * amt
            };
            shaped_l *= comp_gain;
            shaped_r *= comp_gain;
        }

        // Sympathetic string resonance: fires across all 12 harp strings when damper pedal is down,
        // or across matching undamped pitch classes when keys are silently held.
        let shaped_mono = 0.5 * (shaped_l + shaped_r) + brush_excite;
        let mut res_l = 0.0f32;
        let mut res_r = 0.0f32;
        if let Some(held) = held.filter(|_| self.string_resonance_enabled) {
            if self.damper_pedal_down {
                for (i, r) in self.resonators.iter_mut().enumerate() {
                    let y = r.process(shaped_mono * 0.0045);
                    if i % 2 == 0 {
                        res_l += y * 0.72;
                        res_r += y * 0.28;
                    } else {
                        res_l += y * 0.28;
                        res_r += y * 0.72;
                    }
                }
            } else {
                for (i, r) in self.resonators.iter_mut().enumerate() {
                    if held >> ((24 + i * 7) % 12) & 1 == 1 {
                        let y = r.process(shaped_mono * 0.009);
                        if i % 2 == 0 {
                            res_l += y * 0.72;
                            res_r += y * 0.28;
                        } else {
                            res_l += y * 0.28;
                            res_r += y * 0.72;
                        }
                    }
                }
            }
        }

        [
            shaped_l + res_l * self.string_res_gain,
            shaped_r + res_r * self.string_res_gain,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INV_FS: f32 = 1.0 / 48_000.0;

    fn tone(n: usize) -> f32 {
        (n as f32 * 0.6).sin() * 0.3
    }

    #[test]
    fn stereo_timbre_treats_equal_sides_alike_and_leaves_a_silent_side_silent() {
        let layer = || {
            let mut p = PianoLayer::new(48_000.0);
            p.timbre = PianoTimbre::Bright;
            p
        };
        let (mut mono, mut stereo, mut left) = (layer(), layer(), layer());
        for n in 0..500 {
            let x = tone(n);
            let a = mono.process_timbre([x, x], false, INV_FS);
            let b = stereo.process_timbre([x, x], true, INV_FS);
            assert!((a[0] - b[0]).abs() < 1e-6 && b[0] == b[1]);
            assert_eq!(left.process_timbre([x, 0.0], true, INV_FS)[1], 0.0);
        }
    }

    #[test]
    fn held_keys_show_as_pitch_classes() {
        let mut p = PianoLayer::new(48_000.0);
        assert_eq!(p.held_pitch_classes(), 0);
        for key in [24, 60, 67, 108] {
            p.undamped_keys[key] = true;
        }
        assert_eq!(p.held_pitch_classes(), 1 | 1 << 7);
    }
}
