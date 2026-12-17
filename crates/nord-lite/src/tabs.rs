//! The tabs over the right half of the deck (D314, D316): Layer Effects, Piano, Organ and Synth
//! share one place, so the window keeps its size. The strip beside a bay is in `strips.rs`.

use crate::bay::{Face, ORGAN, PIANO, ROOM, SYNTH};
use crate::effects::{focus, Effects};
use crate::layout::{MasterControls, LITE_W};
use crate::mixer::widgets::{Canvas, DIM, INK};
use crate::patches::PatchKind;
use crate::piano::PianoBay;
use crate::plate;
use crate::sections::Sections;
use crate::slots::Slots;
use crate::sources::Sources;
use crate::strips::{self, ORGAN_STRIP, SYNTH_STRIP};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Rect, Sense, Ui};
use nord_gui::audio::AudioHandle;
use nord_gui::baked::BakedPanelLayout;
use nord_gui::style::{LED_ACCENT, LED_GREEN, LED_OFF_WELL};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tab {
    #[default]
    Effects,
    Piano,
    Organ,
    Synth,
}

impl Tab {
    pub const ALL: [Self; 4] = [Self::Effects, Self::Piano, Self::Organ, Self::Synth];
}

/// Place of the first tab and the step to the next, in plate pixels: the empty end of the header
/// all bays have. ASSUMED: a layout choice, checked by eye on `--screenshot`.
const TABS: [f32; 4] = [1035.0, 33.0, 74.0, 23.0];
const TAB_STEP: f32 = 77.5;
/// Ground of the strip, and of the header above it.
const GROUND: Color32 = Color32::from_rgb(33, 44, 68);
const HEAD: Color32 = Color32::from_rgb(13, 18, 29);

/// What the tabs and the LIVE mixer work on.
pub struct Hand<'a> {
    pub slots: &'a mut Slots,
    pub sections: &'a mut Sections,
    pub sources: &'a mut Sources,
    pub effects: &'a mut Effects,
    /// The piano channel in the hand, the same one in the PIANO tab and on the mixer.
    pub channel: &'a mut usize,
    pub audio: &'a AudioHandle,
}

pub struct Tabs {
    pub open: Tab,
    piano: PianoBay,
    /// The controls of the full panel, which the bays take theirs from.
    layout: BakedPanelLayout,
    master: MasterControls,
}

impl Tabs {
    pub fn new(open: Tab) -> Self {
        Self {
            open,
            piano: PianoBay::default(),
            layout: crate::bay::full_layout(),
            master: plate::master_controls(),
        }
    }

    /// Draws the open bay, the tabs and the rotary speaker over the Lite plate `lite`.
    pub fn show(&mut self, ui: &mut Ui, lite: Rect, hand: &mut Hand) {
        let c = Canvas {
            p: ui.painter().clone(),
            origin: lite.min,
            u: lite.width() / LITE_W,
        };
        let faces = plate::faces(ui.ctx());
        let (l, audio) = (&self.layout, hand.audio);
        match self.open {
            Tab::Effects => hand.effects.show(ui, lite, audio),
            Tab::Piano => {
                ground(&c, PIANO, faces.as_ref().map(|f| f.piano.id()));
                hand.effects.focus = focus::PIANO;
                if self.piano.show(ui, lite, l, &c, hand) {
                    self.open = Tab::Effects;
                }
            }
            Tab::Organ => {
                ground(&c, ORGAN, faces.as_ref().map(|f| f.organ.id()));
                hand.effects.focus = focus::ORGAN;
                let (sections, sources) = (&mut *hand.sections, &mut *hand.sources);
                sections.organ.show(ui, lite, l, true, audio);
                strips::show(ui, &c, &ORGAN_STRIP, PatchKind::Organ, sections, sources);
            }
            Tab::Synth => {
                ground(&c, SYNTH, faces.as_ref().map(|f| f.synth.id()));
                let (sections, sources) = (&mut *hand.sections, &mut *hand.sources);
                sections.synth.show(ui, lite, l, true, audio);
                hand.effects.focus = focus::SYNTH.start + sections.synth.state.focus;
                strips::show(ui, &c, &SYNTH_STRIP, PatchKind::Synth, sections, sources);
            }
        }
        let organ = &mut hand.sections.organ;
        organ.show_rotary(ui, lite, &self.master, audio);
        self.tabs(ui, &c, hand);
        hand.sections.sync(audio);
    }

