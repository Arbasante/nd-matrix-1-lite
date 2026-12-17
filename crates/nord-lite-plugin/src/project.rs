//! What the project file of the host keeps: the settings of the program, as text.

use nih_plug::params::persist::PersistentField;
use nord_lite::settings::Settings;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Default)]
struct State {
    text: String,
    /// The host put `text` there and no app has it yet.
    incoming: bool,
}

#[derive(Clone, Default)]
pub struct Project(Arc<Mutex<State>>);

impl Project {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A project was opened and waits for an app.
    pub fn incoming(&self) -> bool {
        self.state().incoming
    }

    /// The settings of the project that was opened; `None` without one or when it cannot be read.
    pub fn take(&self) -> Option<Settings> {
        let mut state = self.state();
        state.incoming = false;
        serde_json::from_str(&state.text).ok()
    }

    /// The app has new settings. A project opened meanwhile is not written over.
    pub fn keep(&self, settings: &Settings) {
        if let Ok(text) = serde_json::to_string(settings) {
            let mut state = self.state();
            if !state.incoming {
                state.text = text;
            }
        }
    }
}

impl PersistentField<'_, String> for Project {
    fn set(&self, text: String) {
        let mut state = self.state();
        state.incoming = !text.is_empty();
        state.text = text;
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&String) -> R,
    {
        f(&self.state().text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(release: f32) -> Settings {
        Settings {
            release,
            ..Settings::default()
        }
    }

    #[test]
    fn a_project_comes_back_as_it_was_saved() {
        let saved = Project::default();
        assert!(!saved.incoming() && saved.take().is_none());
        saved.keep(&with(0.5));
        let text = saved.map(|t| t.clone());
        let opened = Project::default();
        opened.set(text);
        assert!(opened.incoming());
        assert_eq!(opened.take(), Some(with(0.5)));
        assert!(!opened.incoming());
    }

    #[test]
    fn an_opened_project_is_not_lost_to_the_old_app() {
        let p = Project::default();
        p.set(serde_json::to_string(&with(0.5)).unwrap());
        p.keep(&with(0.1));
        assert_eq!(p.take(), Some(with(0.5)));
        p.set(String::new());
        assert!(!p.incoming(), "a project of before has nothing to open");
        p.set("{broken".into());
        assert!(p.incoming() && p.take().is_none());
    }
}
