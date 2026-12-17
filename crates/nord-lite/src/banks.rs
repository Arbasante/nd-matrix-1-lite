//! Banks of the LIVE channels (D325): eight setups of the eight channels, each with its sounds,
//! strips and the synth with its edits. The buttons under the channels switch between them; SAVE
//! writes the bank in the hand to `lite_banks.json`, next to `lite.json`. Sound files of the library
//! are only read, never written.
//!
//! A bank that was switched away from keeps its changes until the app closes; only SAVE keeps them
//! for good. The bank in the hand also lives on in `lite.json` like the channels always did.

use crate::effects::focus;
use crate::effects::Effects;
use crate::loader::CHANNELS;
use crate::sections::Sections;
use crate::settings::SavedChannel;
use crate::slots::Slots;
use crate::synth::{SynthState, LAYERS};
use nord_gui::panel::ui_state::fx::ChainUi;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Number of banks, one button under each channel. ASSUMED: the user asked for 8 x 8 (D325).
pub const BANKS: usize = 8;
/// File next to `lite.json`.
const FILE: &str = "lite_banks.json";

/// One setup of the channels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bank {
    /// The eight channels, first to last.
    pub channels: Vec<SavedChannel>,
    /// The channel that holds the synth.
    pub synth_at: Option<usize>,
    /// The synth with its edits; `None` without one.
    pub synth: Option<SynthState>,
    pub synth_effects: Option<[ChainUi; LAYERS]>,
}

impl Default for Bank {
    /// Eight empty channels with their strips at home, no synth.
    fn default() -> Self {
        Self {
            channels: vec![SavedChannel::default(); CHANNELS],
            synth_at: None,
            synth: None,
            synth_effects: None,
        }
    }
}

impl Bank {
    /// What the channels and the synth hold now.
    pub fn of(slots: &Slots, sections: &Sections, effects: &Effects) -> Self {
        let synth = sections.synth_present();
        let [_, _, a, b, c] = effects.chains.clone();
        Self {
            channels: slots.save(),
            synth_at: sections.synth_at.filter(|_| synth),
            synth: synth.then(|| sections.synth.state.clone()),
            synth_effects: synth.then_some([a, b, c]),
        }
    }

    /// Exactly [`CHANNELS`] channels, whatever the file had.
    fn fitted(mut self) -> Self {
        self.channels.resize(CHANNELS, SavedChannel::default());
        self
    }

    /// The channels and the synth take this bank: changed pianos load, the others stay.
    pub fn apply(
        &self,
        slots: &mut Slots,
        sections: &mut Sections,
        effects: &mut Effects,
        audio: &nord_gui::audio::AudioHandle,
    ) {
        for (i, c) in self.channels.iter().enumerate().take(CHANNELS) {
            slots.put(i, c.clone(), audio);
        }
        let chains = self.synth_effects.clone();
        match &self.synth {
            Some(state) => {
                sections.set_synth(state.clone(), audio);
                if let Some(chains) = chains {
                    for (n, chain) in focus::SYNTH.zip(chains) {
                        effects.set(n, chain, audio);
                    }
                }
                sections.synth_at = self.synth_at;
            }
            None => sections.empty(crate::patches::PatchKind::Synth, audio),
        }
    }
}

/// What the file holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct BankFile {
    banks: Vec<Bank>,
}

/// The eight banks: as saved, and as last played.
pub struct Banks {
    /// The bank in the hand.
    pub current: usize,
    saved: Vec<Bank>,
    working: Vec<Bank>,
    path: Option<PathBuf>,
    pub error: Option<String>,
}

/// The bank file next to the settings file `settings`.
pub fn beside(settings: &Path) -> PathBuf {
    settings.with_file_name(FILE)
}

/// `<config dir>/ns4/lite_banks.json`, `None` without a config directory.
pub fn default_path() -> Option<PathBuf> {
    crate::settings::default_path().map(|p| beside(&p))
}

/// The banks of the file, `None` when it is missing or damaged.
fn load(path: &Path) -> Option<Vec<Bank>> {
    let text = std::fs::read_to_string(path).ok()?;
    let file: BankFile = serde_json::from_str(&text).ok()?;
    let mut banks: Vec<Bank> = file.banks.into_iter().map(Bank::fitted).collect();
    banks.resize(BANKS, Bank::default());
    Some(banks)
}

impl Banks {
    /// The banks of the file at `path` (empty ones without it), with bank `current` in the hand.
    pub fn new(path: Option<PathBuf>, current: usize) -> Self {
        let saved = path
            .as_deref()
            .and_then(load)
            .unwrap_or_else(|| vec![Bank::default(); BANKS]);
        Self {
            current: current.min(BANKS - 1),
            working: saved.clone(),
            saved,
            path,
            error: None,
        }
    }

    /// Bank `i` differs from what SAVE wrote; `now` is what the bank in the hand holds.
    pub fn unsaved(&self, i: usize, now: &Bank) -> bool {
        let played = if i == self.current {
            now
        } else {
            &self.working[i]
        };
        *played != self.saved[i]
    }

    /// Bank `to` takes the hand; the one before keeps `now`. The bank to play, `None` when `to` is
    /// already in the hand.
    pub fn switch(&mut self, to: usize, now: Bank) -> Option<Bank> {
        if to == self.current || to >= BANKS {
            return None;
        }
        self.working[self.current] = now;
        self.current = to;
        Some(self.working[to].clone())
    }

