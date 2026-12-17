//! The PIANO tab (D316): the Piano bay of the full panel for the channel in the hand.
//!
//! A channel plays one piano or, from a layered preset or a program, two. A and B of the bay are
//! these two; TIMBRE, KB TOUCH, UNISON and so on change the one in the hand only.

mod buttons;
mod strip;

use crate::bay::{self, DialHand, Press};
use crate::groups::neighbour;
use crate::loader::CHANNELS;
use crate::mixer::widgets::Canvas;
use crate::tabs::Hand;
use egui::{Rect, Ui};
use nord_gui::baked::{BakedPanelAssets, BakedPanelLayout};

const BUTTONS: std::ops::RangeInclusive<usize> = 16..=26;
const LEDS: std::ops::RangeInclusive<usize> = 26..=49;
/// First of the two faders, and the MODEL dial, in the lists of the panel picture.
const FADERS: usize = 2;
const DIAL: usize = 2;

/// What the tab remembers between two frames.
#[derive(Default)]
pub struct PianoBay {
    /// Piano A or B of the channel.
    pub part: usize,
    dial: DialHand,
}

impl PianoBay {
    /// Draws the bay over the Lite plate `lite`, whose pixels are those of `c`, and applies what
    /// the user does. `true` when the effects are to be shown.
    pub fn show(
        &mut self,
        ui: &Ui,
        lite: Rect,
        l: &BakedPanelLayout,
        c: &Canvas,
        hand: &mut Hand,
    ) -> bool {
        *hand.channel = (*hand.channel).min(CHANNELS - 1);
        let channel = *hand.channel;
        self.part = self.part.min(hand.slots.parts(channel).max(1) - 1);
        let assets = BakedPanelAssets::get_or_load(ui.ctx());
        let plate = bay::PIANO.plate(ui, lite, &assets);
        for part in 0..2 {
            let now = fader_at(hand, channel, part);
            if let Some(v) = bay::fader(ui, &plate, FADERS + part, l, now, None) {
                move_fader(hand, channel, part, v);
            }
        }
        for k in l.knobs.iter().filter(|k| k.index == DIAL) {
            let r = plate.place([k.x, k.y, k.w, k.h]);
            // The synth has the dials 0 to 2.
            let (resp, steps) = bay::dial(ui, &plate, r, 10 + DIAL, &mut self.dial);
            for _ in 0..steps.abs() {
                step(hand, channel, steps > 0);
            }
            if resp.clicked() {
                hand.sources.show_pianos = true;
            }
            if !resp.dragged() {
                resp.on_hover_text(
                    "Drag or use the wheel: the next or previous sound of the same type\n\
                     Click: the list",
                );
            }
        }
        for b in l.buttons.iter().filter(|b| BUTTONS.contains(&b.index)) {
            let hint = || buttons::tip(hand, self.part, b.index);
            if let (_, Some(press)) = bay::button(ui, &plate, b, hint) {
                self.press(b.index, press == Press::Second, hand);
            }
        }
        for led in l.leds.iter().filter(|led| LEDS.contains(&led.index)) {
            plate.lamp(led, buttons::led(hand, self.part, led.index));
        }
        for t in l.tris.iter().filter(|t| t.group == "pno-cat") {
            plate.tri(t, buttons::type_light(hand, self.part) == Some(t.tri_idx));
        }
        self.strip(ui, c, hand)
    }
}

/// Place of fader A or B: the balance of a layered sound, or the channel fader of a single piano.
fn fader_at(hand: &Hand, channel: usize, part: usize) -> f32 {
    match (hand.slots.balance(channel, part), part) {
        (Some((at, _)), _) => at,
        (None, 0) => hand.slots.slots[channel].strip.level,
        (None, _) => 0.0,
    }
}

fn move_fader(hand: &mut Hand, channel: usize, part: usize, to: f32) {
    if let Some((_, on)) = hand.slots.balance(channel, part) {
        hand.slots.set_balance(channel, part, (to, on), hand.audio);
    } else if part == 0 {
        let mut strip = hand.slots.slots[channel].strip;
        strip.level = to;
        hand.slots.set_strip(channel, strip, hand.audio);
    }
}

/// The sound before or after the one of the channel, in its group of the list.
fn step(hand: &mut Hand, channel: usize, forward: bool) {
    let now = hand.slots.slots[channel].current();
    if let Some(next) = neighbour(&hand.sources.items, now, forward) {
        hand.slots.request(channel, next);
    }
}

#[cfg(test)]
mod bank_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn the_bay_finds_its_buttons_lights_faders_and_dial_in_the_panel_picture() {
        let l = crate::bay::full_layout();
        let buttons = l.buttons.iter().filter(|b| BUTTONS.contains(&b.index));
        assert!(buttons.count() >= 10);
        assert!(l.leds.iter().any(|led| LEDS.contains(&led.index)));
        assert!(l.knobs.iter().any(|k| k.index == DIAL));
        assert!(l.tris.iter().any(|t| t.group == "pno-cat"));
    }
}
