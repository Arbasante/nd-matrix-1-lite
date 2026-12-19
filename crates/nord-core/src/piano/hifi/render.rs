//! Block render of the high-fidelity engine: the voices (`voices.rs`), added up in voice order,
//! then the strings and the layer frame after frame.

use super::voices::render_voice;
use super::{damper, Hifi};
use crate::piano::{PianoLayer, PianoVoice};

/// Fall of the key-up sample in seconds and of released notes (normal, soft).
/// ASSUMED: the constants of the default engine (`piano.rs`).
const KEY_UP_S: f32 = 1.15;
const RELEASE_S: f32 = 0.080;
const SOFT_RELEASE_S: f32 = 0.180;

impl PianoVoice {
    /// Envelope factor per frame, constant until the next key or pedal move.
    pub(in crate::piano) fn fall(&self, tail_s: f32, sample_rate: f32) -> f32 {
        let over = |seconds: f32| (-1.0 / (seconds * sample_rate)).exp();
        if self.shed {
            over(crate::piano::voice_shed::SHED_S)
        } else if self.is_release_sample {
            over(KEY_UP_S)
        } else if self.releasing {
            let own = if self.parts.release_s > 0.0 {
                self.parts.release_s
            } else {
                RELEASE_S
            };
            let soft = if self.soft_release {
                SOFT_RELEASE_S / RELEASE_S
            } else {
                1.0
            };
            let tail = if self.struck_again { 0.0 } else { tail_s };
            over((own * soft).max(tail))
        } else {
            1.0
        }
    }
}

impl PianoLayer {
    /// Renders `out` (at most `MAX_CHUNK` frames). Allocation free. The result does not depend on
    /// how the frames are cut into blocks, nor on who rendered the voices (`voices.rs`).
    pub(in crate::piano) fn render_hifi(&mut self, out: &mut [[f32; 2]]) {
        // Taken out for the time of the call, so the voices can be borrowed beside it.
        let Some(mut h) = self.hifi.take() else {
            return;
        };
        let n = out.len();
        out.fill([0.0; 2]);
        debug_assert!(
            !h.ahead || h.block.frames == n,
            "voices prepared for another block"
        );
        if !(h.ahead && h.block.frames == n) {
            self.begin_hifi_block(&mut h, n);
            let sound = self.sound.as_deref();
            let weights = &mut h.weights;
            for (k, v) in self.voices.iter_mut().enumerate() {
                if v.active {
                    let buf = &mut h.voice_out[k][..n];
                    h.voice_len[k] = render_voice(v, sound, &h.block, &h.lifts[..n], buf, weights);
                }
            }
        }
        h.ahead = false;
        self.mix_voices(&mut h, out);
        if h.strings_on {
            h.strings.run(&h.all[..n], &h.own, out);
        }
        self.hifi = Some(h);

        for o in out {
            if self.steal_fade.is_active() {
                let [l, r] = self.steal_fade.tick();
                *o = [o[0] + l, o[1] + r];
            }
            *o = self.finish_frame(*o, true, None);
        }
    }

    /// Start of a block of `n` frames: the damper lift at each frame, the strings of the held keys
    /// and what the voices share. No voice has written yet.
    pub(super) fn begin_hifi_block(&self, h: &mut Hifi, n: usize) {
        let goal = if self.damper_pedal_down {
            1.0
        } else if self.damper_half {
            0.5
        } else {
            0.0
        };
        for lift in &mut h.lifts[..n] {
            h.lift += h.lift_k * (goal - h.lift);
            if (goal - h.lift).abs() < 1e-4 {
                h.lift = goal;
            }
            *lift = h.lift;
        }
        h.strings_on = self.follow_strings(h, n);
        h.voice_len.fill(0);
        h.block = self.voice_block(n);
    }

    /// Adds the voices' outputs into `out` in voice order, and what they give the strings of the
    /// held keys.
    fn mix_voices(&self, h: &mut Hifi, out: &mut [[f32; 2]]) {
        let octave = self.octave_shift.clamp(-2, 2) * 12;
        for (k, v) in self.voices.iter().enumerate() {
            let frames = h.voice_len[k];
            if frames == 0 {
                continue;
            }
            let key = u8::try_from(i16::from(v.note) + i16::from(octave)).unwrap_or(0);
            let place = h.strings.slot(key).filter(|_| h.strings_on);
            let voice = &h.voice_out[k][..frames];
            for (i, (o, x)) in out.iter_mut().zip(voice).enumerate() {
                o[0] += x[0];
                o[1] += x[1];
                if h.strings_on {
                    // With the pedal down the recording has the ring of all strings in it.
                    let left = if v.parts.open { 1.0 - h.lifts[i] } else { 1.0 };
                    let x = 0.5 * (x[0] + x[1]) * left * self.string_res_gain;
                    h.all[i] += x;
                    if let Some(place) = place {
                        h.own[place][i] += x;
                    }
                }
            }
        }
    }

    /// Brings the strings of the held keys up to date and clears their notes; `false` when no
    /// string rings.
    fn follow_strings(&self, h: &mut Hifi, n: usize) -> bool {
        let on = self.string_resonance_enabled
            && damper::is_acoustic(self.category)
            && self.has_piano_body();
        let octave = i16::from(self.octave_shift.clamp(-2, 2)) * 12;
        let held = |key: u8| {
            let place = usize::try_from(i16::from(key) - octave);
            on && place.is_ok_and(|k| self.undamped_keys.get(k).is_some_and(|d| *d))
        };
        let tune = (self.master_tune_cents / 1200.0).exp2();
        h.strings.follow(held, tune, self.sample_rate);
        if h.strings.is_silent() {
            return false;
        }
        h.all[..n].fill(0.0);
        h.own.iter_mut().for_each(|own| own[..n].fill(0.0));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn released_notes_fall_with_the_time_that_applies() {
        let fs = 48_000.0;
        let seconds = |v: PianoVoice, tail: f32| -1.0 / (v.fall(tail, fs).ln() * fs);
        let v = PianoVoice::default();
        assert_eq!(v.fall(2.0, fs), 1.0, "a held note keeps its recorded decay");
        let up = PianoVoice {
            releasing: true,
            ..v
        };
        let near = |a: f32, b: f32| assert!((a - b).abs() < b * 0.02, "{a} for {b}");
        near(seconds(up, 0.0), RELEASE_S);
        near(seconds(up, 2.0), 2.0);
        let soft = PianoVoice {
            soft_release: true,
            ..up
        };
        near(seconds(soft, 0.0), SOFT_RELEASE_S);
        let key_up = PianoVoice {
            is_release_sample: true,
            ..up
        };
        near(seconds(key_up, 2.0), KEY_UP_S);
    }
}
