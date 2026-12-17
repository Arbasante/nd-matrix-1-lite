//! Draws the synth bay and takes the mouse on it.

use super::{knobs, lights, show, Synth, SynthState, LAYERS};
use crate::bay::{self, Press, Turn};
use crate::split;
use egui::{Rect, Ui};
use nord_core::cbin::SynthLayerDecoded;
use nord_gui::audio::AudioHandle;
use nord_gui::baked::{BakedPanelAssets, BakedPanelLayout};
use nord_gui::panel::baked_view::paint_synth_display;
use nord_gui::panel::ui_state::Knob;
use nord_panel::behaviour::Trigger;

/// Encoders under the display, then the knobs, in the list of the panel picture.
const DIALS: std::ops::Range<usize> = 4..7;
const FADERS: usize = 4;
const LEDS: std::ops::RangeInclusive<usize> = 78..=141;

/// What the mouse has in hand between two frames.
#[derive(Default)]
pub struct Hands {
    dials: [bay::DialHand; 3],
    /// The faders set the place in the stereo picture.
    pub pan: bool,
}

/// Fader place of a layer: its level, or its pan while the PAN function is on.
fn strip(dec: &SynthLayerDecoded, pan: bool) -> f32 {
    if pan {
        super::pan::fader(dec.pan)
    } else {
        dec.level
    }
}

