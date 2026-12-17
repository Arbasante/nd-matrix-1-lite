//! The buttons and lights of ROTARY SPEAKER on the master strip. The DRIVE knob beside them stays
//! with the shared panel.

use super::{buttons, Organ};
use crate::bay::{self, Press};
use crate::effects::paint::Plate;
use crate::layout::{MasterControls, LITE_W};
use egui::{Rect, Ui};
use nord_gui::audio::AudioHandle;
use nord_gui::baked::BakedPanelAssets;

impl Organ {
    /// Draws the buttons over the Lite plate `lite` and sends what the user changes.
    pub fn show_rotary(&mut self, ui: &Ui, lite: Rect, c: &MasterControls, audio: &AudioHandle) {
        let before = self.state.clone();
        let assets = BakedPanelAssets::get_or_load(ui.ctx());
        let plate = Plate {
            p: ui.painter().clone(),
            assets: &assets,
            rect: lite,
            u: lite.width() / LITE_W,
        };
        for b in &c.buttons {
            let hint = || buttons::tip(&self.state, b.index);
            if let (_, Some(press)) = bay::button(ui, &plate, b, hint) {
                self.press(b.index, press == Press::Second);
            }
        }
        for led in &c.leds {
            let on = buttons::led(&self.state, led.index, self.points, false);
            plate.lamp(led, on.unwrap_or(false));
        }
        self.send_changes(&before, audio);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bay::desk::Desk;
    use egui::pos2;
    use nord_gui::audio::{AudioCommand, OrganEdit};

    #[test]
    fn the_three_buttons_reach_the_engine() {
        let (audio, rx) = AudioHandle::new();
        let controls = crate::plate::master_controls();
        assert_eq!(controls.buttons.len(), 3);
        let (mut organ, mut desk) = (Organ::default(), Desk::default());
        let spots: Vec<_> = controls
            .buttons
            .iter()
            .map(|b| {
                let lite = Desk::lite();
                pos2(
                    (b.x + b.w * 0.5) * lite.width(),
                    (b.y + b.h * 0.5) * lite.height(),
                )
            })
            .collect();
        let mut show = |ui: &mut Ui, lite: Rect| organ.show_rotary(ui, lite, &controls, &audio);
        for at in &spots {
            for right in [false, true] {
                desk.click(*at, right, &mut show);
            }
        }
        let sent: Vec<OrganEdit> = rx
            .try_iter()
            .filter_map(|c| match c {
                AudioCommand::Organ(e) => Some(e),
                _ => None,
            })
            .collect();
        let has = |f: fn(&OrganEdit) -> bool| sent.iter().any(f);
        assert!(has(|e| matches!(e, OrganEdit::RotaryOrgan(_))));
        assert!(has(|e| *e == OrganEdit::CloseMic(true)));
        assert!(has(|e| *e == OrganEdit::RotaryAngle { wide: false }));
        assert!(has(|e| matches!(
            e,
            OrganEdit::Rotary {
                stop_mode: true,
                ..
            }
        )));
        assert!(has(|e| matches!(e, OrganEdit::Rotary { fast: true, .. })));
    }
}
