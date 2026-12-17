//! Keeps the output under full scale without cutting the tops off the wave (D312).
//!
//! The master bus clamps at 1.0: a loud chord on several pianos turns into square tops, which is
//! harsh. The guard looks 1 ms ahead and turns the level down just before a peak that would not
//! fit, then back up slowly. Below full scale it only delays: the samples come out bit-identical.

/// Frames it looks ahead (1 ms at 48 kHz); the delay is one less. ASSUMED: long enough for a change of level without an
/// audible edge, short against the latency of a sound card buffer.
const AHEAD: usize = 48;
/// Largest output. ASSUMED: -0.2 dB, room for the filter of the converter.
const CEILING: f32 = 0.98;
/// Time to come back up. ASSUMED: slower than the waves of the lowest keys, so it does not
/// follow them, and quick enough that one accent does not quieten the next phrase.
const RELEASE_S: f32 = 0.25;

/// Stereo peak guard. Both sides get the same gain, so the picture does not move.
#[derive(Debug, Clone, Copy)]
pub struct PeakGuard {
    wait: [[f32; 2]; AHEAD],
    /// Gain each waiting frame needs, and the gains to average.
    need: [f32; AHEAD],
    held: [f32; AHEAD],
    at: usize,
    gain: f32,
    release: f32,
    /// Frames until the state is at rest again.
    busy: usize,
}

impl PeakGuard {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            wait: [[0.0; 2]; AHEAD],
            need: [1.0; AHEAD],
            held: [1.0; AHEAD],
            at: 0,
            gain: 1.0,
            release: 1.0 - (-1.0 / (RELEASE_S * sample_rate)).exp(),
            busy: 0,
        }
    }

    pub fn process_frame(&mut self, frame: [f32; 2]) -> [f32; 2] {
        let peak = frame[0].abs().max(frame[1].abs());
        let need = if peak > CEILING { CEILING / peak } else { 1.0 };
        self.wait[self.at] = frame;
        self.need[self.at] = need;
        if need < 1.0 {
            self.busy = AHEAD;
        }
        let next = (self.at + 1) % AHEAD;
        let out = self.wait[next];
        if self.busy == 0 {
            self.held[self.at] = 1.0;
            self.at = next;
            return out;
        }
        // The least gain any waiting frame needs, then slowly back.
        let least = self.need.iter().fold(1.0f32, |m, x| m.min(*x));
        let back = self.gain + self.release * (1.0 - self.gain);
        self.gain = least.min(back);
        if self.gain > 0.99999 {
            self.gain = 1.0;
            self.busy -= 1;
        }
        self.held[self.at] = self.gain;
        self.at = next;
        // The mean of the last gains changes gradually and is never above what `out` needs.
        let g = self.held.iter().sum::<f32>() / AHEAD as f32;
        out.map(|x| (x * g).clamp(-CEILING, CEILING))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;
    const LATE: usize = AHEAD - 1;

    fn run(input: impl Iterator<Item = f32>) -> Vec<f32> {
        let mut g = PeakGuard::new(FS);
        input.map(|x| g.process_frame([x, -x])[0]).collect()
    }

    fn tone(level: f32) -> impl Iterator<Item = f32> {
        (0..24_000).map(move |n| (n as f32 * 0.02).sin() * level)
    }

    #[test]
    fn what_fits_comes_out_bit_identical() {
        let out = run(tone(0.97));
        assert!(tone(0.97).zip(&out[LATE..]).all(|(x, y)| x == *y));
    }

    #[test]
    fn loud_waves_fit_and_keep_their_shape() {
        let out = run(tone(2.0));
        assert!(out.iter().all(|x| x.abs() <= CEILING));
        // After the first waves the gain is steady: a scaled sine, not a clipped one.
        let pairs = || tone(2.0).zip(&out[LATE..]).skip(12_000);
        let (xy, xx) = pairs().fold((0.0f64, 0.0f64), |(a, b), (x, y)| {
            (a + f64::from(x * y), b + f64::from(x * x))
        });
        let g = (xy / xx) as f32;
        assert!(g > 0.45 && g < 0.55, "{g}");
        let worst = pairs().fold(0.0f32, |m, (x, y)| m.max((y - g * x).abs()));
        assert!(worst < 0.02, "distortion {worst}");
    }

    #[test]
    fn it_lets_go_after_an_accent() {
        let input = tone(2.0)
            .take(4800)
            .chain(tone(0.3))
            .chain(tone(0.3))
            .chain(tone(0.3));
        let out = run(input);
        let from = 4800 + 48_000;
        let quiet = out[from + LATE..].iter().zip(tone(0.3));
        assert!(quiet.into_iter().all(|(y, x)| (y - x).abs() < 0.01));
    }
}
