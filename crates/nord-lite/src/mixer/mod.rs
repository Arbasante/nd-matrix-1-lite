//! The LIVE mixer (D308, D316, D324): eight channels and the organ, for playing. A channel plays a
//! piano, a sample, a program's piano and synth, or the synth; one channel at a time holds the synth.
//! What a sound is made of is edited in its tab.
//!
//! Top to bottom a column has a pan knob and a level meter (the pianos), the volume fader with its
//! five buttons (M mute, S solo, FX through the layer effects, up and down to the sound before and
//! after in the same group of the list, D313) and the name of its sound, which opens the list.
//! Any click on a piano column selects it for the PIANO tab; a click on a title opens the tab.
//!
//! ASSUMED: the arrangement follows the picture of a MIDI mixer controller the user gave as the
//! model; the sizes are a layout choice, checked by the tests here and on `--screenshot`.

mod bank_row;
mod column;
mod name;
mod patch_list;
pub mod picker;
mod place_tabs;
mod section;
mod synth_strip;
pub mod widgets;

use crate::groups::neighbour;
use crate::layout::{LITE_W, MIXER_W, MIXER_X};
use crate::loader::CHANNELS;
use crate::patches::PatchKind;
use crate::slots::Slots;
use crate::strip::Strip;
use crate::tabs::{Hand, Tab};
pub use bank_row::{BankPress, BankView};
use column::{Column, Switches, FADER, METER, NAME, PAN, STRIP_W};
use egui::{Align2, Rect, Ui};
use name::name_plate;
use nord_core::engine::RACK_LEVEL;
use picker::Picker;
use widgets::{fader, knob, meter, Canvas, DIM, INK};

/// Mixer state of the window.
#[derive(Default)]
pub struct Mixer {
    picker: Option<Picker>,
    /// Column the list was opened from.
    from: usize,
    /// The banks as the window sees them, and the bank button pressed for it (D325).
    pub banks: BankView,
    pub pressed: Option<BankPress>,
}

impl Mixer {
    /// Opens the piano list of `channel`.
    pub fn open_list(&mut self, channel: usize) {
        self.picker = Some(Picker::new(channel));
        self.from = channel;
    }

    /// Closes the list.
    pub fn close_list(&mut self) {
        self.picker = None;
    }

    /// Draws the mixer over the panel at `plate` and applies what the user does. Returns the tab
    /// that is to open.
    pub fn show(&mut self, ui: &mut Ui, plate: Rect, hand: &mut Hand) -> Option<Tab> {
        if let Some(kind) = hand.sources.show.take() {
            self.picker = Some(Picker::with_page(*hand.channel, kind));
            self.from = *hand.channel;
        }
        if std::mem::take(&mut hand.sources.show_pianos) {
            self.open_list(*hand.channel);
        }
        let c = Canvas {
            p: ui.painter().clone(),
            origin: plate.min,
            u: plate.width() / LITE_W,
        };
        header(&c, hand.slots, self.banks.current);
        let mut anchor = None;
        let mut open = None;
        for i in 0..CHANNELS {
            let name = self.channel(ui, &c, i, hand, &mut open);
            anchor = anchor.or((self.from == i).then_some(name));
        }
        let n = section::ORGAN;
        let done = section::show(ui, &c, hand);
        if done.list {
            let was_open = self.picker.take().is_some() && self.from == n;
            if !was_open {
                self.picker = Some(Picker::with_page(*hand.channel, PatchKind::Organ));
                self.from = n;
            }
        }
        open = open.or(done.open);
        anchor = anchor.or(done.name.filter(|_| self.from == n));
        // After the panels of the columns, which would take their clicks.
        for n in 0..=CHANNELS {
            self.pressed = self.pressed.or(bank_row::show(ui, &c, n, &self.banks));
        }
        if let (Some(p), Some(anchor)) = (&mut self.picker, anchor) {
            let channel = p.channel;
            p.synth_here = hand.sections.synth_at == Some(channel);
            let place = |slots: &Slots| {
                let now = slots.slots[channel].current();
                now.map(|s| s.location.clone())
            };
            let before = place(hand.slots);
            if !p.show(ui.ctx(), anchor, hand.sources, hand.slots, hand.audio) {
                self.picker = None;
            }
            let after = place(hand.slots);
            // A piano that was chosen is shown where it can be edited; on the synth's channel it
            // takes the synth's place (D324).
            if after.is_some() && after != before {
                open = Some(Tab::Piano);
                if hand.sections.synth_at == Some(channel) {
                    hand.sections.empty(PatchKind::Synth, hand.audio);
                }
            }
        }
        open
    }

