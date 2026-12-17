//! The Layer Effects bay of the Lite panel (D309).
//!
//! The shared picture panel sends the bare knob positions (0 to 1) as milliseconds, hertz and
//! decibels and keeps its lights apart from the engine, so a delay was always 20 ms long. Here the
//! controls work on [`ChainUi`], the tested model of one effects chain that the drawn panel of the
//! full application uses: values in engine units, and lights that are read from the same state.

pub mod focus;
mod knobs;
pub(crate) mod paint;
mod switches;

use crate::layout::{EffectControls, LITE_W};
use egui::{CursorIcon, Id, Rect, Response, Sense, Ui, Vec2};
use focus::{Chains, CHAINS, PIANO, SLOTS, SYNTH};
use nord_gui::audio::{AudioCommand, AudioHandle};
use nord_gui::baked::BakedPanelAssets;
use nord_gui::panel::ui_state::fx::{ChainUi, TapTempo};
use paint::Plate;

/// Size of the part of a knob that takes the mouse, in plate pixels.
const KNOB_HIT: f32 = 34.0;
/// Turn per point of mouse travel and per point of wheel travel, as in the full panel.
const DRAG: f32 = 0.007;
const WHEEL: f32 = 0.0018;

/// A knob in the hand: which, its second function or not, and its place.
struct Held {
    knob: usize,
    alt: bool,
    at: f32,
}

pub struct Effects {
    /// Settings of every chain, in the order of `focus.rs`.
    pub chains: Chains,
    /// The chain the bay shows and edits.
    pub focus: usize,
    /// An edit of one synth chain goes to all three.
    pub group: bool,
    controls: EffectControls,
    tap: TapTempo,
    /// SHIFT was pressed on the panel: the next press or turn uses the second function.
    shift: bool,
    held: Option<Held>,
}

impl Effects {
    /// The bay with the settings `chains`, which the engine gets at once.
    pub fn new(chains: Chains, controls: EffectControls, audio: &AudioHandle) -> Self {
        let bay = Self {
            chains,
            focus: PIANO,
            group: false,
            controls,
            tap: TapTempo::default(),
            shift: false,
            held: None,
        };
        bay.resend(audio);
        bay
    }

    /// Sends every setting to an engine in its start state.
    pub fn resend(&self, audio: &AudioHandle) {
        (0..CHAINS).for_each(|n| self.resend_one(n, audio));
    }

    /// Sends every setting of chain `n`, which a section preset has just set by itself.
    pub fn resend_one(&self, n: usize, audio: &AudioHandle) {
        for edit in self.chains[n].all_edits(SLOTS[n]) {
            audio.send_command(AudioCommand::Fx(edit));
        }
    }

    /// Puts every control of chain `n` where `chain` has it.
    pub fn set(&mut self, n: usize, chain: ChainUi, audio: &AudioHandle) {
        self.chains[n] = chain;
        self.resend_one(n, audio);
    }

    /// Draws the bay over the panel at `plate` and applies what the user does.
    pub fn show(&mut self, ui: &Ui, plate: Rect, audio: &AudioHandle) {
        let before = self.chains.clone();
        let assets = BakedPanelAssets::get_or_load(ui.ctx());
        let plate = Plate {
            p: ui.painter().clone(),
            assets: &assets,
            rect: plate,
            u: plate.width() / LITE_W,
        };
        let (now_ms, key) = ui.input(|i| ((i.time * 1000.0) as u32, i.modifiers.shift));
        let alt = key || self.shift;
        self.knobs(ui, &plate, alt);
        self.buttons(ui, &plate, alt, now_ms);
        for led in &self.controls.leds {
            let focus = self.focus_led(led.index);
            let on = focus.or_else(|| switches::led(self.chain(), led.index, now_ms));
            plate.lamp(led, on.unwrap_or(false));
        }
        for t in &self.controls.tris {
            let on = switches::tri(self.chain(), &t.group, t.tri_idx);
            plate.tri(t, on);
        }
        self.link(&before);
        self.send_changes(&before, audio);
    }

    /// Tells the engine what differs from `before`.
    fn send_changes(&self, before: &Chains, audio: &AudioHandle) {
        for ((now, before), slot) in self.chains.iter().zip(before).zip(SLOTS) {
            if now == before {
                continue;
            }
            let edits = now.all_edits(slot).into_iter().zip(before.all_edits(slot));
            for (new, old) in edits {
                if new != old {
                    audio.send_command(AudioCommand::Fx(new));
                }
            }
        }
    }

    /// With GROUP on, the synth chains take over what the one in the hand became.
    fn link(&mut self, before: &Chains) {
        let f = self.focus;
        if self.group && SYNTH.contains(&f) && self.chains[f] != before[f] {
            let chain = self.chains[f].clone();
            SYNTH.for_each(|n| self.chains[n] = chain.clone());
        }
    }

