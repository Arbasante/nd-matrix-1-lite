//! Finds the voice cap the machine can carry, from the time each audio block took.
//!
//! Measurements: `docs/research/linux-release-profile.md`, "Voice limit under load". A block that
//! uses more than [`HIGH`] of its time cuts the cap an eighth under the voices that sounded, unless
//! they were already well under the cap (then the voices were not what made it late); blocks under
//! [`LOW`] give voices back, a few at a time, until the cap is well above what plays and goes away.
//! A piano that fits keeps every voice and renders bit for bit as without the governor. The audio
//! thread calls [`VoiceGovernor::update`] after each block and passes the result to
//! [`super::PianoRack::set_voice_cap`]. Plain arithmetic: no allocation, lock or system call.

/// Share of the block's time above which voices are cut. ASSUMED: 85 % leaves the rest for the
/// scheduler's jitter and the end of the callback; the meter's `late` count shows if it is enough.
pub const HIGH: f32 = 0.85;
/// Share under which voices come back. ASSUMED: far enough under [`HIGH`] that the cap does not
/// swing between the two.
pub const LOW: f32 = 0.65;
/// Fewest voices the cap leaves. ASSUMED: two pianos with a pedalled chord each; a block that is
/// late with fewer voices is late for another reason (a sound being loaded, the system).
pub const MIN_CAP: usize = 32;
/// Time after a cut before the next one, while the faded voices end. ASSUMED: the 37 ms of a fade
/// (`piano/voice_shed.rs`) and some.
const HOLD_S: f32 = 0.05;
/// Time of quiet blocks per step back up, and the voices of one step. EMPIRICAL: 40 voices a
/// second; with 16 a second the cap sank to 71 voices on the two-piano run of
/// `docs/research/linux-release-profile.md`, with 40 it stays near what the machine carries.
const RAISE_S: f32 = 0.1;
const RAISE_STEP: usize = 4;
/// Room above the voices that sound at which the cap is dropped. ASSUMED: half a piano's voices.
const FREE_ROOM: usize = 32;

/// State of the governor of one audio stream.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VoiceGovernor {
    cap: Option<usize>,
    /// Seconds until a cut may follow the last one.
    hold: f32,
    /// Seconds of quiet blocks since the last step up.
    calm: f32,
}

impl VoiceGovernor {
    pub const fn new() -> Self {
        Self {
            cap: None,
            hold: 0.0,
            calm: 0.0,
        }
    }

    /// The cap now; `None` keeps every voice.
    pub fn cap(&self) -> Option<usize> {
        self.cap
    }

    /// After a block of `seconds` that took `load` of its time (1.0 = all of it) with `voices`
    /// kept, returns the cap for the next blocks.
    pub fn update(&mut self, load: f32, voices: usize, seconds: f32) -> Option<usize> {
        self.hold = (self.hold - seconds).max(0.0);
        if load > HIGH {
            self.calm = 0.0;
            // Voices an eighth or more under the cap did not make this block late.
            let near = self.cap.is_none_or(|c| voices + c / 8 >= c);
            if self.hold == 0.0 && near {
                let cut = voices.saturating_sub((voices / 8).max(1)).max(MIN_CAP);
                if self.cap.is_none_or(|c| cut < c) {
                    self.cap = Some(cut);
                    self.hold = HOLD_S;
                }
            }
        } else if load < LOW {
            self.calm += seconds;
            if let Some(c) = self.cap.filter(|_| self.calm >= RAISE_S) {
                self.calm = 0.0;
                let up = c + RAISE_STEP;
                self.cap = (up < voices + FREE_ROOM).then_some(up);
            }
        } else {
            self.calm = 0.0;
        }
        self.cap
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: f32 = 128.0 / 48_000.0;

    #[test]
    fn a_machine_that_keeps_up_never_gets_a_cap() {
        let mut g = VoiceGovernor::new();
        for i in 0..10_000 {
            assert_eq!(g.update(0.3 + 0.5 * (i % 7) as f32 / 7.0, 150, BLOCK), None);
        }
    }

    #[test]
    fn an_overload_cuts_an_eighth_then_waits_for_the_fades() {
        let mut g = VoiceGovernor::new();
        assert_eq!(g.update(1.1, 192, BLOCK), Some(168));
        // The next late blocks fall inside the hold: no second cut yet.
        assert_eq!(g.update(1.1, 190, BLOCK), Some(168));
        let mut cap = None;
        for _ in 0..(HOLD_S / BLOCK) as usize + 1 {
            cap = g.update(1.1, 170, BLOCK);
        }
        assert_eq!(cap, Some(149), "an eighth under the 170 that sounded");
    }

    #[test]
    fn the_cap_never_goes_under_the_floor() {
        let mut g = VoiceGovernor::new();
        for voices in (20..=200).rev() {
            for _ in 0..30 {
                g.update(2.0, voices, BLOCK);
            }
        }
        assert_eq!(g.cap(), Some(MIN_CAP));
        let mut few = VoiceGovernor::new();
        assert_eq!(
            few.update(2.0, 10, BLOCK),
            Some(MIN_CAP),
            "few voices, no voice cut"
        );
    }

    #[test]
    fn a_late_block_well_under_the_cap_cuts_nothing() {
        let mut g = VoiceGovernor::new();
        assert_eq!(g.update(1.2, 160, BLOCK), Some(140));
        let steps = (2.0 * HOLD_S / BLOCK) as usize;
        for _ in 0..steps {
            g.update(0.8, 100, BLOCK);
        }
        assert_eq!(
            g.update(1.2, 100, BLOCK),
            Some(140),
            "a stall, not the voices"
        );
        assert_eq!(g.update(1.2, 130, BLOCK), Some(114), "near the cap: cut");
    }

    #[test]
    fn quiet_blocks_give_voices_back_and_then_drop_the_cap() {
        let mut g = VoiceGovernor::new();
        g.update(1.0, 160, BLOCK);
        assert_eq!(g.cap(), Some(140));
        let steps = |s: f32| (s / BLOCK).ceil() as usize;
        for _ in 0..steps(RAISE_S) {
            g.update(0.5, 140, BLOCK);
        }
        assert_eq!(g.cap(), Some(144));
        // Between the two marks the cap holds.
        for _ in 0..steps(10.0) {
            g.update(0.75, 140, BLOCK);
        }
        assert_eq!(g.cap(), Some(144));
        for _ in 0..steps(10.0) {
            g.update(0.5, 140, BLOCK);
        }
        assert_eq!(g.cap(), None, "well above what plays: no cap");
    }
}
