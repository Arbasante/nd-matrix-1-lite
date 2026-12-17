//! The room beside the piano bay: the eight channels, the sound of the chosen one, its channel
//! controls, tempo and split.

use super::{buttons, step, PianoBay};
use crate::loader::CHANNELS;
use crate::mixer::widgets::{button, fader, knob, meter, Canvas, DIM};
use crate::strips::{self, error, field, steps, PIANO_STRIP};
use crate::tabs::Hand;
use egui::{Align2, Ui};
use nord_core::engine::RACK_LEVEL;
use nord_gui::style::{LED_ACCENT, LED_GREEN};

/// Places in plate pixels. ASSUMED: a layout choice, checked by eye on `--screenshot`.
pub(super) const CHANNEL: [f32; 4] = [1018.0, 70.0, 37.0, 22.0];
pub(super) const CHANNEL_STEP: f32 = 41.0;
/// Names of piano A and B.
pub(super) const PARTS: [[f32; 4]; 2] =
    [[1018.0, 146.0, 160.0, 20.0], [1182.0, 146.0, 160.0, 20.0]];
const VOLUME: [f32; 4] = [1030.0, 222.0, 24.0, 168.0];
const PAN: [f32; 4] = [1084.0, 230.0, 30.0, 30.0];
pub(super) const FX: [f32; 4] = [1072.0, 284.0, 54.0, 22.0];
pub(super) const EDIT_FX: [f32; 4] = [1072.0, 312.0, 54.0, 22.0];
const METER: [f32; 4] = [1150.0, 300.0, 192.0, 9.0];

impl PianoBay {
    /// Draws the strip; `true` when the effects are to be shown.
    pub(super) fn strip(&mut self, ui: &Ui, c: &Canvas, hand: &mut Hand) -> bool {
        self.channels(ui, c, hand);
        self.sound(ui, c, hand);
        let effects = channel_controls(ui, c, hand);
        strips::keyboard(ui, c, &PIANO_STRIP, hand.sections);
        effects
    }

    fn channels(&mut self, ui: &Ui, c: &Canvas, hand: &mut Hand) {
        for n in 0..CHANNELS {
            let [x, y, w, h] = CHANNEL;
            let r = c.rect(x + n as f32 * CHANNEL_STEP, y, w, h);
            let lit = (*hand.channel == n).then_some(LED_ACCENT);
            let id = ui.id().with(("lite_piano_channel", n));
            let resp = button(ui, c, r, id, &(n + 1).to_string(), lit);
            let name = hand.slots.slots[n].current();
            let name = name.map_or("no piano", |s| s.title.as_str());
            let tip = format!("Channel {}: {name}", n + 1);
            if resp.on_hover_text(tip).clicked() {
                *hand.channel = n;
            }
        }
    }

    /// Name of the sound, its neighbours, its one or two pianos, and what went wrong.
    fn sound(&mut self, ui: &Ui, c: &Canvas, hand: &mut Hand) {
        let rect = |[x, y, w, h]: [f32; 4]| c.rect(x, y, w, h);
        let channel = *hand.channel;
        let now = hand.slots.slots[channel].current();
        let text = now.map_or("Choose a piano", |s| s.title.as_str());
        let tip = "Click to choose another piano or preset for this channel";
        let name = rect(PIANO_STRIP.name);
        if field(ui, c, name, "piano_name", (text, now.is_none()), tip) {
            hand.sources.show_pianos = true;
        }
        if let Some(forward) = steps(ui, c, &PIANO_STRIP) {
            step(hand, channel, forward);
        }
        for (n, r) in PARTS.into_iter().enumerate() {
            let Some((name, _)) = &hand.slots.slots[channel].pianos[n] else {
                continue;
            };
            let letter = ["A", "B"][n];
            let text = format!("{letter}: {name}");
            let off = !buttons::part_on(hand, n);
            let tip = "The controls on the left change this piano";
            if field(ui, c, rect(r), letter, (&text, off), tip) {
                self.part = n;
            }
            if self.part == n {
                let line = egui::Stroke::new((1.4 * c.u).max(1.0), LED_ACCENT);
                let inside = egui::StrokeKind::Inside;
                c.p.rect_stroke(rect(r), 2.0 * c.u, line, inside);
            }
        }
        let own = &mut hand.slots.slots[channel].error;
        let message = if own.is_some() {
            own
        } else {
            &mut hand.sections.error
        };
        error(ui, c, PIANO_STRIP.error, message);
    }
}

