//! How often the window is drawn (D311). A picture that stands still is not drawn again and again:
//! the processor time goes to the sound.
//!
//! The mouse and the computer keyboard redraw the window at once by themselves; this module covers
//! what moves without them: meters, MIDI keys and loading pianos.

use egui::Context;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// Time between two pictures while something moves. ASSUMED: 30 pictures a second look smooth on
/// meters and lit keys. `egui` draws one 60 Hz picture (16.7 ms) before the time asked for.
const MOVING: Duration = Duration::from_millis(33 + 17);
/// The same while nothing moves: late enough to cost nothing, soon enough for a lost device.
const STILL: Duration = Duration::from_millis(500);
/// The window keeps its pace this long after the last movement, so that meters reach their floor.
const AFTER: Duration = Duration::from_millis(500);
/// Time between two looks at the MIDI keys. ASSUMED: below what the eye notices.
const LOOK: Duration = Duration::from_millis(15);

pub type Keys = [AtomicBool; 128];

pub struct Pulse {
    moved: Instant,
}

impl Default for Pulse {
    fn default() -> Self {
        let moved = Instant::now();
        Self { moved }
    }
}

impl Pulse {
    /// Time until the next picture; `moving`: something in the window changes by itself now.
    pub fn next(&mut self, moving: bool) -> Duration {
        if moving {
            self.moved = Instant::now();
        }
        if self.moved.elapsed() < AFTER {
            MOVING
        } else {
            STILL
        }
    }
}

/// The held keys as bits.
fn held(keys: &Keys) -> u128 {
    let bits = keys.iter().enumerate();
    bits.fold(0, |all, (i, k)| {
        all | (u128::from(k.load(Ordering::Relaxed)) << i)
    })
}

/// Draws the window as soon as a MIDI key goes down or up. Ends when `keys` is dropped.
pub fn watch(ctx: Context, keys: Weak<Keys>) {
    let look = move || {
        let mut last = 0;
        while let Some(keys) = keys.upgrade() {
            let now = held(&keys);
            drop(keys);
            if now != last {
                last = now;
                ctx.request_repaint();
            }
            std::thread::sleep(LOOK);
        }
    };
    let thread = std::thread::Builder::new().name("ns4-lite-keys".into());
    if let Err(e) = thread.spawn(look) {
        eprintln!("[Lite] MIDI keys light up late: {e}");
    }
}

/// New key flags, all up.
pub fn keys() -> Arc<Keys> {
    Arc::new(std::array::from_fn(|_| AtomicBool::new(false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_rests_when_nothing_moves() {
        let mut p = Pulse::default();
        assert_eq!(p.next(true), MOVING);
        assert_eq!(p.next(false), MOVING, "the meters still fall");
        p.moved -= AFTER;
        assert_eq!(p.next(false), STILL);
        assert_eq!(p.next(true), MOVING);
    }

    #[test]
    fn a_midi_key_wakes_the_window() {
        let ctx = Context::default();
        let (tx, rx) = std::sync::mpsc::channel();
        ctx.set_request_repaint_callback(move |_| {
            let _ = tx.send(());
        });
        let keys = keys();
        watch(ctx, Arc::downgrade(&keys));
        assert!(rx.recv_timeout(LOOK * 4).is_err(), "no key, no picture");
        keys[60].store(true, Ordering::Relaxed);
        assert_eq!(held(&keys), 1 << 60);
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
    }
}
