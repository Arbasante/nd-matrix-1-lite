//! ND Matrix 1 Lite as an instrument of a DAW (VST3 and CLAP): the panel, the sounds and the banks of
//! the program, with the sound and the notes of the host.
//!
//! - `editor.rs`: the window.
//! - `shared.rs`: the app behind it, which also works while the window is closed.
//! - `project.rs`: what the project file of the host keeps.
//! - `midi.rs`: notes and controllers.

// The macros of `nih_plug` end an expression with a semicolon.
#![allow(
    unknown_lints,
    semicolon_in_expressions_from_macros,
    semicolon_in_expressions_from_non_local_macros
)]

mod editor;
mod midi;
mod project;
mod shared;
#[cfg(test)]
mod tests;

use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use nord_core::midi::{cc, MidiEvent};
use nord_gui::audio::hosted::HostedAudio;
use project::Project;
use shared::Shared;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Longest wait of a bounce for the sounds. ASSUMED: eight large pianos from a slow disk take less; a
/// sound whose file is gone must not stop the host for ever.
const BOUNCE_WAIT: Duration = Duration::from_secs(90);

#[derive(Params)]
struct LiteParams {
    #[persist = "window"]
    window: Arc<EguiState>,
    #[persist = "settings"]
    project: Project,
}

pub struct LitePlugin {
    params: Arc<LiteParams>,
    host: HostedAudio,
    shared: Arc<Shared>,
    /// The host does not play in real time (a bounce), and how long it may still wait for sounds.
    offline: bool,
    patience: Duration,
}

impl Default for LitePlugin {
    fn default() -> Self {
        Self::with_program(nord_lite::settings::default_path())
    }
}

impl LitePlugin {
    /// `program`: the settings file of the program, for its library and its banks.
    fn with_program(program: Option<PathBuf>) -> Self {
        let host = HostedAudio::new();
        let params = Arc::new(LiteParams {
            window: editor::start_size(),
            project: Project::default(),
        });
        let shared = Shared::new(&host, params.project.clone(), program);
        Self {
            params,
            host,
            shared,
            offline: false,
            patience: BOUNCE_WAIT,
        }
    }

    /// Lights the keys on the panel.
    fn light(&self, event: &MidiEvent) {
        let (note, down) = match event {
            MidiEvent::NoteOn { note, .. } => (*note, true),
            MidiEvent::NoteOff { note, .. } => (*note, false),
            _ => return,
        };
        if let Some(key) = self.shared.keys.get(usize::from(note)) {
            key.store(down, Ordering::Relaxed);
        }
    }

    fn drain(&mut self) {
        if self.host.drain() {
            self.shared.report_loss();
        }
    }

    /// What the window sent goes to the engine. A bounce waits for its sounds, a live host never.
    fn catch_up(&mut self) {
        self.drain();
        if !self.offline {
            return;
        }
        while !self.shared.loaded() && !self.patience.is_zero() {
            let start = Instant::now();
            std::thread::sleep(Duration::from_millis(2));
            self.drain();
            self.patience = self.patience.saturating_sub(start.elapsed());
        }
        // The last sound may have come after the last look.
        self.drain();
    }
}

/// Once in the host: the threads may outlive the last instance, so the library stays loaded, and the
/// engine gets the saved files of the program.
fn prepare() {
    // Elsewhere `build.rs` keeps the library loaded, and setting a variable of the environment, which
    // the second call does, is not safe next to the threads of a host.
    #[cfg(windows)]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            nih_plug_egui::module_pin::pin_plugin_modules();
            nord_core::user_config::apply_saved_default();
        });
    }
}

impl Plugin for LitePlugin {
    const NAME: &'static str = nord_lite::app::TITLE;
    const VENDOR: &'static str = "ND Matrix Contributors";
    const URL: &'static str = env!("CARGO_PKG_REPOSITORY");
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.window.clone(), self.shared.clone())
    }

    fn initialize(
        &mut self,
        _: &AudioIOLayout,
        config: &BufferConfig,
        _: &mut impl InitContext<Self>,
    ) -> bool {
        prepare();
        self.offline = config.process_mode != ProcessMode::Realtime;
        self.patience = BOUNCE_WAIT;
        let engine = self.host.output().snapshot().generation;
        if !self.host.start(config.sample_rate.round() as u32) {
            return false;
        }
        if self.params.project.incoming() || self.host.output().snapshot().generation != engine {
            self.shared.expect_sounds();
        }
        self.shared.run();
        true
    }

    fn reset(&mut self) {
        for key in self.shared.keys.iter() {
            key.store(false, Ordering::Relaxed);
        }
        for controller in [cc::ALL_SOUND_OFF, cc::ALL_NOTES_OFF] {
            self.host.midi(MidiEvent::ControlChange {
                channel: 0,
                controller,
                value: 0,
            });
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.catch_up();
        let frames = buffer.samples();
        let [left, right, ..] = buffer.as_slice() else {
            return ProcessStatus::Error("stereo output needed");
        };
        let mut next = context.next_event();
        let mut at = 0;
        loop {
            while let Some(event) = next.filter(|e| e.timing() as usize <= at) {
                if let Some(event) = midi::event(&event) {
                    self.light(&event);
                    self.host.midi(event);
                }
                next = context.next_event();
            }
            if at >= frames {
                break;
            }
            let end = next.map_or(frames, |e| (e.timing() as usize).min(frames));
            self.host.render(&mut left[at..end], &mut right[at..end]);
            at = end;
        }
        self.host.publish();
        // Reverbs and long notes sound on.
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for LitePlugin {
    const CLAP_ID: &'static str = "org.ndmatrix.nd-matrix-1-lite";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Eight piano channels in eight banks, organ, synth and effects");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Sampler,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for LitePlugin {
    const VST3_CLASS_ID: [u8; 16] = *b"NDMatrix1LiteVst";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Instrument,
        Vst3SubCategory::Sampler,
        Vst3SubCategory::Stereo,
    ];
}

nih_export_clap!(LitePlugin);
nih_export_vst3!(LitePlugin);
