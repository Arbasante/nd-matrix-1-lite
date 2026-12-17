//! The Lite app between the window of the host, which may be closed, and a thread of the plugin that
//! takes over meanwhile: sounds load and projects open without a window.

use crate::project::Project;
use nih_plug_egui::egui::Context;
use nord_gui::audio::hosted::HostedAudio;
use nord_gui::audio::output::AudioOutput;
use nord_gui::audio::AudioHandle;
use nord_lite::app::{first_settings, LiteApp};
use nord_lite::pulse::{self, Keys};
use nord_lite::{banks, settings};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

/// Time between two looks of the thread. ASSUMED: a sound that is ready is heard at once.
const STEP: Duration = Duration::from_millis(20);
/// A window that has not drawn for this long is closed or stuck, and the thread takes over.
const AWAY: Duration = Duration::from_millis(150);
/// Time between two copies of the settings for the project. ASSUMED: shorter than it takes to reach
/// the save key after a change.
const KEEP_EVERY: Duration = Duration::from_millis(250);
/// Stack of the thread. ASSUMED: the app is a large value on its way to the heap.
const STACK: usize = 32 << 20;

struct Desk {
    app: Option<Box<LiteApp>>,
    drawn: Option<Instant>,
}

pub struct Shared {
    audio: AudioHandle,
    output: AudioOutput,
    pub keys: Arc<Keys>,
    project: Project,
    /// The settings file of the program: a new plugin finds the library there, and the banks beside
    /// it (`None`: nowhere, in tests).
    program: Option<PathBuf>,
    desk: Mutex<Desk>,
    running: AtomicBool,
    /// Commands were lost: the engine needs everything again.
    lost: AtomicBool,
    /// Counts what makes the sounds load again, and what it was when they were last complete.
    wanted: AtomicU32,
    loaded: AtomicU32,
}

impl Shared {
    pub fn new(host: &HostedAudio, project: Project, program: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            audio: host.handle().clone(),
            output: host.output().clone(),
            keys: pulse::keys(),
            project,
            program,
            desk: Mutex::new(Desk {
                app: None,
                drawn: None,
            }),
            running: AtomicBool::new(false),
            lost: AtomicBool::new(false),
            wanted: AtomicU32::new(1),
            loaded: AtomicU32::new(0),
        })
    }

    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sounds have to load (again) from here on.
    pub fn expect_sounds(&self) {
        self.wanted.fetch_add(1, SeqCst);
    }

    /// For the audio callback: some commands did not reach the engine.
    pub fn report_loss(&self) {
        self.lost.store(true, SeqCst);
        self.expect_sounds();
    }

    /// Every sound asked for is in the queue of the engine.
    pub fn loaded(&self) -> bool {
        self.loaded.load(SeqCst) == self.wanted.load(SeqCst)
    }

    /// Starts the thread; it ends by itself after the plugin.
    pub fn run(self: &Arc<Self>) {
        if self.running.swap(true, SeqCst) {
            return;
        }
        let me = Arc::downgrade(self);
        let thread = std::thread::Builder::new()
            .name("ns4-lite-plugin".into())
            .stack_size(STACK);
        if thread.spawn(move || work(me)).is_err() {
            self.running.store(false, SeqCst);
        }
    }

    /// A picture of the app; `false` while there is none to draw.
    pub fn draw(&self, ctx: &Context) -> bool {
        let mut desk = self.desk();
        desk.drawn = Some(Instant::now());
        if self.project.incoming() {
            return false;
        }
        match &mut desk.app {
            Some(app) => {
                app.frame(ctx);
                true
            }
            None => false,
        }
    }

    /// One look of the thread: opens a project, and stands in for a window that is not there.
    fn step(&self, ctx: &Context) {
        let wanted = self.wanted.load(SeqCst);
        let mut desk = self.desk();
        if desk.app.is_none() || self.project.incoming() {
            self.open(&mut desk);
        }
        let lost = self.lost.swap(false, SeqCst);
        if lost {
            self.output.renew();
        }
        let away = desk.drawn.is_none_or(|t| t.elapsed() > AWAY);
        if let Some(app) = &mut desk.app {
            // A new count is only met by an app that has seen what caused it.
            let behind = self.loaded.load(SeqCst) != wanted;
            if away || lost || behind {
                app.idle(ctx);
            }
            if app.settled() {
                self.loaded.store(wanted, SeqCst);
            }
        }
    }

    /// An app with the settings of the project, or the ones a new plugin starts with.
    fn open(&self, desk: &mut Desk) {
        let before = desk.app.take().is_some();
        let settings = self.project.take().unwrap_or_else(|| {
            let program = self.program.as_deref().map(settings::load);
            first_settings(program.unwrap_or_default())
        });
        if before {
            // The engine still has the sounds of the app before.
            self.output.renew();
        }
        let audio = (self.audio.clone(), self.output.clone());
        let banks = self.program.as_deref().map(banks::beside);
        let app = LiteApp::hosted(audio, Arc::clone(&self.keys), settings, banks);
        desk.app = Some(Box::new(app));
    }

    fn keep(&self) {
        let changed = self.desk().app.as_mut().and_then(|app| app.changed());
        if let Some(now) = changed {
            self.project.keep(&now);
        }
    }
}

fn work(shared: Weak<Shared>) {
    let ctx = Context::default();
    let mut kept = Instant::now();
    while let Some(shared) = shared.upgrade() {
        shared.step(&ctx);
        if kept.elapsed() > KEEP_EVERY {
            shared.keep();
            kept = Instant::now();
        }
        drop(shared);
        std::thread::sleep(STEP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nih_plug::params::persist::PersistentField;

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed().as_secs() < 120, "{what} never happened");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn projects_open_and_changes_are_kept_without_a_window() {
        let mut host = HostedAudio::new();
        assert!(host.start(48_000));
        let project = Project::default();
        let shared = Shared::new(&host, project.clone(), None);
        assert!(!shared.loaded());
        shared.run();
        shared.run();
        until("the first sound", || {
            host.drain();
            shared.loaded()
        });
        let opened = settings::Settings {
            release: 0.75,
            ..Default::default()
        };
        project.set(serde_json::to_string(&opened).unwrap());
        shared.expect_sounds();
        assert!(!shared.loaded());
        until("the project", || {
            host.drain();
            shared.loaded() && !project.incoming()
        });
        assert!(shared.desk().app.is_some());
        until("the copy", || {
            project.map(|t| t.contains("\"release\":0.75"))
        });
    }

    #[test]
    fn the_thread_ends_with_the_plugin_and_lost_commands_are_sent_again() {
        let host = HostedAudio::new();
        let shared = Shared::new(&host, Project::default(), None);
        let ctx = Context::default();
        shared.step(&ctx);
        shared.report_loss();
        assert!(!shared.loaded());
        shared.step(&ctx);
        assert_eq!(host.output().snapshot().generation, 1);
        shared.run();
        let left = Arc::downgrade(&shared);
        drop(shared);
        until("the end", || left.upgrade().is_none());
    }
}