/// Volume, pan and effects send of the channel; `true` when the effects are to be shown.
fn channel_controls(ui: &Ui, c: &Canvas, hand: &mut Hand) -> bool {
    let rect = |[x, y, w, h]: [f32; 4]| c.rect(x, y, w, h);
    let id = |part: &str| ui.id().with(("lite_piano", part));
    let label = |x: f32, y: f32, text: &str| {
        let at = c.rect(x, y, 0.0, 0.0).min;
        c.text(at, Align2::CENTER_CENTER, text, 8.0, DIM);
    };
    let channel = *hand.channel;
    let mut s = hand.slots.slots[channel].strip;
    label(VOLUME[0] + VOLUME[2] * 0.5, 212.0, "VOLUME");
    let percent = format!("Volume of the channel: {:.0} %", s.level * 100.0);
    let volume = rect(VOLUME);
    fader(ui, c, volume, id("volume"), &mut s.level, RACK_LEVEL).on_hover_text(percent);
    label(PAN[0] + PAN[2] * 0.5, 212.0, "PAN");
    let pan = knob(ui, c, rect(PAN), id("pan"), &mut s.pan);
    pan.on_hover_text("Pan\nDouble click: centre");
    let lit = s.fx.then_some(LED_GREEN);
    let fx = button(ui, c, rect(FX), id("fx"), "FX", lit);
    let tip = "Lit: the channel goes through the effects of the pianos; off, it stays dry";
    s.fx ^= fx.on_hover_text(tip).clicked();
    hand.slots.set_strip(channel, s, hand.audio);
    let edit = button(ui, c, rect(EDIT_FX), id("edit"), "EDIT FX", None);
    let effects = edit.on_hover_text("Shows the effects of the pianos");

    let peak = hand.slots.rack.peak(channel);
    meter(c, rect(METER), peak, hand.slots.progress(channel));
    let lines = [
        "Right click or Shift + click on a button:",
        "the function printed below it",
    ];
    for (n, text) in lines.into_iter().enumerate() {
        label(1246.0, 340.0 + 12.0 * n as f32, text);
    }
    effects.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bay::{PIANO, ROOM};
    use egui::{pos2, vec2, Rect};

    #[test]
    fn the_strip_stays_beside_the_bay_and_nothing_overlaps() {
        let left = ROOM[0] + PIANO.area()[2];
        let free = Rect::from_min_max(pos2(left, 60.0), pos2(ROOM[0] + ROOM[2], 402.0));
        let s = PIANO_STRIP;
        let [x, y, w, h] = CHANNEL;
        let last = [x + 7.0 * CHANNEL_STEP, y, w, h];
        let all = [
            CHANNEL, last, s.name, s.error, VOLUME, PAN, FX, EDIT_FX, METER,
        ];
        let all = all.into_iter().chain(PARTS).chain(s.steps).chain(s.key);
        let all: Vec<Rect> = all
            .chain([s.tempo, s.split, s.piano])
            .map(|[x, y, w, h]| Rect::from_min_size(pos2(x, y), vec2(w, h)))
            .collect();
        for (n, a) in all.iter().enumerate() {
            assert!(free.contains_rect(*a), "{a:?}");
            for b in &all[n + 1..] {
                assert!(!a.shrink(0.1).intersects(*b), "{a:?} {b:?}");
            }
        }
    }
}
