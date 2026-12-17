//! The RELEASE knob: how long the notes of all channels ring on after their keys are lifted (D310).
//!
//! The full panel has no such knob. It stands in the free part of the FX FOCUS strip and looks like
//! its neighbours.

use crate::effects::paint::Plate;
use crate::layout::LITE_W;
use crate::slots::Slots;
use egui::{vec2, Align2, Color32, CursorIcon, FontId, Id, Rect, Sense, Stroke, Ui, Vec2};
use nord_gui::audio::AudioHandle;
use nord_gui::baked::BakedPanelAssets;

/// Centre of the knob in plate pixels: the header of the mixer, whose pianos it is for, and its
/// size against the other knobs. ASSUMED: a layout choice, checked by eye on `--screenshot`.
const CENTRE: Vec2 = Vec2::new(470.0, 45.0);
const SCALE: f32 = 0.6;
/// Size of the part that takes the mouse.
const HIT: f32 = 24.0;
/// Turn per point of mouse travel and per point of wheel travel, as the other knobs.
const DRAG: f32 = 0.007;
const WHEEL: f32 = 0.0018;
/// Time constants just above 0 and at the right end. ASSUMED: from the piano's own release (0.08 s)
/// to a fade of about half a minute, which sounds like a held sustain pedal.
const RANGE_S: (f32, f32) = (0.08, 4.0);

/// Release time constant in seconds at knob place `0..=1`; 0 is the piano's own release.
pub fn seconds(at: f32) -> f32 {
    let (lo, hi) = RANGE_S;
    if at <= 0.0 {
        0.0
    } else {
        lo * (hi / lo).powf(at.min(1.0))
    }
}

/// `Release: 4.0 s`, the time to fade by 60 dB.
fn readout(at: f32) -> String {
    if at <= 0.0 {
        return "Release: natural".into();
    }
    format!("Release: {:.1} s", seconds(at) * 1000.0f32.ln())
}

/// Draws the knob over the panel at `plate` and applies a turn.
pub fn show(ui: &Ui, plate: Rect, slots: &mut Slots, audio: &AudioHandle) {
    let assets = BakedPanelAssets::get_or_load(ui.ctx());
    let u = plate.width() / LITE_W;
    let plate = Plate {
        p: ui.painter().clone(),
        assets: &assets,
        rect: plate,
        u: u * SCALE,
    };
    let r = Rect::from_center_size(plate.rect.min + CENTRE * u, Vec2::splat(HIT * u));
    let resp = ui
        .interact(r, Id::new("lite_release"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    let mut at = slots.release;
    if resp.double_clicked() {
        at = 0.0;
    } else if resp.dragged() {
        at -= resp.drag_delta().y * DRAG;
    } else if resp.hovered() {
        at += ui.input(|i| i.smooth_scroll_delta.y) * WHEEL;
    }
    slots.set_release(at.clamp(0.0, 1.0), audio);

    print(&plate, r);
    plate.knob(r, slots.release, resp.hovered() || resp.dragged());
    let text = readout(slots.release);
    if resp.dragged() {
        resp.show_tooltip_text(text);
    } else {
        let tip = "How long the notes ring on after the keys are lifted, like a sustain pedal \
                   that lifts by itself.\nDouble click: natural";
        resp.on_hover_text(format!("{text}\n{tip}"));
    }
}

/// Scale and name.
fn print(plate: &Plate, r: Rect) {
    let u = plate.u;
    let white = Color32::from_gray(235);
    for k in 0..=10 {
        let a = (-135.0 + 27.0 * k as f32).to_radians();
        let dir = vec2(a.sin(), -a.cos());
        let tick = [r.center() + dir * 16.5 * u, r.center() + dir * 19.0 * u];
        let line = Stroke::new((0.8 * u).max(0.6), white);
        plate.p.line_segment(tick, line);
    }
    let at = r.center() - vec2(26.0 * u, 0.0);
    let font = FontId::proportional(13.0 * u);
    let align = Align2::RIGHT_CENTER;
    plate.p.text(at, align, "RELEASE", font, white);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::lite_h;
    use egui::{Event, PointerButton, Pos2};
    use nord_core::render_opts::FirmwareOptions;

    #[test]
    fn the_scale_runs_from_natural_to_half_a_minute() {
        assert_eq!((seconds(0.0), seconds(1.0)), (0.0, 4.0));
        assert!(
            (seconds(0.001) - 0.08).abs() < 0.001,
            "no jump at the start"
        );
        assert_eq!(readout(0.0), "Release: natural");
        assert_eq!(readout(1.0), "Release: 27.6 s");
    }

    #[test]
    fn a_drag_turns_the_knob_up_and_a_double_click_resets_it() {
        let ctx = egui::Context::default();
        let (audio, _rx) = AudioHandle::new();
        let mut slots = Slots::new(FirmwareOptions::default());
        let plate = Rect::from_min_size(Pos2::ZERO, vec2(LITE_W, lite_h()));
        let at = CENTRE.to_pos2();
        let mut time = 0.0;
        let mut frame = |slots: &mut Slots, events: Vec<Event>| {
            time += 0.05;
            let input = egui::RawInput {
                screen_rect: Some(plate),
                time: Some(time),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| show(ui, plate, slots, &audio));
            });
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&mut slots, vec![Event::PointerMoved(at)]);
        frame(&mut slots, vec![button(at, true)]);
        let up = at - vec2(0.0, 100.0);
        frame(&mut slots, vec![Event::PointerMoved(up)]);
        frame(&mut slots, vec![button(up, false)]);
        assert!((slots.release - 0.7).abs() < 0.01, "{}", slots.release);
        frame(&mut slots, vec![Event::PointerMoved(at)]);
        for pressed in [true, false, true, false] {
            frame(&mut slots, vec![button(at, pressed)]);
        }
        assert_eq!(slots.release, 0.0);
    }
}