    /// Draws channel `i` and returns the place of its name plate.
    fn channel(
        &mut self,
        ui: &Ui,
        c: &Canvas,
        i: usize,
        hand: &mut Hand,
        open: &mut Option<Tab>,
    ) -> Rect {
        let col = Column { ui, c, n: i };
        let mut s: Strip = hand.slots.slots[i].strip;
        let chosen = *hand.channel == i;
        let synth = hand.sections.synth_at == Some(i);
        let back = col.panel(chosen);
        let title = if synth {
            col.title(&format!("{} SYNTH", i + 1), (8.0, STRIP_W - 4.0), chosen)
        } else {
            col.title(&(i + 1).to_string(), (11.0, 12.0), chosen)
        };
        if synth {
            synth_strip::gain_knob(ui, c, &col, hand);
        }

        let r = col.rect(synth_strip::pan_x(synth), PAN, PAN.1);
        let pan = knob(ui, c, r, col.id("pan"), &mut s.pan);
        let side = match (s.pan * 100.0).round() as i32 {
            0 => "centre".to_string(),
            p if p < 0 => format!("{} % left", -p),
            p => format!("{p} % right"),
        };
        pan.on_hover_text(format!("Pan: {side}\nDouble click: centre"));
        let r = col.rect(4.0, METER, STRIP_W - 8.0);
        let peak = if synth {
            synth_strip::peak(hand, i)
        } else {
            hand.slots.rack.peak(i)
        };
        meter(c, r, peak, hand.slots.progress(i));
        let r = col.rect(4.0, FADER, 20.0);
        let percent = format!("Volume: {:.0} %", s.level * 100.0);
        fader(ui, c, r, col.id("fader"), &mut s.level, RACK_LEVEL).on_hover_text(percent);

        let hit = col.buttons(&Switches {
            mute: s.muted(),
            solo: s.solo,
            fx: s.fx,
            fx_tip: "Effects: lit, the channel goes through the effects; off, it stays dry",
        });
        s.mute ^= hit.mute;
        s.solo ^= hit.solo;
        s.fx ^= hit.fx;
        if synth && hit.fx {
            synth_strip::set_fx(hand, s.fx);
        }

        let r = col.rect(2.5, NAME, STRIP_W - 5.0);
        let slot = &hand.slots.slots[i];
        let named = if synth {
            let (text, ink, tip) = synth_strip::plate_text(&hand.sections.synth.state, slot);
            name::plate(ui, c, r, col.id("name"), (&text, ink), tip)
        } else {
            name_plate(ui, c, r, col.id("name"), slot)
        };
        // Any touch of a channel selects it, so the PIANO tab always shows the one in hand.
        let touched = s != hand.slots.slots[i].strip;
        if touched || named || title || hit.step.is_some() || back.clicked() {
            *hand.channel = i;
        }
        if title {
            *open = Some(if synth { Tab::Synth } else { Tab::Piano });
        }
        hand.slots.set_strip(i, s, hand.audio);
        if let (true, Some(forward)) = (synth, hit.step) {
            hand.sections.step(PatchKind::Synth, forward, hand.sources);
        } else if let Some(forward) = hit.step {
            let now = hand.slots.slots[i].current();
            if let Some(next) = neighbour(&hand.sources.items, now, forward) {
                hand.slots.request(i, next);
            }
        }
        if named {
            let was_open = self.picker.take().is_some() && self.from == i;
            if !was_open {
                self.open_list(i);
            }
        }
        r
    }
}

/// The bay header: its name, how many sounds are loaded and the memory the pianos take.
fn header(c: &Canvas, slots: &Slots, bank: usize) {
    let left = c.rect(MIXER_X + 12.0, 46.0, 0.0, 0.0).min;
    c.text(
        left,
        Align2::LEFT_CENTER,
        &format!("LIVE   BANK {}", bank + 1),
        16.0,
        INK,
    );
    let n = slots.slots.iter().filter(|s| s.loaded.is_some()).count();
    let mb = slots.loader.bytes() / 1_000_000;
    let text = format!("{n} / {CHANNELS} PIANOS    {mb} MB");
    let at = c.rect(MIXER_X + MIXER_W - 12.0, 46.0, 0.0, 0.0).min;
    c.text(at, Align2::RIGHT_CENTER, &text, 8.0, DIM);
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn the_list_opens_at_its_channel_and_closes() {
        let mut m = Mixer::default();
        m.open_list(3);
        assert!(m.picker.is_some());
        assert_eq!(m.from, 3);
        m.close_list();
        assert!(m.picker.is_none());
    }
}
