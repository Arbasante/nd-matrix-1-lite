//! What the Delay does when a control moves: the digital delay fades from the old echo time to the
//! new one, and a delay that was switched off forgets what it held.

use super::{read_ring_interpolated, LayerFxChain, DELAY_LINE_LEN};

/// Length of the fade between two echo times. VERIFIED: the firmware cross-fades two taps for
/// 45 ms when the value changes (`firmware_fx.rs`, `delay_time`). The linear shape is ASSUMED.
const FADE_S: f32 = 0.045;

/// Samples of each line cleared per frame while the delay is off: the 131,072 of a line take
/// 2048 frames. ASSUMED: small enough to cost nothing, soon enough for a switch by hand.
const CLEAR_STEP: usize = 64;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct DelayTap {
    /// Echo time (samples) the output fades away from, and how much of it is left (`0` = none).
    from: f32,
    left: f32,
    /// Samples of each line that still hold sound from before the delay was switched off.
    dirty: usize,
    used: bool,
}

impl LayerFxChain {
    /// Clears the lines bit by bit; runs for every frame in which the delay is off.
    pub(super) fn rest_delay(&mut self) {
        if std::mem::take(&mut self.delay_tap.used) {
            self.delay_tap.dirty = DELAY_LINE_LEN;
            self.delay_tap.left = 0.0;
        }
        self.clear_delay(CLEAR_STEP);
    }

    fn clear_delay(&mut self, samples: usize) {
        let end = self.delay_tap.dirty;
        let start = end.saturating_sub(samples);
        self.delay_buf_l[start..end].fill(0.0);
        self.delay_buf_r[start..end].fill(0.0);
        self.delay_tap.dirty = start;
    }

    /// Marks the delay as running. The first frame clears what [`Self::rest_delay`] left over, and
    /// an empty line has nothing to fade: the digital echo time starts at `target`.
    pub(super) fn wake_delay(&mut self, target: f32) {
        if !self.delay_tap.used {
            self.delay_tap.used = true;
            self.clear_delay(DELAY_LINE_LEN);
            if !self.delay_analog {
                self.delay_smoothed_samples = target;
            }
        }
    }

    /// Moves the digital echo time to `target`. During a fade a new target waits for its end.
    pub(super) fn retarget_delay(&mut self, target: f32) {
        if self.delay_tap.left <= 0.0 && target != self.delay_smoothed_samples {
            self.delay_tap.from = self.delay_smoothed_samples;
            self.delay_tap.left = 1.0;
            self.delay_smoothed_samples = target;
        }
    }

    /// The echo of both lines, `delay` samples back.
    pub(super) fn read_delay(&mut self, delay: f32, inv_fs: f32) -> [f32; 2] {
        let at = self.delay_write_idx;
        let (l, r) = (&self.delay_buf_l, &self.delay_buf_r);
        let read = |d: f32| [l, r].map(|b| read_ring_interpolated(b, at, d));
        let new = read(delay);
        if self.delay_tap.left <= 0.0 {
            return new;
        }
        let old = read(self.delay_tap.from.clamp(1.0, (DELAY_LINE_LEN - 4) as f32));
        let k = self.delay_tap.left;
        self.delay_tap.left = k - inv_fs / FADE_S;
        std::array::from_fn(|c| new[c] + k * (old[c] - new[c]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_ends_on_the_new_time_and_then_takes_the_next_target() {
        let mut fx = LayerFxChain::new(48_000.0);
        let inv_fs = 1.0 / 48_000.0;
        fx.retarget_delay(1000.0);
        fx.read_delay(1000.0, inv_fs);
        fx.retarget_delay(2000.0);
        assert_eq!(fx.delay_smoothed_samples, 1000.0, "waits for the fade");
        for _ in 0..2200 {
            fx.read_delay(1000.0, inv_fs);
        }
        fx.retarget_delay(2000.0);
        assert_eq!(fx.delay_smoothed_samples, 2000.0);
    }

    #[test]
    fn a_quick_off_and_on_still_clears_the_whole_line() {
        let mut fx = LayerFxChain::new(48_000.0);
        fx.wake_delay(500.0);
        assert_eq!(fx.delay_smoothed_samples, 500.0);
        fx.delay_buf_l.fill(1.0);
        fx.rest_delay();
        assert_eq!(fx.delay_tap.dirty, DELAY_LINE_LEN - CLEAR_STEP);
        fx.wake_delay(500.0);
        assert!(fx.delay_buf_l.iter().all(|x| *x == 0.0));
    }
}
