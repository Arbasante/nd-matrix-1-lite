//! Draws the organ bay and takes the mouse on it.

use super::{buttons, Organ, LAYERS};
use crate::bay::{self, at, Press};
use crate::effects::paint::Plate;
use egui::{pos2, vec2, Color32, CursorIcon, Id, Rect, Sense, Ui};
use nord_gui::audio::AudioHandle;
use nord_gui::baked::{BakedPanelAssets, BakedPanelLayout};
use nord_gui::style::{LED_ACCENT, LED_OFF_WELL};

const BUTTONS: std::ops::RangeInclusive<usize> = 3..=15;
const LEDS: std::ops::RangeInclusive<usize> = 7..=25;
/// The white caps. ASSUMED: the colours and the way of the caps are those of the full panel
/// (`baked_view.rs`).
const WHITE: [bool; 9] = [false, false, true, true, false, true, false, false, true];
/// Place of a cap that is pushed in and its way out, as parts of the slot.
const WAY: (f32, f32) = (0.20, 0.56);
/// Half the height of a cap in plate pixels.
const CAP: f32 = 31.0;
const FEET: [&str; 9] = [
    "16'", "5 1/3'", "8'", "4'", "2 2/3'", "2'", "1 3/5'", "1 1/3'", "1'",
];

impl Organ {
    /// Draws the bay over the Lite plate `lite` and sends what the user changes. `focus`: the
    /// effects bay edits the organ.
    pub fn show(
        &mut self,
        ui: &Ui,
        lite: Rect,
        l: &BakedPanelLayout,
        focus: bool,
        audio: &AudioHandle,
    ) {
        let before = self.state.clone();
        let assets = BakedPanelAssets::get_or_load(ui.ctx());
        let plate = bay::ORGAN.plate(ui, lite, &assets);
        let peaks = crate::signal::peaks(audio);
        for n in 0..LAYERS {
            let signal = Some(peaks[crate::signal::ORGAN.start + n]);
            if let Some(v) = bay::fader(ui, &plate, n, l, self.state.level(n), signal) {
                *self.state.layer_mut(n).level = v;
            }
        }
        for n in 0..9 {
            self.drawbar(ui, &plate, l, n);
        }
        for b in l.buttons.iter().filter(|b| BUTTONS.contains(&b.index)) {
            let hint = || buttons::tip(&self.state, b.index);
            if let (_, Some(press)) = bay::button(ui, &plate, b, hint) {
                self.press(b.index, press == Press::Second);
            }
        }
        for led in l.leds.iter().filter(|led| LEDS.contains(&led.index)) {
            let on = buttons::led(&self.state, led.index, self.points, focus);
            plate.lamp(led, on.unwrap_or(false));
        }
        for t in l.tris.iter().filter(|t| t.group.starts_with("org-")) {
            plate.tri(t, buttons::tri(&self.state, &t.group, t.tri_idx));
        }
        self.send_changes(&before, audio);
    }

    fn drawbar(&mut self, ui: &Ui, plate: &Plate, l: &BakedPanelLayout, n: usize) {
        let slot = plate.place(at(&l.drawbars[n]));
        // The cap is wider than its slot.
        let hit = slot.expand2(vec2(5.0 * plate.u, 0.0));
        let resp = ui
            .interact(hit, Id::new(("lite_drawbar", n)), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::ResizeVertical);
        let out = self.state.bars()[n].min(8);
        let cap_y = |v: f32| slot.top() + (WAY.0 + v * WAY.1) * slot.height();
        let now = f32::from(out) / 8.0;
        let jump = resp.interact_pointer_pos().and_then(|p| {
            let beside = (p.y - cap_y(now)).abs() > CAP * plate.u;
            let part = ((p.y - slot.top()) / slot.height() - WAY.0) / WAY.1;
            beside.then(|| part.clamp(0.0, 1.0))
        });
        let travel = slot.height() * WAY.1;
        if let Some(v) = bay::pulled(ui, &resp, now, jump, travel) {
            self.state.bars_mut()[n] = (v * 8.0).round() as u8;
        }
        let out = self.state.bars()[n].min(8);
        let name = if WHITE[n] {
            "drawbar_white"
        } else {
            "drawbar_black"
        };
        let centre = pos2(slot.center().x, cap_y(f32::from(out) / 8.0));
        let size = vec2(26.0, 2.0 * CAP) * plate.u;
        let cap = Rect::from_center_size(centre, size);
        let tint = if resp.hovered() || resp.dragged() {
            Color32::WHITE
        } else {
            Color32::from_gray(240)
        };
        plate.assets.paint_sprite(&plate.p, name, cap, tint);
        if let Some(ladder) = l.drawbar_ladders.get(n) {
            let mut lights: Vec<Rect> = ladder.iter().map(|s| plate.place(at(s))).collect();
            lights.sort_by(|a, b| a.top().total_cmp(&b.top()));
            for (k, light) in lights.into_iter().enumerate() {
                let lit = k < usize::from(out);
                let color = if lit { LED_ACCENT } else { LED_OFF_WELL };
                plate.p.rect_filled(light, 0.8, color);
            }
        }
        let text = format!("{}: {out}", FEET[n]);
        if resp.dragged() {
            resp.show_tooltip_text(text);
        } else {
            resp.on_hover_text(text);
        }
    }
}

#[cfg(test)]
mod own_tests {
    use super::*;

    #[test]
    fn the_white_caps_are_the_octaves_of_the_eight_foot() {
        let white: Vec<_> = FEET
            .iter()
            .zip(WHITE)
            .filter(|x| x.1)
            .map(|x| *x.0)
            .collect();
        assert_eq!(white, ["8'", "4'", "2'", "1'"]);
        assert!(0.0 < WAY.0 && WAY.0 < WAY.1 && WAY.1 < 1.0 && CAP > 0.0);
        assert!(BUTTONS.end() < LEDS.end());
    }
}
