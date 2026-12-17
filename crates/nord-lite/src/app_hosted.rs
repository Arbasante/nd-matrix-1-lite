//! The Lite window inside a host (a DAW plugin): the host owns the window, the sound card, the MIDI
//! keyboard and the project file that keeps the settings.

use super::LiteApp;
use crate::cli::Cli;
use crate::pulse::Keys;
use crate::settings::Settings;
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::output::AudioOutput;
use nord_gui::audio::AudioHandle;
use std::path::PathBuf;
use std::sync::Arc;

/// What a plugin starts with that has no project yet: the library of the program, so its sounds are
/// in the lists, and empty channels.
pub fn first_settings(program: Settings) -> Settings {
    Settings {
        sources: program.sources,
        source: program.source,
        ..Settings::default()
    }
}

impl LiteApp {
    /// The app on the engine of a host. `keys` are the notes the host plays now; the banks are in
    /// `bank_file`, the ones of the program. Each window has to be [`LiteApp::dress`]ed.
    pub fn hosted(
        audio: (AudioHandle, AudioOutput),
        keys: Arc<Keys>,
        settings: Settings,
        bank_file: Option<PathBuf>,
    ) -> Self {
        let fw = FirmwareOptions::default();
        let mut app = Self::with_settings(Cli::default(), fw, audio, settings, bank_file, None);
        app.active_keys = keys;
        app.hosted = true;
        app
    }

    /// One picture in the window `ctx` of the host.
    pub fn frame(&mut self, ctx: &egui::Context) {
        self.poll(ctx);
        self.draw(ctx);
    }

    /// The same without a window: sounds go on loading while it is closed.
    pub fn idle(&mut self, ctx: &egui::Context) {
        self.poll(ctx);
    }

    /// The settings when they changed since the last call.
    pub fn changed(&mut self) -> Option<Settings> {
        let now = self.settings();
        (now != self.saved).then(|| {
            self.saved = now.clone();
            now
        })
    }

    /// Every sound asked for is in the engine.
    pub fn settled(&self) -> bool {
        self.slots.rack.ready()
            && !self.slots.loader.busy()
            && self.slots.slots.iter().all(|s| s.loading.is_none())
            && !self.sections.busy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pulse;
    use nord_gui::audio::hosted::HostedAudio;

    /// The plugin hands the app from the thread of the window to its own.
    fn movable<T: Send>() {}

    #[test]
    fn a_new_plugin_has_the_library_of_the_program_and_empty_channels() {
        let program = Settings {
            sources: vec!["pianos".into()],
            channels: vec![Default::default(); 3],
            bank: 4,
            ..Settings::default()
        };
        let first = first_settings(program);
        assert_eq!(first.sources, [PathBuf::from("pianos")]);
        assert!(first.channels.is_empty() && first.bank == 0);
    }

    #[test]
    fn the_app_settles_without_a_window_and_reports_changes_once() {
        movable::<LiteApp>();
        let mut host = HostedAudio::new();
        assert!(host.start(48_000));
        let audio = (host.handle().clone(), host.output().clone());
        let mut app = LiteApp::hosted(audio, pulse::keys(), Settings::default(), None);
        let ctx = egui::Context::default();
        let start = std::time::Instant::now();
        while !app.settled() {
            app.idle(&ctx);
            host.drain();
            assert!(start.elapsed().as_secs() < 120, "never ready");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        app.changed();
        assert!(app.changed().is_none());
        app.slots.release = 0.5;
        assert_eq!(app.changed().map(|s| s.release), Some(0.5));
        assert!(app.changed().is_none());
        // And it draws in a window of the host, dressed for it.
        let _ = ctx.run(Default::default(), |ctx| {
            LiteApp::dress(ctx);
            app.frame(ctx);
        });
    }
}
