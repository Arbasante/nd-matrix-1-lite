//! Knob, fader, buttons and meter of the mixer, painted over the plate.

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui,
};
use nord_gui::style::{LED_ACCENT, LED_AMBER, LED_GREEN, LED_OFF_WELL, OLED_BG};

pub const INK: Color32 = Color32::from_rgb(232, 236, 240);
pub const DIM: Color32 = Color32::from_rgb(150, 166, 190);
pub const RED: Color32 = Color32::from_rgb(255, 92, 84);
const BEVEL: Color32 = Color32::from_rgb(70, 88, 120);
const CAP: Color32 = Color32::from_rgb(207, 200, 181);
/// Height of the fader cap relative to its track.
const CAP_H: f32 = 0.13;
/// Lowest level the meter shows, in dB. ASSUMED: a usual range for a small meter.
const FLOOR_DB: f32 = -48.0;

/// The plate on screen: plate pixels (1x) to points.
#[derive(Clone)]
pub struct Canvas {
    pub p: Painter,
    pub origin: Pos2,
    /// Points per plate pixel.
    pub u: f32,
}

impl Canvas {
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.origin + vec2(x, y) * self.u, vec2(w, h) * self.u)
    }

    pub fn text(&self, at: Pos2, align: Align2, text: &str, size: f32, color: Color32) {
        self.p
            .text(at, align, text, FontId::proportional(size * self.u), color);
    }

    fn line(&self, width: f32, color: Color32) -> Stroke {
        Stroke::new((width * self.u).max(0.7), color)
    }

    /// A sunken dark field.
    pub fn well(&self, r: Rect, edge: Color32) {
        self.p.rect_filled(r, 2.0 * self.u, OLED_BG);
        let line = self.line(0.8, edge);
        self.p
            .rect_stroke(r, 2.0 * self.u, line, StrokeKind::Inside);
    }
}

/// Pan knob, `-1..=1`; a double click centres it.
pub fn knob(ui: &Ui, c: &Canvas, r: Rect, id: egui::Id, value: &mut f32) -> Response {
    let resp = ui
        .interact(r, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    if clicked_twice(ui, &resp) {
        *value = 0.0;
    } else if resp.dragged() {
        let d = resp.drag_delta();
        // The whole range in about 100 points, up or to the right.
        *value = (*value + (d.x - d.y) / 50.0).clamp(-1.0, 1.0);
    }
    let (centre, radius) = (r.center(), r.width() * 0.5);
    // 270 degrees of travel, centre up.
    let dir = |v: f32| {
        let a = v * 0.75 * std::f32::consts::PI;
        vec2(a.sin(), -a.cos())
    };
    for v in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
        let (a, b) = (radius * 1.12, radius * 1.3);
        let tick = [centre + dir(v) * a, centre + dir(v) * b];
        c.p.line_segment(tick, c.line(0.9, DIM));
    }
    let shadow = centre + vec2(0.0, 1.2 * c.u);
    c.p.circle_filled(shadow, radius, Color32::from_black_alpha(140));
    c.p.circle_filled(centre, radius, Color32::from_rgb(20, 27, 40));
    let face = if resp.hovered() || resp.dragged() {
        Color32::from_rgb(62, 78, 106)
    } else {
        Color32::from_rgb(48, 62, 86)
    };
    c.p.circle_filled(centre, radius * 0.82, face);
    let hand = [
        centre + dir(*value) * radius * 0.25,
        centre + dir(*value) * radius * 0.78,
    ];
    c.p.line_segment(hand, c.line(1.8, INK));
    resp
}

/// A double click on `resp` itself. egui also counts two quick clicks on different controls as one,
/// which would reset the second of two faders that are touched in a hurry.
fn clicked_twice(ui: &Ui, resp: &Response) -> bool {
    let last = egui::Id::new("lite_last_click");
    let before = ui.ctx().data(|d| d.get_temp::<egui::Id>(last));
    if resp.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(last, resp.id));
    }
    resp.double_clicked() && before == Some(resp.id)
}

