//! Click-free end of a stolen voice, shared by the piano and synth layers.
//!
//! A note-on that finds no free voice recycles a sounding one, which would jump from its last
//! sample to the new voice's first: a click on every note past the polyphony limit. The layer
//! hands the recycled voice's last output to [`StealFade::push`] and adds [`StealFade::tick`] to
//! its mix, so that level decays to zero instead. One state per layer whatever the number of
//! steals, allocation free, and an exact no-op (`is_active() == false`) until a voice is stolen.

/// Decay time constant of the residual in seconds. ASSUMED: the firmware's own steal ramp is not
/// decoded; 3 ms spreads the step well below an audible click and is over before the next note.
/// A trace of the ARM voice allocator with every voice busy would replace it.
pub const STEAL_FADE_TAU_S: f32 = 0.003;

/// ASSUMED: level (-120 dBFS) under which the residual is dropped; inaudible, and it keeps the
/// state out of the denormal range.
const SILENT: f32 = 1.0e-6;

/// Decaying sum of the last outputs of the stolen voices of one layer, `[left, right]`.
#[derive(Debug, Clone, Copy)]
pub struct StealFade {
    residual: [f32; 2],
    pole: f32,
}

impl StealFade {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            residual: [0.0; 2],
            pole: (-1.0 / (STEAL_FADE_TAU_S * sample_rate.max(8000.0))).exp(),
        }
    }

    /// Takes over a voice that is about to be overwritten, given its last output.
    pub fn push(&mut self, last_out: [f32; 2]) {
        if last_out.iter().all(|v| v.is_finite()) {
            self.residual[0] += last_out[0];
            self.residual[1] += last_out[1];
        }
    }

    /// `false` while nothing fades: the caller then leaves its mix untouched.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.residual != [0.0, 0.0]
    }

    /// The residual of this frame; decays the state for the next one.
    #[inline]
    pub fn tick(&mut self) -> [f32; 2] {
        let out = self.residual;
        for v in &mut self.residual {
            *v *= self.pole;
            if v.abs() < SILENT {
                *v = 0.0;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_at_the_last_output_decays_smoothly_and_goes_idle() {
        let mut f = StealFade::new(48_000.0);
        assert!(!f.is_active());
        f.push([0.5, -0.25]);
        assert_eq!(f.tick(), [0.5, -0.25], "continuous with the stolen voice");
        let mut prev = 0.5;
        let mut frames = 0;
        while f.is_active() {
            let [l, _] = f.tick();
            assert!(l <= prev && prev - l < 0.5 * 0.01, "{prev} to {l}");
            prev = l;
            frames += 1;
        }
        // ln(0.5 / 1e-6) = 13.1 time constants = 39 ms
        assert!((1_700..2_100).contains(&frames), "{frames}");
        assert_eq!(f.tick(), [0.0, 0.0]);
    }

    #[test]
    fn a_non_finite_voice_never_enters_the_mix() {
        let mut f = StealFade::new(48_000.0);
        f.push([f32::NAN, 0.1]);
        f.push([f32::INFINITY, 0.1]);
        assert!(!f.is_active());
    }
}
