//! ND Matrix 1 Lite (D306, D308): the engine, audio and MIDI stack of the full application behind a
//! panel with a LIVE mixer (eight channels in eight banks, and the organ) beside four tabs: Layer Effects,
//! Piano, Organ and Synth (D314, D316).

// Without its own window (the plugin) what only a window needs is not called.
#![cfg_attr(not(feature = "window"), allow(dead_code))]

pub mod about;
pub mod app;
pub mod audio_check;
pub mod banks;
pub mod bar;
pub mod bay;
pub mod bench;
pub mod cache;
pub mod catalog;
pub mod cli;
pub mod decode;
pub mod effects;
pub mod groups;
pub mod layout;
pub mod library;
pub mod loader;
pub mod memory;
pub mod mixer;
pub mod npno_file;
pub mod organ;
pub mod patch_loader;
pub mod patches;
pub mod piano;
pub mod plate;
pub mod preset;
pub mod preset_fx;
pub mod programs;
pub mod pulse;
pub mod rack;
pub mod release;
pub mod sections;
pub mod settings;
pub mod setup;
pub mod sfz_size;
pub mod signal;
pub mod slots;
pub mod sources;
pub mod split;
pub mod strip;
pub mod strips;
pub mod synth;
pub mod tabs;
pub mod tempo;

#[cfg(test)]
mod bank_tests;
#[cfg(test)]
mod controls_tests;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod sample_channel_tests;
pub mod sample_piano;
#[cfg(test)]
mod sfz_channel_tests;
#[cfg(test)]
mod stereo_tests;
