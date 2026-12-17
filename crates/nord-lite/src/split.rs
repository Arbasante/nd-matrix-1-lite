//! The keyboard split (D314): which part of the keyboard the organ, the pianos and each synth
//! layer play on.
//!
//! The instrument has four zones between three points, each of which can be off. The Lite panel
//! sets one point; a program can bring all three.

use crate::synth::ALL_ZONES;
use nord_core::cbin::GlobalProgramDecoded;
use nord_core::morph::CrossfadeWidth;
use nord_gui::audio::SplitCfg;
use serde::{Deserialize, Serialize};

/// The point between zones 2 and 3, which the button of the Lite panel uses.
const MIDDLE: usize = 1;
/// The points of a split turned on by the Lite panel.
pub const MIDDLE_ONLY: [bool; 3] = [false, true, false];
/// Keys a point can be moved to. ASSUMED: every key with room on both sides of an 88-key bed.
pub const KEYS: std::ops::RangeInclusive<u8> = 24..=105;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Split {
    pub on: bool,
    pub points: [bool; 3],
    pub notes: [u8; 3],
    pub fades: [CrossfadeWidth; 3],
    /// Zones the piano channels play on.
    pub piano: u8,
}

impl Default for Split {
    fn default() -> Self {
        Self {
            on: false,
            points: [false, true, false],
            notes: [48, 60, 84],
            fades: [CrossfadeWidth::Off; 3],
            piano: ALL_ZONES,
        }
    }
}

impl Split {
    pub fn of_program(g: &GlobalProgramDecoded) -> Self {
        Self {
            on: g.split_enabled && g.split_zone_enabled.contains(&true),
            points: g.split_zone_enabled,
            notes: g.split_points,
            fades: g.split_crossfades,
            piano: ALL_ZONES,
        }
    }

    pub fn config(&self) -> SplitCfg {
        SplitCfg {
            on: self.on,
            enabled: self.points,
            notes: self.notes,
            xfade: self.fades,
        }
    }

    /// The points in force.
    pub fn active(&self) -> [bool; 3] {
        self.points.map(|p| p && self.on)
    }

    /// Switches the split; with no point left from a program the middle one is used.
    pub fn toggle(&mut self) {
        self.on ^= true;
        if self.on && !self.points.contains(&true) {
            self.points[MIDDLE] = true;
        }
    }

    /// Turns the split on: a part of the keyboard is chosen, so it has to be in force (D317).
    /// `true` when it was off.
    pub fn ensure_on(&mut self) -> bool {
        let was_off = !self.on;
        if was_off {
            self.toggle();
        }
        was_off
    }

    /// The point the panel shows and moves: the middle one, or the first that is there.
    fn main(&self) -> usize {
        let first = self.points.iter().position(|p| *p);
        if self.points[MIDDLE] {
            MIDDLE
        } else {
            first.unwrap_or(MIDDLE)
        }
    }

    pub fn note(&self) -> u8 {
        self.notes[self.main()]
    }

    /// Moves the point shown by `steps` keys, not past its neighbours.
    pub fn shift(&mut self, steps: i32) {
        let n = self.main();
        let low = self.notes[..n].iter().zip(&self.points[..n]);
        let low = low.filter(|(_, on)| **on).map(|(k, _)| *k + 1).max();
        let high = self.notes[n + 1..].iter().zip(&self.points[n + 1..]);
        let high = high.filter(|(_, on)| **on).map(|(k, _)| *k - 1).min();
        let low = low.unwrap_or(*KEYS.start()).max(*KEYS.start());
        let high = high.unwrap_or(*KEYS.end()).min(*KEYS.end()).max(low);
        let to = i32::from(self.notes[n]) + steps;
        self.notes[n] = to.clamp(i32::from(low), i32::from(high)) as u8;
    }
}