    /// The chain in the hand.
    pub fn chain(&self) -> &ChainUi {
        &self.chains[self.focus]
    }

    fn chain_mut(&mut self) -> &mut ChainUi {
        &mut self.chains[self.focus]
    }

    fn knobs(&mut self, ui: &Ui, plate: &Plate, alt: bool) {
        for n in 0..self.controls.knobs.len() {
            let k = &self.controls.knobs[n];
            let (knob, r) = (k.index, plate.place([k.x, k.y, k.w, k.h]));
            let hit = Rect::from_center_size(r.center(), Vec2::splat(KNOB_HIT * plate.u));
            let id = Id::new(("lite_fx_knob", knob));
            let resp = ui
                .interact(hit, id, Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::ResizeVertical);
            let alt = self.turn(ui, knob, &resp, alt);
            let hot = resp.hovered() || resp.dragged();
            plate.knob(r, knobs::position(self.chain_mut(), knob, alt), hot);
            if !hot {
                continue;
            }
            let text = knobs::readout(self.chain_mut(), knob, alt);
            if resp.dragged() {
                resp.show_tooltip_text(text);
            } else {
                let second = knobs::second(self.chain(), knob);
                let more = second.map_or(String::new(), |s| format!("\n{s}"));
                resp.on_hover_text(format!("{text}{more}\nDouble click: reset"));
            }
        }
    }

    /// Follows the mouse on `knob`; returns whether it shows its second function.
    fn turn(&mut self, ui: &Ui, knob: usize, resp: &Response, alt: bool) -> bool {
        if resp.double_clicked() {
            let start = knobs::position(&mut ChainUi::default(), knob, alt);
            knobs::set(self.chain_mut(), knob, alt, start);
            self.shift = false;
            return false;
        }
        if resp.drag_started() {
            let at = knobs::position(self.chain_mut(), knob, alt);
            self.held = Some(Held { knob, alt, at });
        }
        if let Some(held) = self.held.as_mut().filter(|h| h.knob == knob) {
            let alt = held.alt;
            if resp.dragged() {
                held.at = (held.at - resp.drag_delta().y * DRAG).clamp(0.0, 1.0);
                let at = held.at;
                knobs::set(self.chain_mut(), knob, alt, at);
            } else {
                self.held = None;
                self.shift = false;
            }
            return alt;
        }
        let wheel = if resp.hovered() {
            ui.input(|i| i.smooth_scroll_delta.y)
        } else {
            0.0
        };
        if wheel != 0.0 {
            let at = knobs::position(self.chain_mut(), knob, false) + wheel * WHEEL;
            knobs::set(self.chain_mut(), knob, false, at);
            return false;
        }
        alt && resp.hovered()
    }

    fn buttons(&mut self, ui: &Ui, plate: &Plate, alt: bool, now_ms: u32) {
        for n in 0..self.controls.buttons.len() {
            let b = &self.controls.buttons[n];
            let index = b.index;
            let r = plate.place([b.x, b.y, b.w, b.h]);
            let id = Id::new(("lite_fx_button", b.index));
            let resp = ui
                .interact(r, id, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let latched = index == switches::SHIFT && self.shift;
            let down = resp.is_pointer_button_down_on() || latched;
            plate.button(b, r, resp.hovered(), down);
            let second = resp.secondary_clicked();
            if index == switches::SHIFT {
                self.shift ^= resp.clicked();
            } else if resp.clicked() || second {
                let alt = alt || second;
                if focus::BUTTONS.contains(&index) {
                    self.press_focus(index, alt);
                } else {
                    let chain = &mut self.chains[self.focus];
                    switches::press(chain, index, alt, &mut self.tap, now_ms);
                }
                self.shift = false;
            }
            if resp.hovered() {
                let tip = self.focus_tip(index);
                resp.on_hover_text(tip.unwrap_or_else(|| switches::tip(self.chain(), index)));
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod send_tests {
    use super::*;

    #[test]
    fn only_what_changed_goes_to_the_engine() {
        let (audio, rx) = AudioHandle::new();
        let controls = crate::plate::effect_controls();
        let mut fx = Effects::new(Chains::default(), controls, &audio);
        assert!(
            rx.try_iter().count() > 5 * 30,
            "the whole chain at the start"
        );
        let before = fx.chains.clone();
        fx.send_changes(&before, &audio);
        assert_eq!(rx.try_iter().count(), 0);
        fx.chains[PIANO].feedback = 0.6;
        fx.send_changes(&before, &audio);
        assert_eq!(rx.try_iter().count(), 1);
    }
}
