//! What the window does for playing live: a synth or program chosen from a channel (D324), the bank
//! buttons (D325) and a window as wide as the screen (D326).

use super::LiteApp;
use crate::banks::Bank;
use crate::layout::{lite_h, LITE_W};
use crate::mixer::BankPress;
use crate::patches::PatchKind;
use egui::{pos2, vec2, Pos2, Vec2};

/// Share of the screen height the window may take, leaving room for the task bar. ASSUMED: a
/// Windows task bar is about 5 % of a 1080 point screen.
const MOST_H: f32 = 0.94;

/// Place and size of a window as wide as a screen of `screen` points, as high as the panel then
/// is; on a screen too low for that, as high as it can be and centred, the panel in proportion.
pub fn full_width(screen: Vec2) -> (Pos2, Vec2) {
    let bar = crate::bar::HEIGHT;
    let high = |w: f32| w * lite_h() / LITE_W + bar;
    let most = screen.y * MOST_H;
    let w = if high(screen.x) <= most {
        screen.x
    } else {
        (most - bar) * LITE_W / lite_h()
    };
    (pos2((screen.x - w) * 0.5, 0.0), vec2(w, high(w)))
}

impl LiteApp {
    /// A synth or a program chosen from a LIVE channel plays there (D324): a synth takes the place
    /// of the channel's piano, a program brings its own.
    pub(super) fn send_to_channel(&mut self, channel: usize, kind: PatchKind) {
        match kind {
            PatchKind::Synth => self.slots.clear(channel, &self.audio),
            PatchKind::Program => {}
            _ => return,
        }
        self.sections.synth_to(channel);
        self.channel = channel;
    }

    /// A bank button: SAVE keeps the channels in the bank in the hand, another bank takes their
    /// place (D325).
    pub(super) fn press_bank(&mut self, press: BankPress) {
        let now = Bank::of(&self.slots, &self.sections, &self.effects);
        match press {
            BankPress::Save => {
                self.banks.save(now);
                if let Some(e) = &self.banks.error {
                    eprintln!("[Lite] could not save the bank: {e}");
                }
            }
            BankPress::Switch(to) => {
                if let Some(bank) = self.banks.switch(to, now) {
                    let (slots, sections) = (&mut self.slots, &mut self.sections);
                    bank.apply(slots, sections, &mut self.effects, &self.audio);
                    self.mixer.close_list();
                }
            }
        }
    }

    /// Once, when the screen is known: the window as wide as the screen (D326).
    #[cfg(feature = "window")]
    pub(super) fn fit_screen(&mut self, ctx: &egui::Context) {
        if self.fitted {
            return;
        }
        let Some(screen) = ctx.input(|i| i.viewport().monitor_size) else {
            return;
        };
        self.fitted = true;
        let (at, size) = full_width(screen);
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_as_wide_as_the_screen_and_the_panel_keeps_its_shape() {
        let (at, size) = full_width(vec2(1920.0, 1080.0));
        assert_eq!((at.x, size.x), (0.0, 1920.0));
        let panel = size.y - crate::bar::HEIGHT;
        assert!((size.x / panel - LITE_W / lite_h()).abs() < 1e-3);
        assert!(size.y <= 1080.0 * MOST_H);
        // A screen too low for that: the whole height, centred.
        let (at, size) = full_width(vec2(2560.0, 700.0));
        assert!((size.y - 700.0 * MOST_H).abs() < 0.01 && size.x < 2560.0);
        assert!((at.x * 2.0 + size.x - 2560.0).abs() < 0.01);
    }
}