/// `zones` with every zone joined to its neighbour across a point that is off, as the instrument
/// does it (`nord_core::engine::zone_leds_for`).
pub fn joined(zones: u8, active: [bool; 3]) -> u8 {
    let mut z = if zones & ALL_ZONES == 0 {
        ALL_ZONES
    } else {
        zones & ALL_ZONES
    };
    for _ in 0..3 {
        for (n, on) in active.into_iter().enumerate() {
            let pair = 0b11 << n;
            if !on && z & pair != 0 {
                z |= pair;
            }
        }
    }
    z
}

/// `zones` chosen while the split was off (as if only the middle point were on), put on the points
/// now in force: the left part stays the lowest zone, the right part the highest.
pub fn refit(zones: u8, active: [bool; 3]) -> u8 {
    match zones & ALL_ZONES {
        ALL_ZONES | 0 => ALL_ZONES,
        z if z & 1 != 0 => joined(1, active),
        z if z & 0b1000 != 0 => joined(0b1000, active),
        z => joined(z, active),
    }
}

/// The next choice of KB ZONE: the whole keyboard, then each part from the left.
pub fn next_zone(now: u8, up: bool, active: [bool; 3]) -> u8 {
    let mut all = vec![ALL_ZONES];
    all.extend((0..4).map(|n| joined(1 << n, active)));
    all.dedup();
    let now = joined(now, active);
    let at = all.iter().position(|z| *z == now).unwrap_or(0);
    let to = if up {
        (at + 1).min(all.len() - 1)
    } else {
        at.saturating_sub(1)
    };
    all[to]
}

/// Words for the part of the keyboard `zones` covers.
pub fn part(zones: u8, active: [bool; 3]) -> &'static str {
    match joined(zones, active) {
        ALL_ZONES => "ALL",
        z if z & 1 != 0 => "LEFT",
        z if z & 0b1000 != 0 => "RIGHT",
        _ => "MIDDLE",
    }
}

/// `C4` for 60.
pub fn note_name(note: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let octave = i32::from(note / 12) - 1;
    format!("{}{octave}", NAMES[usize::from(note % 12)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_point_makes_two_parts_and_three_make_four() {
        let one = [false, true, false];
        assert_eq!(joined(0b0001, one), 0b0011);
        assert_eq!(joined(0b1000, one), 0b1100);
        assert_eq!(joined(0b0100, [false; 3]), ALL_ZONES);
        assert_eq!(joined(0, one), ALL_ZONES, "never silent");
        let walk = |active| {
            let mut seen = vec![ALL_ZONES];
            for _ in 0..9 {
                seen.push(next_zone(seen[seen.len() - 1], true, active));
            }
            seen.dedup();
            seen
        };
        assert_eq!(walk(one), [ALL_ZONES, 0b0011, 0b1100]);
        assert_eq!(walk([true; 3]), [ALL_ZONES, 1, 2, 4, 8]);
        assert_eq!(next_zone(0b0011, false, one), ALL_ZONES);
        assert_eq!((part(1, one), part(8, one)), ("LEFT", "RIGHT"));
        assert_eq!((part(2, [true; 3]), part(15, one)), ("MIDDLE", "ALL"));
    }

    #[test]
    fn choosing_a_part_turns_the_split_on_and_keeps_left_and_right() {
        let mut s = Split::default();
        assert!(s.ensure_on() && s.on && !s.ensure_on());
        assert_eq!(s.active(), [false, true, false]);
        let all = [true; 3];
        assert_eq!((refit(0b0011, all), refit(0b1100, all)), (1, 8));
        assert_eq!(
            (refit(0, all), refit(ALL_ZONES, all)),
            (ALL_ZONES, ALL_ZONES)
        );
        assert_eq!(refit(0b0100, all), 0b0100);
    }

    #[test]
    fn the_point_moves_between_its_neighbours() {
        let mut s = Split::default();
        assert_eq!(note_name(s.note()), "C4");
        s.shift(-100);
        assert_eq!(s.note(), *KEYS.start());
        s.points = [true; 3];
        s.shift(100);
        assert_eq!(s.note(), 83);
        s.points = [false; 3];
        s.on = false;
        assert_eq!(s.active(), [false; 3]);
        s.toggle();
        assert_eq!(s.active(), [false, true, false]);
        assert!(s.config().on);
    }
}
