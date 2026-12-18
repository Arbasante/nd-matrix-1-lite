//! The Lite window: shared engine and panel renderer, Lite plate, LIVE mixer and tabs.

use crate::banks::{self, Bank, Banks};
use crate::cli::Cli;
use crate::effects::{focus, Effects};
use crate::loader::CHANNELS;
use crate::mixer::{BankView, Mixer};
use crate::patches::{PatchItem, PatchKind};
use crate::pulse::{self, Keys, Pulse};
use crate::sections::{ProgramPiano, Sections};
use crate::setup::Setup;
use crate::slots::{self, Slots};
use crate::sources::{Found, Sources};
use crate::tabs::{Hand, Tab, Tabs};
use crate::{bar, layout, plate, release, settings};
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::output::AudioOutput;
#[cfg(feature = "window")]
use nord_gui::audio::start_configurable;
use nord_gui::audio::{AudioCommand, AudioHandle};
use nord_gui::firmware_panel::{live::live_options, FirmwarePanelState};
use nord_gui::panel::{render_stage4_panel, Stage4PanelState};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub const TITLE: &str = "ND Matrix 1 Lite";
/// Meter level that shows as nothing (-60 dB of full scale).
const SILENT: f32 = 0.001;
/// Frames drawn before a `--screenshot` is taken, so fonts and windows have settled.
const SHOT_FRAMES: u32 = 12;
/// Wait between two writes of changed settings. ASSUMED: seldom enough for a fader in motion.
const SAVE_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

pub struct LiteApp {
    panel: Stage4PanelState,
    audio: AudioHandle,
    active_keys: Arc<Keys>,
    pulse: Pulse,
    sources: Sources,
    slots: Slots,
    mixer: Mixer,
    /// The piano channel in the hand, and the one of the last frame.
    channel: usize,
    shown_channel: usize,
    effects: Effects,
    sections: Sections,
    /// The eight banks of the channels (D325).
    banks: Banks,
    tabs: Tabs,
    setup: Setup,
    /// The ABOUT window is open.
    about: bool,
    output: AudioOutput,
    /// Number of the engine that has the settings (`OutputView::generation`).
    engine: u32,
    firmware: FirmwareOptions,
    /// Where the settings go (`None`: nowhere), what is there, and when it was last looked at.
    settings_path: Option<PathBuf>,
    saved: settings::Settings,
    saved_at: std::time::Instant,
    /// Titles asked for on the command line, loaded once the source is listed.
    wanted: Vec<String>,
    wanted_patches: Vec<String>,
    shot: Option<PathBuf>,
    quiet_frames: u32,
    /// The window was made as wide as the screen (D326).
    fitted: bool,
    /// A host (DAW) owns window, sound card and MIDI (`app_hosted.rs`).
    hosted: bool,
}

impl LiteApp {
    #[cfg(feature = "window")]
    pub fn new(cc: &eframe::CreationContext<'_>, cli: Cli, fw: FirmwareOptions) -> Self {
        let active_keys = pulse::keys();
        pulse::watch(cc.egui_ctx.clone(), Arc::downgrade(&active_keys));
        let path = settings::default_path();
        let saved = path.as_deref().map(settings::load).unwrap_or_default();
        let (audio, output) = start_configurable(Arc::clone(&active_keys), saved.audio, saved.midi);
        let mut app = Self::with_audio(&cc.egui_ctx, cli, fw, (audio, output), path);
        app.active_keys = active_keys;
        app
    }

    /// The app on an existing audio handle (tests pass one without a device).
    fn with_audio(
        ctx: &egui::Context,
        cli: Cli,
        fw: FirmwareOptions,
        audio: (AudioHandle, AudioOutput),
        settings_path: Option<PathBuf>,
    ) -> Self {
        Self::dress(ctx);
        let saved = settings_path.as_deref().map(settings::load);
        let banks = settings_path.as_deref().map(banks::beside);
        Self::with_settings(
            cli,
            fw,
            audio,
            saved.unwrap_or_default(),
            banks,
            settings_path,
        )
    }

    /// Gives the window `ctx` the style and the pictures of the panel.
    pub fn dress(ctx: &egui::Context) {
        // The shared dark style goes to the theme in force, whatever Windows prefers.
        ctx.set_theme(egui::Theme::Dark);
        nord_gui::style::setup_nord_visuals(ctx);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        if let Err(e) = plate::install(ctx) {
            eprintln!("[Lite] {e}; the full panel is shown");
        }
    }

