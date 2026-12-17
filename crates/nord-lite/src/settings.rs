//! Settings of the Lite app, kept apart from the full application's `config.json`.

use crate::preset::Choice;
use crate::sections::Saved;
use crate::strip::Strip;
use nord_gui::audio::midi_ports::MidiChoice;
use nord_gui::audio::output::OutputSetup;
use nord_gui::panel::ui_state::fx::ChainUi;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// File next to the shared `config.json`.
const FILE: &str = "lite.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedChannel {
    #[serde(default)]
    pub strip: Strip,
    /// The piano or preset the channel had when the app was closed.
    #[serde(default)]
    pub piano: Option<Choice>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Folders and backups with pianos, opened again at start.
    #[serde(default)]
    pub sources: Vec<PathBuf>,
    /// The one source of files written before D311.
    #[serde(default, skip_serializing)]
    pub source: Option<PathBuf>,
    /// The mixer channels, first to last.
    #[serde(default)]
    pub channels: Vec<SavedChannel>,
    /// The bank the channels belong to (D325).
    #[serde(default)]
    pub bank: usize,
    /// The Layer Effects the channels share.
    #[serde(default)]
    pub effects: ChainUi,
    /// Place of the RELEASE knob, `0..=1`.
    #[serde(default)]
    pub release: f32,
    /// A preset leaves the effects bay as it is.
    #[serde(default)]
    pub keep_effects: bool,
    /// The pianos play as on the hardware instead of in high fidelity.
    #[serde(default)]
    pub classic: bool,
    /// Organ, synth, split and their effects.
    #[serde(default)]
    pub sections: Saved,
    #[serde(default)]
    pub audio: OutputSetup,
    #[serde(default)]
    pub midi: MidiChoice,
}

/// `<config dir>/ns4/lite.json`, `None` without a config directory.
pub fn default_path() -> Option<PathBuf> {
    nord_core::user_config::default_config_path().map(|p| p.with_file_name(FILE))
}

/// The saved settings; defaults when the file is missing or damaged.
pub fn load(path: &Path) -> Settings {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(path: &Path, settings: &Settings) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::TempDir;
    use crate::npno_file::NpnoLocation;

    #[test]
    fn settings_survive_a_restart_and_damage_means_defaults() {
        let dir = TempDir::new("settings");
        let path = dir.path().join("new").join(FILE);
        assert_eq!(load(&path), Settings::default());
        let s = Settings {
            effects: ChainUi {
                delay_on: true,
                tempo_ms: 500.0,
                ..ChainUi::default()
            },
            sections: Saved {
                tab: crate::tabs::Tab::Organ,
                organ: crate::organ::OrganState {
                    on: true,
                    live_bars: [8, 0, 8, 0, 0, 0, 0, 0, 1],
                    ..Default::default()
                },
                ..Saved::default()
            },
            release: 0.25,
            classic: true,
            keep_effects: true,
            audio: OutputSetup {
                frames: Some(256),
                ..OutputSetup::default()
            },
            midi: MidiChoice::Port("Keys".into()),
            sources: vec![PathBuf::from("pianos")],
            source: None,
            bank: 3,
            channels: vec![SavedChannel {
                strip: Strip::default(),
                piano: Some(Choice {
                    preset: None,
                    title: "Grand".into(),
                    location: NpnoLocation {
                        path: "pianos/g.npno".into(),
                        offset: 5,
                        len: 9,
                    },
                }),
            }],
        };
        save(&path, &s).expect("save");
        assert_eq!(load(&path), s);
        std::fs::write(&path, r#"{"source": "old"}"#).expect("write");
        let old = load(&path);
        assert!(old.channels.is_empty(), "a file from before the mixer");
        assert_eq!(old.source, Some(PathBuf::from("old")));
        std::fs::write(&path, "{broken").expect("write");
        assert_eq!(load(&path), Settings::default());
    }

    #[test]
    fn the_file_is_not_the_full_applications() {
        if let Some(p) = default_path() {
            assert_ne!(Some(p), nord_core::user_config::default_config_path());
        }
    }
}