impl Synth {
    /// Draws the bay over the Lite plate `lite` and sends what the user changes. `focus`: the
    /// effects bay edits the layer in the hand.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        lite: Rect,
        l: &BakedPanelLayout,
        focus: bool,
        audio: &AudioHandle,
    ) {
        let before = self.state.clone();
        let assets = BakedPanelAssets::get_or_load(ui.ctx());
        let plate = bay::SYNTH.plate(ui, lite, &assets);
        let peaks = crate::signal::peaks(audio);
        for n in 0..LAYERS {
            let now = strip(self.state.layer(n), self.view.pan);
            let signal = Some(peaks[crate::signal::SYNTH.start + n]);
            if let Some(v) = bay::fader(ui, &plate, FADERS + n, l, now, signal) {
                let pan = self.view.pan;
                let dec = self.state.layer_mut(n);
                if pan {
                    dec.pan = super::pan::from_fader(v);
                } else {
                    dec.level = v;
                }
            }
        }
        if let Some(oled) = l.oleds.get("synth") {
            let glass = plate.place(bay::at(oled));
            paint_synth_display(&plate.p, glass, &mut self.ui, None);
        }
        for k in &l.knobs {
            let r = plate.place([k.x, k.y, k.w, k.h]);
            if DIALS.contains(&k.index) {
                self.dial(ui, &plate, r, k.index - DIALS.start);
            } else if let Some(which) = knobs::knob(k.index) {
                let dec = self.state.layer(self.state.focus);
                let (now, hint) = (knobs::place(dec, which), knobs::text(dec, which));
                let hint = match which {
                    Knob::LfoRate | Knob::ArpRate => {
                        format!("{hint}\nShift + turn: follow the Master Clock")
                    }
                    _ => hint,
                };
                if let Some(turn) = bay::knob(ui, &plate, r, k.index, now, &hint) {
                    let shift = ui.input(|i| i.modifiers.shift);
                    self.turn(which, turn, now, shift);
                }
            }
        }
        for b in l.buttons.iter().filter(|b| (54..=77).contains(&b.index)) {
            let (state, display) = (&self.state, &self.ui);
            let hint = || lights::tip(state, display, b.index);
            let (resp, press) = bay::button(ui, &plate, b, hint);
            if b.index == 56 && resp.hovered() {
                let (shift, wheel) = ui.input(|i| {
                    (
                        i.modifiers.shift,
                        i.raw_scroll_delta.x + i.raw_scroll_delta.y,
                    )
                });
                if shift && wheel != 0.0 {
                    let up = if wheel > 0.0 { 1 } else { -1 };
                    self.operate(|s| {
                        s.pstick_range_step(up);
                    });
                }
            }
            if let Some(press) = press {
                self.press(b.index, press == Press::Second);
            }
        }
        for led in l.leds.iter().filter(|led| LEDS.contains(&led.index)) {
            let on = match led.index {
                78 => Some(focus),
                n => lights::led(&self.state, &self.ui, n, self.points),
            };
            plate.lamp(led, on.unwrap_or(false));
        }
        self.send_changes(&before, audio);
    }

    fn dial(&mut self, ui: &Ui, plate: &crate::effects::paint::Plate, r: Rect, n: usize) {
        let shift = ui.input(|i| i.modifiers.shift);
        let (resp, steps) = bay::dial(ui, plate, r, n, &mut self.view.dials[n]);
        if steps != 0 {
            self.operate(|s| s.turn_dial(n, steps, shift));
        }
        if !resp.dragged() {
            resp.on_hover_text("Drag or use the wheel: changes what the display shows above it");
        }
    }

    /// Follows a knob. With `shift` the two RATE knobs switch to the Master Clock and back.
    pub fn turn(&mut self, k: Knob, turn: Turn, now: f32, shift: bool) {
        let clock = matches!(k, Knob::LfoRate | Knob::ArpRate);
        match turn {
            Turn::To(v) if shift && clock => {
                if (v - now).abs() > 1e-4 {
                    self.operate(|s| s.rate_clock_sync(k, v > now));
                }
            }
            Turn::To(v) => self.edit(knobs::group(k), |dec| knobs::set(dec, k, v)),
            Turn::Reset => {
                let start = knobs::place(&SynthLayerDecoded::default(), k);
                self.edit(knobs::group(k), |dec| knobs::set(dec, k, start));
            }
        }
    }

    /// Presses button `index` of the picture; `second` is the function below it.
    pub fn press(&mut self, index: usize, second: bool) {
        match (index, second) {
            (55, true) => self.operate(|s| s.sustped ^= true),
            (56, true) => self.operate(|s| s.pstick ^= true),
            (57, true) => self.view.pan ^= true,
            (55..=57, false) => {
                let (i, s) = (index - 55, &mut self.state);
                if s.focus != i {
                    s.focus = i;
                    s.layer_mut(i).enabled = true;
                } else {
                    s.layer_mut(i).enabled ^= true;
                }
                self.refresh();
            }
            (60 | 61, true) => {
                let points = self.zone_points();
                let zone = &mut self.state.more[self.state.focus].zone;
                *zone = split::next_zone(*zone, index == 61, points);
                self.refresh();
            }
            (lights::FILTER_ON, _) => {
                let on = !self.state.layer(self.state.focus).filter_on;
                let group = knobs::group(Knob::FilterFreq);
                self.edit(group, |dec| dec.filter_on = on);
            }
            (62, true) => {}
            (lights::ON, true) => {
                self.state.on = true;
                self.solo ^= true;
                self.refresh();
            }
            _ => {
                let Some(b) = lights::button(index) else {
                    return;
                };
                let how = if second {
                    Trigger::Shifted
                } else {
                    Trigger::Primary
                };
                self.operate(|s| s.press(b, how));
                if !self.state.on {
                    self.solo = false;
                }
            }
        }
    }

    /// Points a part of the keyboard is chosen on; with the split off, those it will have.
    fn zone_points(&mut self) -> [bool; 3] {
        if self.points.contains(&true) {
            self.points
        } else {
            self.wants_split = true;
            split::MIDDLE_ONLY
        }
    }

    /// The faders show the pan of the layers.
    pub fn shows_pan(&self) -> bool {
        self.view.pan
    }
}

/// Name of the wave or sample of a layer, for the line below the bay.
pub fn source_name(s: &SynthState, i: usize) -> String {
    let shown = show::shown(s.layer(i), &s.more[i], &Default::default());
    if shown.sample_mode {
        let sample = s.more[i].sample.as_ref();
        return sample.map_or("no sample".to_string(), |p| p.title.clone());
    }
    shown.wave_name().to_string()
}

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn a_fader_shows_the_level_or_with_pan_the_pan() {
        let mut dec = SynthState::default().layer(0).clone();
        dec.level = 0.7;
        dec.pan = super::super::pan::from_fader(0.25);
        assert_eq!(strip(&dec, false), 0.7);
        assert!((strip(&dec, true) - 0.25).abs() < 1e-6);
    }
}
