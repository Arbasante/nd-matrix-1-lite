//! FX FOCUS: which of the five effects chains the bay shows. The organ has one for both layers,
//! the piano channels share one, and each synth layer has its own.

use super::Effects;
use nord_gui::panel::ui_state::fx::ChainUi;

pub const CHAINS: usize = 5;
pub type Chains = [ChainUi; CHAINS];
/// Places in [`Chains`].
pub const ORGAN: usize = 0;
pub const PIANO: usize = 1;
pub const SYNTH: std::ops::Range<usize> = 2..5;
/// Slot of each chain in the edits of the engine (`nord_gui::audio::FxEdit`). Piano B (slot 2) is
/// silent here.
pub const SLOTS: [u8; CHAINS] = [0, 1, 3, 4, 5];
/// The buttons ORGAN, PIANO and SYNTH.
pub const BUTTONS: std::ops::RangeInclusive<usize> = 79..=81;

impl Effects {
    /// Name of the chain in the hand.
    pub fn focus_name(&self) -> &'static str {
        ["Organ", "Pianos", "Synth A", "Synth B", "Synth C"][self.focus]
    }

    pub(super) fn press_focus(&mut self, button: usize, second: bool) {
        match (button, second) {
            (79, true) => {
                let on = !self.chains.iter().any(|c| c.all_on);
                self.chains.iter_mut().for_each(|c| c.all_on = on);
            }
            (79, false) => self.focus = ORGAN,
            (80, _) => self.focus = PIANO,
            (_, true) => self.group ^= true,
            (_, false) if SYNTH.contains(&self.focus) => {
                self.focus = SYNTH.start + (self.focus - SYNTH.start + 1) % SYNTH.len();
            }
            (_, false) => self.focus = SYNTH.start,
        }
    }

    pub(super) fn focus_tip(&self, button: usize) -> Option<String> {
        let second = "\nRight click or Shift + click: ";
        Some(match button {
            79 => {
                format!("Show the effects of the organ{second}all effects of every sound off or on")
            }
            80 => "Show the effects of the pianos (channels with FX on)".to_string(),
            81 => {
                let now = if self.group { "on" } else { "off" };
                format!(
                    "Show the effects of the synth, again for the next layer{second}same effects for all three layers ({now})"
                )
            }
            _ => return None,
        })
    }

    /// `None` when `led` is not a light of the focus buttons.
    pub(super) fn focus_led(&self, led: usize) -> Option<bool> {
        let synth = |n: usize| self.focus == n || (self.group && SYNTH.contains(&self.focus));
        Some(match led {
            143 => self.focus == ORGAN,
            144 => self.focus == PIANO,
            // Piano B has no place of its own here.
            145 => self.focus == PIANO,
            146..=148 => synth(SYNTH.start + led - 146),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nord_gui::audio::AudioHandle;

    #[test]
    fn the_focus_buttons_reach_every_chain_and_group_links_the_synth() {
        let (audio, _rx) = AudioHandle::new();
        let mut fx = Effects::new(Chains::default(), crate::plate::effect_controls(), &audio);
        assert_eq!(fx.focus, PIANO);
        let mut seen = vec![];
        for button in [79, 81, 81, 81, 80] {
            fx.press_focus(button, false);
            seen.push(fx.focus);
            let lit = (143..=148)
                .filter(|n| fx.focus_led(*n) == Some(true))
                .count();
            assert_eq!(lit, if button == 80 { 2 } else { 1 });
            assert!(fx.focus_tip(button).is_some());
        }
        assert_eq!(seen, [0, 2, 3, 4, 1]);
        fx.press_focus(81, false);
        fx.press_focus(81, true);
        let before = fx.chains.clone();
        fx.chain_mut().feedback = 0.77;
        fx.link(&before);
        let got: Vec<bool> = fx.chains.iter().map(|c| c.feedback == 0.77).collect();
        assert_eq!(got, [false, false, true, true, true]);
        fx.press_focus(79, true);
        assert!(fx.chains.iter().all(|c| !c.all_on));
        fx.press_focus(79, true);
        assert!(fx.chains.iter().all(|c| c.all_on));
    }
}