/// Volume fader, `0..=1`; `reset` is the value of a double click.
pub fn fader(ui: &Ui, c: &Canvas, r: Rect, id: egui::Id, value: &mut f32, reset: f32) -> Response {
    let cap_h = r.height() * CAP_H;
    let travel = r.height() - cap_h;
    let cap_y = |v: f32| r.bottom() - cap_h * 0.5 - v * travel;
    let resp = ui
        .interact(r, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    if clicked_twice(ui, &resp) {
        *value = reset;
    } else if let Some(at) = resp.interact_pointer_pos() {
        let pressed = ui.input(|i| i.pointer.primary_pressed());
        if pressed && (at.y - cap_y(*value)).abs() > cap_h * 0.5 {
            *value = (r.bottom() - cap_h * 0.5 - at.y) / travel;
        } else if resp.dragged() {
            *value -= resp.drag_delta().y / travel;
        }
        *value = value.clamp(0.0, 1.0);
    }
    let track = Rect::from_center_size(r.center(), vec2(r.width() * 0.26, r.height()));
    for k in 0..=10 {
        let y = cap_y(k as f32 / 10.0);
        let long = if k % 5 == 0 { 0.5 } else { 0.36 };
        let x = r.width() * long;
        let mark = [pos2(track.center().x - x, y), pos2(track.center().x + x, y)];
        c.p.line_segment(mark, c.line(0.6, Color32::from_rgb(84, 102, 132)));
    }
    c.well(track, Color32::from_rgb(12, 17, 26));
    let cap = Rect::from_center_size(pos2(r.center().x, cap_y(*value)), vec2(r.width(), cap_h));
    let shadow = cap.translate(vec2(0.0, 2.0 * c.u));
    c.p.rect_filled(shadow, 2.0 * c.u, Color32::from_black_alpha(130));
    let held = resp.hovered() || resp.dragged();
    let fill = if held {
        Color32::from_rgb(228, 222, 205)
    } else {
        CAP
    };
    c.p.rect_filled(cap, 2.0 * c.u, fill);
    let dark = Color32::from_rgb(40, 44, 52);
    c.p.hline(
        cap.x_range().shrink(2.0 * c.u),
        cap.center().y,
        c.line(1.6, dark),
    );
    resp
}

/// A small square button; `lit` is its colour when it is on.
pub fn button(
    ui: &Ui,
    c: &Canvas,
    r: Rect,
    id: egui::Id,
    label: &str,
    lit: Option<Color32>,
) -> Response {
    let resp = ui
        .interact(r, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let base = if resp.hovered() {
        Color32::from_rgb(58, 72, 98)
    } else {
        Color32::from_rgb(38, 49, 70)
    };
    c.p.rect_filled(r.expand(0.8 * c.u), 2.6 * c.u, Color32::from_rgb(8, 12, 18));
    c.p.rect_filled(r, 2.0 * c.u, lit.unwrap_or(base));
    let edge = c.line(0.7, if lit.is_some() { Color32::WHITE } else { BEVEL });
    c.p.rect_stroke(r, 2.0 * c.u, edge, StrokeKind::Inside);
    let ink = if lit.is_some() {
        Color32::from_rgb(10, 14, 20)
    } else {
        INK
    };
    if label.is_empty() {
        return resp;
    }
    // Long words shrink to the button (a capital is about 0.68 of the font size wide).
    let width = (r.width() / c.u - 3.0) / (0.68 * label.chars().count() as f32);
    let size = (r.height() / c.u * 0.62).min(9.5).min(width);
    c.text(r.center(), Align2::CENTER_CENTER, label, size, ink);
    resp
}

/// A small square button with an arrow up or down. Painted: the font has no arrows.
pub fn arrow(ui: &Ui, c: &Canvas, r: Rect, id: egui::Id, down: bool) -> Response {
    let resp = button(ui, c, r, id, "", None);
    let (m, half) = (r.center(), r.width() * 0.24);
    let tip = if down { half } else { -half };
    let corners = vec![
        pos2(m.x - half, m.y - tip * 0.6),
        pos2(m.x + half, m.y - tip * 0.6),
        pos2(m.x, m.y + tip * 0.8),
    ];
    let ink = if resp.hovered() { LED_ACCENT } else { INK };
    c.p.add(egui::Shape::convex_polygon(corners, ink, Stroke::NONE));
    resp
}

/// Share of the meter that `peak` (full scale 1.0) lights.
pub fn meter_share(peak: f32) -> f32 {
    if peak <= 0.0 {
        return 0.0;
    }
    (1.0 - 20.0 * peak.log10() / FLOOR_DB).clamp(0.0, 1.0)
}

/// Horizontal level meter, or the progress of a load (`0..=1`).
pub fn meter(c: &Canvas, r: Rect, peak: f32, progress: Option<f32>) {
    const CELLS: usize = 12;
    c.well(r, Color32::from_rgb(12, 17, 26));
    let inner = r.shrink(1.2 * c.u);
    let share = progress.unwrap_or_else(|| meter_share(peak));
    let step = inner.width() / CELLS as f32;
    for k in 0..CELLS {
        let on = (k as f32 + 0.5) / CELLS as f32 <= share;
        let color = match (on, progress.is_some(), k) {
            (false, ..) => LED_OFF_WELL.gamma_multiply(0.6),
            (true, true, _) => LED_ACCENT,
            (true, false, 11) => RED,
            (true, false, 9 | 10) => LED_AMBER,
            (true, false, _) => LED_GREEN,
        };
        let min = inner.min + vec2(k as f32 * step, 0.0);
        let cell = Rect::from_min_size(min, vec2(step - 0.7 * c.u, inner.height()));
        c.p.rect_filled(cell, 0.5 * c.u, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meter_spans_48_db() {
        assert_eq!((meter_share(0.0), meter_share(1.0)), (0.0, 1.0));
        assert_eq!(meter_share(4.0), 1.0);
        assert_eq!(meter_share(1e-9), 0.0);
        assert!(
            (meter_share(0.0631) - 0.5).abs() < 0.01,
            "-24 dB is the middle"
        );
    }

    /// Runs `events` one per frame over a widget that edits `value`.
    fn drive(value: &mut f32, fader_not_knob: bool, events: Vec<Vec<egui::Event>>) {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0));
        for (k, events) in events.into_iter().enumerate() {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(k as f64),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let c = Canvas {
                        p: ui.painter().clone(),
                        origin: Pos2::ZERO,
                        u: 1.0,
                    };
                    let id = egui::Id::new("w");
                    if fader_not_knob {
                        fader(ui, &c, c.rect(50.0, 20.0, 20.0, 100.0), id, value, 0.9);
                    } else {
                        knob(ui, &c, c.rect(50.0, 50.0, 24.0, 24.0), id, value);
                    }
                });
            });
        }
    }

    fn press(at: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn a_fader_jumps_to_a_click_on_its_track_and_follows_a_drag() {
        let (low, high) = (pos2(60.0, 113.5), pos2(60.0, 26.5));
        let mut v = 0.5;
        let mut events = vec![
            vec![],
            vec![egui::Event::PointerMoved(low)],
            vec![press(low, true)],
        ];
        drive(&mut v, true, events.clone());
        assert!(v < 0.01, "{v}");
        events.push(vec![egui::Event::PointerMoved(high)]);
        events.push(vec![press(high, false)]);
        v = 0.5;
        drive(&mut v, true, events);
        assert!(v > 0.99, "{v}");
    }

    #[test]
    fn a_knob_turns_up_with_an_upward_drag_and_stays_in_range() {
        let (a, b) = (pos2(62.0, 62.0), pos2(62.0, 0.0));
        let mut v = 0.0;
        let events = vec![
            vec![],
            vec![egui::Event::PointerMoved(a)],
            vec![press(a, true)],
            vec![egui::Event::PointerMoved(b)],
            vec![press(b, false)],
        ];
        drive(&mut v, false, events);
        assert_eq!(v, 1.0);
    }
}