    /// The app with the settings `saved`, which go to `settings_path` when they change; the banks
    /// are in the file `bank_file`.
    fn with_settings(
        cli: Cli,
        fw: FirmwareOptions,
        (audio, output): (AudioHandle, AudioOutput),
        saved: settings::Settings,
        bank_file: Option<PathBuf>,
        settings_path: Option<PathBuf>,
    ) -> Self {
        let mut panel = Stage4PanelState {
            use_baked_plate: true,
            host_pace: true,
            ..Default::default()
        };
        let fw = live_options(fw);
        let mut slots = Slots::new(fw);
        FirmwarePanelState::new(fw).push(&audio);
        slots::start_state(&mut panel, &audio);
        let mut sources = Sources::default();
        let chains = saved.sections.chains(saved.effects.clone());
        let effects = Effects::new(chains, plate::effect_controls(), &audio);
        let mut sections = Sections::new(&saved.sections);
        sections.resend(&effects, &audio);
        // The knob stands where the saved organ has it.
        panel.rotary_drive = sections.organ.state.sound.rotary_drive / 10.0;
        slots.restore(saved.channels.clone(), cli.pianos.is_empty());
        slots.release = saved.release.clamp(0.0, 1.0);
        slots.classic = saved.classic;
        slots.keep_effects = saved.keep_effects;
        let places = saved.sources.iter().chain(&saved.source);
        sources.restore(places.cloned().collect());
        if let Some(path) = cli.source {
            sources.open(path, None);
        }
        let mut mixer = Mixer::default();
        if cli.list {
            mixer.open_list(0);
        }
        Self {
            panel,
            audio,
            active_keys: pulse::keys(),
            pulse: Pulse::default(),
            sources,
            slots,
            channel: 0,
            shown_channel: 0,
            mixer,
            effects,
            banks: Banks::new(bank_file, saved.bank),
            tabs: Tabs::new(cli.tab.unwrap_or(saved.sections.tab)),
            sections,
            setup: Setup::new(cli.setup),
            about: false,
            output,
            engine: 0,
            firmware: fw,
            // A picture of the window leaves no trace.
            settings_path: settings_path.filter(|_| cli.screenshot.is_none()),
            saved,
            saved_at: std::time::Instant::now(),
            wanted: cli.pianos,
            wanted_patches: cli.patches,
            fitted: cli.screenshot.is_some(),
            hosted: false,
            shot: cli.screenshot,
            quiet_frames: 0,
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()));
        if let Some(path) = dropped {
            self.sources.open(path, Some(self.channel));
        }
        if self.sources.take_cleared() {
            self.slots.forget_all(&self.audio);
            self.sections.forget(&self.audio);
        }
        self.sources.holding = self.slots.holds_sounds() || self.sections.holds_sounds();
        match self.sources.poll(ctx) {
            Some(Found::Piano(channel, item)) => {
                self.slots.request(channel, &item);
                (self.channel, self.tabs.open) = (channel, Tab::Piano);
                self.mixer.close_list();
            }
            Some(Found::Patch(item)) => {
                self.choose(*item);
                self.mixer.close_list();
            }
            Some(Found::Listed) | None => {}
        }
        if let Some(kind) = self.sources.take_emptied() {
            self.sections.empty(kind, &self.audio);
        }
        if let Some(item) = self.sources.take_chosen() {
            let whole = std::mem::take(&mut self.sources.whole_synth);
            let channel = self.sources.chosen_for.take();
            let synth = &self.sections.synth.state;
            // A blank, switched-off synth has no layer to give the sample to (D322).
            let blank = synth.patch.is_none() && !synth.on;
            if (whole || blank) && item.kind == PatchKind::Sample {
                self.tabs.open = Tab::Synth;
                self.sections.synth_from_sample(item, &self.audio);
            } else {
                if let Some(channel) = channel {
                    self.send_to_channel(channel, item.kind);
                }
                self.choose(item);
            }
        }
        if !self.wanted.is_empty() && !self.sources.is_scanning() {
            let wanted = std::mem::take(&mut self.wanted);
            for (channel, text) in wanted.iter().enumerate().take(CHANNELS) {
                let text = text.to_lowercase();
                let hit = |i: &&crate::catalog::PianoItem| i.title.to_lowercase().contains(&text);
                match self.sources.items.iter().find(hit) {
                    Some(item) => self.slots.request(channel, item),
                    None => eprintln!("[Lite] no piano matches \"{text}\""),
                }
            }
        }
        if !self.wanted_patches.is_empty() && !self.sources.is_scanning() {
            for name in std::mem::take(&mut self.wanted_patches) {
                let hit = |p: &&PatchItem| p.is_file(&name);
                match self.sources.patches.iter().find(hit).cloned() {
                    Some(item) => self.sections.request(item),
                    None => eprintln!("[Lite] no sound is called \"{name}\""),
                }
            }
        }
        self.follow_engine();
        self.setup.poll(&self.audio);
        if let Some(chain) = self.slots.poll(&self.audio) {
            self.effects.set(focus::PIANO, chain, &self.audio);
        }
        self.poll_sections();
        if self.saved_at.elapsed() > SAVE_EVERY {
            self.save();
        }
        for (shown, key) in self
            .panel
            .midi_active_keys
            .iter_mut()
            .zip(&*self.active_keys)
        {
            *shown = key.load(Ordering::Relaxed);
        }
    }

    /// Loads a sound that is not a piano and shows what plays it.
    fn choose(&mut self, item: PatchItem) {
        match item.kind {
            PatchKind::Organ => self.tabs.open = Tab::Organ,
            PatchKind::Synth | PatchKind::Sample => self.tabs.open = Tab::Synth,
            PatchKind::Program => {}
        }
        self.sections.request(item);
    }

    fn poll_sections(&mut self) {
        let drive = self.sections.organ.state.sound.rotary_drive;
        let (sections, effects) = (&mut self.sections, &mut self.effects);
        sections.piano_solo = self.slots.slots.iter().any(|s| s.strip.solo);
        let pianos = sections.poll(&mut self.sources, effects, &self.audio);
        let organ = &mut sections.organ.state.sound;
        if organ.rotary_drive == drive {
            // The DRIVE knob belongs to the shared panel.
            organ.rotary_drive = self.panel.rotary_drive * 10.0;
        } else {
            self.panel.rotary_drive = organ.rotary_drive / 10.0;
        }
        // The piano of a program goes to the channel of its synth (D324).
        let at = match pianos {
            Some(_) => sections.program_channel(self.channel),
            None => 0,
        };
        match pianos {
            Some(ProgramPiano::Play(item)) => {
                let mut strip = self.slots.slots[at].strip;
                strip.mute = false;
                self.slots.set_strip(at, strip, &self.audio);
                self.slots.request(at, &item);
            }
            Some(ProgramPiano::Off) => self.slots.clear(at, &self.audio),
            None => {}
        }
        let hand = self.channel;
        self.sections
            .follow_channel(&mut self.slots, hand, &self.audio);
        if std::mem::replace(&mut self.shown_channel, self.channel) != self.channel {
            self.effects.focus = focus::PIANO;
        }
    }

    /// Gives a new engine, which another sample rate needs, everything the old one had. The first
    /// engine finds the start state waiting in its queue.
    fn follow_engine(&mut self) {
        let now = self.output.snapshot().generation;
        let old = std::mem::replace(&mut self.engine, now);
        if now == old || ((old, now) == (0, 1) && self.slots.rack.waiting()) {
            return;
        }
        FirmwarePanelState::new(self.firmware).push(&self.audio);
        slots::start_state(&mut self.panel, &self.audio);
        self.effects.resend(&self.audio);
        self.sections.resend(&self.effects, &self.audio);
        for cmd in [
            AudioCommand::SetMasterVolume(self.panel.master_volume),
            AudioCommand::SetRotaryDrive(self.panel.rotary_drive),
        ] {
            self.audio.send_command(cmd);
        }
        self.slots.restart();
    }

    /// Writes the source and the channels when they changed.
    fn save(&mut self) {
        self.saved_at = std::time::Instant::now();
        if self.settings_path.is_none() {
            return;
        }
        let now = self.settings();
        if now != self.saved {
            if let Some(Err(e)) = self
                .settings_path
                .as_deref()
                .map(|p| settings::save(p, &now))
            {
                eprintln!("[Lite] could not save the settings: {e}");
            }
            self.saved = now;
        }
    }

    /// Everything that is saved, as it is now.
    fn settings(&self) -> settings::Settings {
        settings::Settings {
            // While they are being read, some are missing from the list.
            sources: if self.sources.is_scanning() {
                self.saved.sources.clone()
            } else {
                self.sources.paths()
            },
            source: None,
            channels: self.slots.save(),
            bank: self.banks.current,
            effects: self.effects.chains[focus::PIANO].clone(),
            sections: self.sections.save(&self.effects, self.tabs.open),
            release: self.slots.release,
            classic: self.slots.classic,
            keep_effects: self.slots.keep_effects,
            audio: self.output.snapshot().setup,
            midi: match self.audio.midi_ports() {
                Some(ports) => ports.snapshot().choice,
                None => self.saved.midi.clone(),
            },
        }
    }

    fn draw(&mut self, ctx: &egui::Context) {
        let clicked = bar::show(
            ctx,
            &mut self.panel.baked_zoom,
            &mut self.sources,
            self.hosted,
        );
        self.setup.open ^= clicked.setup;
        self.about ^= clicked.about;
        crate::about::show(ctx, &mut self.about);
        let now = Bank::of(&self.slots, &self.sections, &self.effects);
        self.mixer.banks = BankView {
            current: self.banks.current,
            unsaved: std::array::from_fn(|i| self.banks.unsaved(i, &now)),
        };
        let keys = &self.panel.midi_active_keys;
        let (slots, out) = (&mut self.slots, &self.output);
        let ports = (!self.hosted).then_some((out, &keys[..]));
        self.setup.show(ctx, &self.audio, ports, slots);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let view = ui.available_rect_before_wrap();
                render_stage4_panel(ui, &mut self.panel, &self.audio);
                let aspect = layout::LITE_W / layout::lite_h();
                let plate = self.panel.baked_zoom.plate_rect(view, aspect);
                let mut hand = Hand {
                    slots: &mut self.slots,
                    sections: &mut self.sections,
                    sources: &mut self.sources,
                    effects: &mut self.effects,
                    channel: &mut self.channel,
                    audio: &self.audio,
                };
                self.tabs.show(ui, plate, &mut hand);
                release::show(ui, plate, hand.slots, hand.audio);
                if let Some(tab) = self.mixer.show(ui, plate, &mut hand) {
                    self.tabs.open = tab;
                }
            });
        if let Some(press) = self.mixer.pressed.take() {
            self.press_bank(press);
        }
    }

    /// `true` while the window changes without the mouse.
    fn moving(&self) -> bool {
        self.shot.is_some()
            || self.setup.open
            || self.sources.is_scanning()
            || self.slots.loader.busy()
            || self.sections.busy()
            || !self.slots.rack.ready()
            || self.panel.midi_active_keys.contains(&true)
            || (0..CHANNELS).any(|i| self.slots.rack.peak(i) > SILENT)
            || crate::signal::sounding(&crate::signal::peaks(&self.audio))
    }

    /// `--screenshot`: waits for the pianos, then saves the window and ends the process.
    fn drive_screenshot(&mut self, ctx: &egui::Context) {
        let Some(target) = &self.shot else { return };
        let busy =
            self.sources.is_scanning() || self.slots.loader.busy() || !self.slots.rack.ready();
        let busy = busy || self.sections.busy();
        self.quiet_frames = if busy { 0 } else { self.quiet_frames + 1 };
        if self.quiet_frames == SHOT_FRAMES {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(Arc::clone(image)),
                _ => None,
            })
        });
        let Some(image) = image else { return };
        let [w, h] = image.size;
        let raw = image.pixels.iter().flat_map(|c| c.to_array()).collect();
        let saved = image::RgbaImage::from_raw(w as u32, h as u32, raw)
            .ok_or_else(|| "empty picture".to_string())
            .and_then(|img| img.save(target).map_err(|e| e.to_string()));
        match saved {
            Ok(()) => {
                println!("Screenshot saved to {}", target.display());
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("Failed to save screenshot: {e}");
                std::process::exit(1);
            }
        }
    }
}

#[cfg(feature = "window")]
impl eframe::App for LiteApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save();
        eprintln!("[Audio] {}", self.audio.meter().snapshot().summary());
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.fit_screen(ctx);
        self.poll(ctx);
        self.draw(ctx);
        bar::resize_edges(ctx);
        self.drive_screenshot(ctx);
        // A played or turned control sounds and moves a moment after the mouse.
        let touched = ctx.input(|i| i.pointer.any_down() || !i.events.is_empty());
        let moving = touched || self.moving();
        ctx.request_repaint_after(self.pulse.next(moving));
    }
}

#[path = "app_hosted.rs"]
mod hosted;
pub use hosted::first_settings;
#[path = "app_live.rs"]
mod live;

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn silence_is_below_what_a_meter_shows_and_settings_wait_between_writes() {
        const {
            assert!(SILENT > 0.0 && SILENT < 0.01);
            assert!(SHOT_FRAMES > 1);
        }
        assert!(SAVE_EVERY >= std::time::Duration::from_secs(1));
        assert_eq!(TITLE, "ND Matrix 1 Lite");
    }
}
