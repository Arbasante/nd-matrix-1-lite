//! The Master Clock (D314): the tempo that arpeggiators, LFOs and delays on MST CLK follow.

use serde::{Deserialize, Serialize};

/// Slowest and fastest tempo. ASSUMED: the range the manual gives for MST CLK (30 to 300 BPM).
pub const RANGE: (f32, f32) = (30.0, 300.0);
/// Longest pause between two taps in seconds: the slowest tempo. ASSUMED: follows from `RANGE`.
const PAUSE: f64 = 2.0;
/// Taps the tempo is averaged over. ASSUMED: two bars of quavers at most.
const TAPS: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tempo {
    pub bpm: f32,
    #[serde(skip)]
    taps: Vec<f64>,
}

impl Default for Tempo {
    fn default() -> Self {
        Self::new(120.0)
    }
}

impl Tempo {
    pub fn new(bpm: f32) -> Self {
        let bpm = if bpm.is_finite() { bpm } else { 120.0 };
        Self {
            bpm: bpm.clamp(RANGE.0, RANGE.1),
            taps: Vec::new(),
        }
    }

    /// Changes the tempo by `steps` whole beats.
    pub fn turn(&mut self, steps: f32) {
        *self = Self::new(self.bpm.round() + steps);
    }

    /// A tap at `now` seconds; from the second one on it sets the tempo.
    pub fn tap(&mut self, now: f64) {
        if self.taps.last().is_some_and(|last| now - last > PAUSE) {
            self.taps.clear();
        }
        self.taps.push(now);
        if self.taps.len() > TAPS {
            self.taps.remove(0);
        }
        let beats = self.taps.len() - 1;
        let time = now - self.taps[0];
        if beats > 0 && time > 0.0 {
            let bpm = (60.0 * beats as f64 / time) as f32;
            self.bpm = bpm.round().clamp(RANGE.0, RANGE.1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_set_the_tempo_and_a_pause_starts_over() {
        let mut t = Tempo::default();
        t.tap(1.0);
        assert_eq!(t.bpm, 120.0);
        (1..12).for_each(|n| t.tap(1.0 + 0.6 * f64::from(n)));
        assert_eq!(t.bpm, 100.0);
        t.tap(50.0);
        t.tap(50.5);
        assert_eq!(t.bpm, 120.0);
        t.turn(-3.0);
        assert_eq!(t.bpm, 117.0);
        t.turn(900.0);
        assert_eq!((t.bpm, Tempo::new(f32::NAN).bpm), (300.0, 120.0));
    }
}
