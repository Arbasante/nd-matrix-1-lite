//! What every column of the LIVE mixer has: its place, the frame with the title, and the five
//! buttons beside the fader.

use super::widgets::{arrow, button, Canvas, INK, RED};
use crate::layout::{MIXER_W, MIXER_X};
use egui::{Align2, Color32, CursorIcon, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui};
use nord_gui::style::{LED_ACCENT, LED_AMBER, LED_GREEN};

/// Eight channels and the organ; the synth plays on a channel (D324).
pub const COLUMNS: usize = 9;
/// Width of a column and the first `x`, in plate pixels.
pub const STRIP_W: f32 = 56.0;
pub const FIRST_X: f32 = MIXER_X + (MIXER_W - COLUMNS as f32 * STRIP_W) * 0.5;
/// Rows: `(y, height)` in plate pixels. The deck bay runs from 62 to 402.
pub const PANEL: (f32, f32) = (65.0, 333.0);
pub const PAN: (f32, f32) = (76.0, 20.0);
pub const METER: (f32, f32) = (102.0, 7.0);
pub const FADER: (f32, f32) = (115.0, 205.0);
pub const NAME: (f32, f32) = (326.0, 42.0);
/// The bank buttons under the names (D325).
pub const BANK: (f32, f32) = (373.0, 20.0);
/// The five buttons: place in the column, size, and the distance to the next.
pub const BUTTON_X: f32 = 30.0;
pub const BUTTON: (f32, f32) = (22.0, 26.0);
pub const BUTTON_Y: f32 = FADER.0 + 3.0;
pub const BUTTON_STEP: f32 = 44.0;

/// Number `n` from the left.
pub struct Column<'a> {
    pub ui: &'a Ui,
    pub c: &'a Canvas,
    pub n: usize,
}

/// Mute, solo and effects of a column as they are lit.
pub struct Switches {
    pub mute: bool,
    pub solo: bool,
    pub fx: bool,
    pub fx_tip: &'static str,
}

/// What was clicked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clicks {
    pub mute: bool,
    pub solo: bool,
    pub fx: bool,
    /// `true` for the next sound.
    pub step: Option<bool>,
}

impl Column<'_> {
    pub fn id(&self, part: &str) -> Id {
        self.ui.id().with(("lite_mixer", self.n, part))
    }

    /// A place in the column, `x` from its left edge.
    pub fn rect(&self, x: f32, (y, h): (f32, f32), w: f32) -> Rect {
        let left = FIRST_X + self.n as f32 * STRIP_W;
        self.c.rect(left + x, y, w, h)
    }

    /// The panel behind the controls: a click on an empty part of it chooses the column.
    pub fn panel(&self, chosen: bool) -> Response {
        let c = self.c;
        let r = self.rect(1.0, PANEL, STRIP_W - 2.0);
        let back = self.ui.interact(r, self.id("panel"), Sense::click());
        c.p.rect_filled(r, 3.0 * c.u, Color32::from_black_alpha(60));
        let edge = if chosen {
            LED_ACCENT
        } else {
            Color32::from_rgb(58, 74, 102)
        };
        let line = Stroke::new((0.9 * c.u).max(0.7), edge);
        c.p.rect_stroke(r, 3.0 * c.u, line, StrokeKind::Inside);
        back
    }

    /// The title at the top, `w` wide; a click on it opens the tab that edits the sound.
    pub fn title(&self, text: &str, (size, w): (f32, f32), chosen: bool) -> bool {
        let r = self.rect(2.0, (PANEL.0 + 2.0, 13.0), w);
        let resp = self
            .ui
            .interact(r, self.id("title"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let ink = if chosen || resp.hovered() {
            LED_ACCENT
        } else {
            INK
        };
        self.c
            .text(r.center(), Align2::CENTER_CENTER, text, size, ink);
        resp.on_hover_text("Edit this sound in its tab").clicked()
    }

    pub fn buttons(&self, s: &Switches) -> Clicks {
        let (ui, c) = (self.ui, self.c);
        let at = |k: usize| {
            let y = BUTTON_Y + k as f32 * BUTTON_STEP;
            self.rect(BUTTON_X, (y, BUTTON.1), BUTTON.0)
        };
        let press = |k: usize, label, on: bool, color, tip| {
            let lit = on.then_some(color);
            let resp = button(ui, c, at(k), self.id("button").with(k), label, lit);
            resp.on_hover_text(tip).clicked()
        };
        let solo = "Solo: only the soloed sounds are heard";
        let mut hit = Clicks {
            mute: press(0, "M", s.mute, RED, "Mute"),
            solo: press(1, "S", s.solo, LED_AMBER, solo),
            fx: press(2, "FX", s.fx, LED_GREEN, s.fx_tip),
            step: None,
        };
        for (k, tip) in [
            (3, "Previous sound of the same group"),
            (4, "Next sound of the same group"),
        ] {
            let resp = arrow(ui, c, at(k), self.id("button").with(k), k == 4);
            if resp.on_hover_text(tip).clicked() {
                hit.step = Some(k == 4);
            }
        }
        hit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_fit_into_the_bay_without_overlap() {
        for p in [PAN, METER, FADER, NAME, BANK].windows(2) {
            assert!(p[0].0 + p[0].1 < p[1].0);
        }
        const {
            assert!(PANEL.0 > 61.0 && PANEL.0 + PANEL.1 < 402.0);
            assert!(BANK.0 + BANK.1 < PANEL.0 + PANEL.1);
            assert!(BUTTON_Y + 4.0 * BUTTON_STEP + BUTTON.1 <= FADER.0 + FADER.1);
            assert!(BUTTON_X + BUTTON.0 < STRIP_W - 2.0);
            assert!(FIRST_X >= MIXER_X && FIRST_X + COLUMNS as f32 * STRIP_W <= MIXER_X + MIXER_W);
        }
    }
}