    /// SAVE: the bank in the hand is `now` from here on, also in the file.
    pub fn save(&mut self, now: Bank) {
        // The program and every plugin share the file: what another one saved since stays.
        let file = self.path.as_deref().and_then(load).unwrap_or_default();
        for (i, bank) in file.into_iter().enumerate().take(BANKS) {
            if i != self.current {
                if self.working[i] == self.saved[i] {
                    self.working[i] = bank.clone();
                }
                self.saved[i] = bank;
            }
        }
        self.saved[self.current] = now.clone();
        self.working[self.current] = now;
        self.error = self
            .path
            .as_deref()
            .and_then(|p| write(p, &self.saved).err());
    }
}

fn write(path: &Path, banks: &[Bank]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let file = BankFile {
        banks: banks.to_vec(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::TempDir;
    use crate::strip::Strip;

    fn with_level(level: f32) -> Bank {
        let mut b = Bank::default();
        b.channels[3].strip = Strip {
            level,
            ..Strip::default()
        };
        b
    }

    #[test]
    fn two_instances_keep_each_others_banks() {
        let dir = TempDir::new("banks-shared");
        let path = dir.path().join(FILE);
        let mut program = Banks::new(Some(path.clone()), 0);
        let mut plugin = Banks::new(Some(path.clone()), 1);
        program.save(with_level(0.25));
        plugin.save(with_level(0.5));
        let both = Banks::new(Some(path), 0);
        assert_eq!(both.saved[0], with_level(0.25));
        assert_eq!(both.saved[1], with_level(0.5));
        assert_eq!(
            plugin.working[0],
            with_level(0.25),
            "shown without a restart"
        );
    }

    #[test]
    fn a_switched_bank_keeps_its_changes_and_only_save_writes_the_file() {
        let dir = TempDir::new("banks");
        let path = dir.path().join("ns4").join(FILE);
        let mut banks = Banks::new(Some(path.clone()), 0);
        assert!(!banks.unsaved(0, &Bank::default()));
        let played = with_level(0.3);
        assert!(banks.unsaved(0, &played));
        let next = banks.switch(1, played.clone()).expect("bank 2");
        assert_eq!(next, Bank::default());
        assert!(banks.unsaved(0, &next), "bank 1 kept its change");
        assert!(
            banks.switch(1, next.clone()).is_none(),
            "already in the hand"
        );
        assert!(!path.exists(), "nothing written yet");
        let mine = with_level(0.7);
        banks.save(mine.clone());
        assert!(banks.error.is_none() && !banks.unsaved(1, &mine));
        // After a restart: the saved bank is there, the switched one is not.
        let again = Banks::new(Some(path.clone()), 1);
        assert_eq!(again.working[1], mine);
        assert_eq!(again.working[0], Bank::default());
        assert_eq!(again.saved.len(), BANKS);
        assert_eq!(Banks::new(None, 99).current, BANKS - 1);
    }

    #[test]
    fn a_damaged_or_short_file_gives_empty_banks_of_eight_channels() {
        let dir = TempDir::new("banks_bad");
        let path = dir.path().join(FILE);
        std::fs::write(&path, r#"{"banks": [{"channels": []}]}"#).expect("write");
        let banks = Banks::new(Some(path.clone()), 0);
        assert!(banks.saved.iter().all(|b| b.channels.len() == CHANNELS));
        std::fs::write(&path, "{broken").expect("write");
        assert_eq!(
            Banks::new(Some(path), 0).saved,
            vec![Bank::default(); BANKS]
        );
        if let Some(p) = default_path() {
            assert_eq!(p.file_name().and_then(|n| n.to_str()), Some(FILE));
        }
    }

    #[test]
    fn a_bank_brings_its_strips_and_its_synth_with_its_edits_or_none() {
        use crate::sections::Saved;
        use nord_core::render_opts::FirmwareOptions;
        let audio = nord_gui::audio::AudioHandle::new().0;
        let mut slots = Slots::new(FirmwareOptions::default());
        let mut sections = Sections::new(&Saved::default());
        let chains = Saved::default().chains(ChainUi::default());
        let mut effects = Effects::new(chains, crate::plate::effect_controls(), &audio);
        assert_eq!(Bank::of(&slots, &sections, &effects), Bank::default());
        let mut synth = SynthState {
            on: true,
            ..SynthState::default()
        };
        synth.sound.layer_a.level = 0.25;
        let dry = ChainUi {
            all_on: false,
            ..ChainUi::default()
        };
        let mut bank = with_level(0.4);
        bank.synth = Some(synth.clone());
        bank.synth_at = Some(6);
        bank.synth_effects = Some([dry.clone(), dry.clone(), dry]);
        bank.apply(&mut slots, &mut sections, &mut effects, &audio);
        assert_eq!(slots.slots[3].strip.level, 0.4);
        assert_eq!(sections.synth.state, synth);
        assert_eq!(sections.synth_at, Some(6));
        assert!(focus::SYNTH.clone().all(|n| !effects.chains[n].all_on));
        assert_eq!(Bank::of(&slots, &sections, &effects), bank, "as it came");
        Bank::default().apply(&mut slots, &mut sections, &mut effects, &audio);
        assert!(!sections.synth_present());
        assert_eq!(slots.slots[3].strip, Strip::default());
    }
}