    fn tabs(&mut self, ui: &Ui, c: &Canvas, hand: &mut Hand) {
        for (n, tab) in Tab::ALL.into_iter().enumerate() {
            let [x, y, w, h] = TABS;
            let r = c.rect(x + n as f32 * TAB_STEP, y, w, h);
            let id = ui.id().with(("lite_tab", n));
            let resp = ui
                .interact(r, id, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let open = self.open == tab;
            let fill = match (open, resp.hovered()) {
                (true, _) => Color32::from_rgb(58, 78, 116),
                (false, true) => Color32::from_rgb(42, 56, 84),
                (false, false) => Color32::from_rgb(24, 32, 50),
            };
            c.p.rect_filled(r, 3.0 * c.u, fill);
            if open {
                let line = Rect::from_min_max(pos2(r.left(), r.bottom() - 2.0 * c.u), r.max);
                c.p.rect_filled(line, 0.0, LED_ACCENT);
            }
            let slot = &hand.slots.slots[*hand.channel];
            let (name, on) = match tab {
                Tab::Effects => ("EFFECTS", None),
                Tab::Piano => ("PIANO", Some(!slot.strip.muted() && slot.loaded.is_some())),
                Tab::Organ => ("ORGAN", Some(hand.sections.organ.state.on)),
                Tab::Synth => ("SYNTH", Some(hand.sections.synth.state.on)),
            };
            let ink = if open { Color32::WHITE } else { INK };
            if let Some(on) = on {
                let at = r.left_center() + vec2(10.0 * c.u, 0.0);
                let light = if on { LED_GREEN } else { LED_OFF_WELL };
                c.p.circle_filled(at, 3.2 * c.u, light);
                let middle = r.center() + vec2(5.0 * c.u, 0.0);
                c.text(middle, Align2::CENTER_CENTER, name, 11.0, ink);
            } else {
                let up = vec2(0.0, 4.0 * c.u);
                c.text(r.center() - up, Align2::CENTER_CENTER, name, 10.0, ink);
                let of = hand.effects.focus_name();
                c.text(r.center() + up * 1.3, Align2::CENTER_CENTER, of, 7.0, DIM);
            }
            let tip = match tab {
                Tab::Effects => "The effects of the organ, the pianos or a synth layer (FX FOCUS)",
                Tab::Piano => "The piano of the chosen channel\nRight click: channel on or off",
                Tab::Organ => "The organ\nRight click: on or off",
                Tab::Synth => "The synth\nRight click: on or off",
            };
            if resp.clicked() {
                self.open = tab;
            }
            if resp.secondary_clicked() {
                match tab {
                    Tab::Effects => {}
                    Tab::Piano => {
                        let mut strip = slot.strip;
                        strip.mute ^= true;
                        hand.slots.set_strip(*hand.channel, strip, hand.audio);
                    }
                    Tab::Organ => hand.sections.organ.press(3, false),
                    Tab::Synth => hand.sections.synth.press(54, false),
                }
            }
            resp.on_hover_text(tip);
        }
    }
}

/// The picture of the bay and the empty ground beside it.
fn ground(c: &Canvas, face: Face, picture: Option<egui::TextureId>) {
    let [x, y, w, h] = ROOM;
    c.p.rect_filled(c.rect(x, y, w, h), 0.0, GROUND);
    c.p.rect_filled(c.rect(x, y, w, 28.0), 0.0, HEAD);
    if let Some(id) = picture {
        let [x, y, w, h] = face.area();
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        c.p.image(id, c.rect(x, y, w, h), whole, Color32::WHITE);
    }
}

#[cfg(test)]
#[path = "tabs_tests.rs"]
mod tests;

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn four_tabs_in_order_the_effects_first() {
        assert_eq!(Tab::default(), Tab::Effects);
        assert_eq!(Tab::ALL[1], Tab::Piano);
        assert_eq!(Tabs::new(Tab::Synth).open, Tab::Synth);
    }
}
