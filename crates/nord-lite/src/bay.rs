//! The Piano, Organ and Synth bays of the full panel, shown in the place of the Layer Effects (D314):
//! where they go, and the faders, knobs and buttons they share.
//!
//! The picture is cut from the plate and every control keeps its place on it, so
//! [`Plate::place`] gets the numbers of `panel_layout.json` as they are.

use crate::effects::paint::Plate;
use crate::layout::{FULL_H, FULL_W, LITE_W, MIXER_W, MIXER_X};
use egui::{pos2, vec2, Color32, CursorIcon, Id, Rect, Response, Sense, Ui, Vec2};
use nord_gui::baked::{BakedButton, BakedPanelAssets, BakedPanelLayout, BakedRect};
use nord_gui::style::{LED_GREEN, LED_OFF_WELL};

/// The room of the Layer Effects bay on the Lite plate. ASSUMED: read from the plate picture.
pub const ROOM: [f32; 4] = [MIXER_X + MIXER_W + 2.0, 31.0, 582.0, 372.0];
/// Size of the part of a knob that takes the mouse, in plate pixels.
const KNOB_HIT: f32 = 34.0;
/// Turn per point of mouse travel and per point of wheel travel, as in `effects/`.
pub const DRAG: f32 = 0.007;
pub const WHEEL: f32 = 0.0018;
/// Way of a fader cap: its highest place and the length, as parts of the slot.
/// ASSUMED: the numbers of `nord_gui::panel::baked_view`, like the sizes of the caps.
const FADER: (f32, f32) = (0.10, 0.80);

/// A bay: its rectangle on the full plate and its size here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub from: [f32; 4],
    pub scale: f32,
}

/// ASSUMED: the rectangles are the frames of the bays in `panel_layout.json`.
pub const ORGAN: Face = Face {
    from: [251.0, 31.0, 492.0, 372.0],
    scale: 1.0,
};
pub const PIANO: Face = Face {
    from: [747.0, 31.0, 244.0, 372.0],
    scale: 1.0,
};
pub const SYNTH: Face = Face {
    from: [1325.0, 31.0, 658.0, 372.0],
    scale: ROOM[2] / 658.0,
};

impl Face {
    /// The whole full plate on screen, laid so that this bay falls into the room. `lite` is the
    /// Lite plate.
    pub fn plate<'a>(&self, ui: &Ui, lite: Rect, assets: &'a BakedPanelAssets) -> Plate<'a> {
        let unit = lite.width() / LITE_W;
        let u = unit * self.scale;
        let [x, y, ..] = self.from;
        let min = lite.min + vec2(ROOM[0], ROOM[1]) * unit - vec2(x, y) * u;
        Plate {
            p: ui.painter().clone(),
            assets,
            rect: Rect::from_min_size(min, vec2(FULL_W, FULL_H) * u),
            u,
        }
    }

    /// Where the bay lies on the Lite plate, in its pixels.
    pub fn area(&self) -> [f32; 4] {
        let [_, _, w, h] = self.from;
        [ROOM[0], ROOM[1], w * self.scale, h * self.scale]
    }
}

pub fn at(r: &BakedRect) -> [f32; 4] {
    [r.x, r.y, r.w, r.h]
}

/// The full panel's list of controls.
pub fn full_layout() -> BakedPanelLayout {
    serde_json::from_str(nord_gui::baked::BAKED_LAYOUT_JSON).expect("embedded panel layout")
}

/// A value that follows the mouse, `0..=1`, up is more. It is kept unrounded while the control is
/// held, so that stepped controls move as well. `jump`: where a press beside the cap puts it;
/// `travel`: points from one end to the other.
fn held(ui: &Ui, resp: &Response, now: f32, jump: Option<f32>, travel: f32) -> Option<f32> {
    let keep = |v: f32| ui.ctx().data_mut(|d| d.insert_temp(resp.id, v));
    let pressed = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
    if pressed {
        keep(jump.unwrap_or(now));
        return jump;
    }
    if resp.dragged() {
        let from = ui.ctx().data(|d| d.get_temp::<f32>(resp.id));
        let v = (from.unwrap_or(now) - resp.drag_delta().y / travel).clamp(0.0, 1.0);
        keep(v);
        return Some(v);
    }
    let wheel = if resp.hovered() {
        ui.input(|i| i.smooth_scroll_delta.y)
    } else {
        0.0
    };
    (wheel != 0.0).then(|| (now + wheel * WHEEL).clamp(0.0, 1.0))
}

/// Layer fader at `now` with its ladder of lights; the place it is moved to. With `signal` (peak,
/// full scale 1.0) the ladder is the level meter of the layer (D317), else it shows the fader.
pub fn fader(
    ui: &Ui,
    plate: &Plate,
    n: usize,
    l: &BakedPanelLayout,
    now: f32,
    signal: Option<f32>,
) -> Option<f32> {
    let r = plate.place(at(&l.faders[n]));
    let resp = ui
        .interact(r, Id::new(("lite_bay_fader", n)), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    let cap_y = |v: f32| r.top() + (FADER.0 + (1.0 - v) * FADER.1) * r.height();
    let half = 11.0 * plate.u;
    let jump = resp.interact_pointer_pos().and_then(|p| {
        let beside = (p.y - cap_y(now)).abs() > half;
        let part = (p.y - r.top()) / r.height();
        beside.then(|| (1.0 - (part - FADER.0) / FADER.1).clamp(0.0, 1.0))
    });
    let moved = held(ui, &resp, now, jump, r.height() * FADER.1);
    let value = moved.unwrap_or(now);
    let cap = Rect::from_center_size(pos2(r.center().x, cap_y(value)), vec2(28.0, 22.0) * plate.u);
    let assets = plate.assets;
    assets.paint_sprite(&plate.p, "fader_cap", cap, Color32::WHITE);
    if let Some(ladder) = l.fader_ladders.get(n) {
        let mut lights: Vec<Rect> = ladder.iter().map(|s| plate.place(at(s))).collect();
        lights.sort_by(|a, b| b.top().total_cmp(&a.top()));
        let cells = lights.len();
        let share = signal.map_or(value, crate::mixer::widgets::meter_share);
        let lit = (share * cells as f32).round() as usize;
        for (k, light) in lights.into_iter().enumerate() {
            let color = match (k < lit, signal.is_some(), cells - k) {
                (false, ..) => LED_OFF_WELL,
                (true, true, 1) => crate::mixer::widgets::RED,
                (true, true, 2 | 3) => nord_gui::style::LED_AMBER,
                _ => LED_GREEN,
            };
            plate.p.rect_filled(light, 0.8, color);
        }
    }
    let text = format!("Volume: {:.0} %", value * 100.0);
    let text = if signal.is_some() {
        format!("{text}\nThe lights beside it: the sound of this layer now")
    } else {
        text
    };
    if resp.dragged() {
        resp.show_tooltip_text(text);
    } else {
        resp.on_hover_text(text);
    }
    moved
}

/// Follows the mouse on a stepped slider whose end points lie `travel` points apart; `now` and the
/// result count from the top down.
pub fn pulled(ui: &Ui, resp: &Response, now: f32, jump: Option<f32>, travel: f32) -> Option<f32> {
    // The wheel moves one step at a time, however far it turned.
    if resp.hovered() && !resp.is_pointer_button_down_on() {
        let wheel = ui.input(|i| i.raw_scroll_delta.y);
        if wheel != 0.0 {
            return Some((now - wheel.signum() / 8.0).clamp(0.0, 1.0));
        }
        return None;
    }
    let up = held(ui, resp, 1.0 - now, jump.map(|j| 1.0 - j), travel)?;
    Some(1.0 - up)
}

/// What the user did with a knob.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn {
    To(f32),
    Reset,
}

/// Knob at `now`; `hint` tells its value.
pub fn knob(ui: &Ui, plate: &Plate, r: Rect, n: usize, now: f32, hint: &str) -> Option<Turn> {
    let hit = Rect::from_center_size(r.center(), Vec2::splat(KNOB_HIT * plate.u));
    let resp = ui
        .interact(hit, Id::new(("lite_bay_knob", n)), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    let turn = if resp.double_clicked() {
        Some(Turn::Reset)
    } else {
        held(ui, &resp, now, None, 1.0 / DRAG).map(Turn::To)
    };
    let hot = resp.hovered() || resp.dragged();
    plate.knob(r, now, hot);
    if resp.dragged() {
        resp.show_tooltip_text(hint);
    } else if hot {
        resp.on_hover_text(format!("{hint}\nDouble click: reset"));
    }
    turn
}

/// What the mouse has in hand of an endless dial between two frames.
#[derive(Clone, Copy, Default)]
pub struct DialHand {
    /// Travel that did not make a click yet, and the turn on the picture.
    travel: f32,
    angle: f32,
}

/// Mouse travel for one click of a dial. ASSUMED: short enough to cross a list in one sweep, long
/// enough to hit a single entry.
const CLICK: f32 = 9.0;

/// Endless dial in `r`; its clicks, up is more.
pub fn dial(ui: &Ui, plate: &Plate, r: Rect, n: usize, hand: &mut DialHand) -> (Response, i32) {
    let hit = Rect::from_center_size(r.center(), Vec2::splat(KNOB_HIT * plate.u));
    let resp = ui
        .interact(hit, Id::new(("lite_bay_dial", n)), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    let wheel = ui.input(|i| i.raw_scroll_delta.x + i.raw_scroll_delta.y);
    let mut steps = 0.0;
    if resp.dragged() {
        hand.travel -= resp.drag_delta().y / CLICK;
        steps = hand.travel.trunc();
        hand.travel -= steps;
    } else if resp.hovered() && wheel != 0.0 {
        steps = wheel.signum();
    } else {
        hand.travel = 0.0;
    }
    hand.angle += steps * 0.26;
    let shadow = r.center() + vec2(0.0, 2.8) * plate.u;
    let dark = Color32::from_black_alpha(110);
    plate.p.circle_filled(shadow, 13.6 * plate.u, dark);
    let tint = if resp.hovered() || resp.dragged() {
        Color32::WHITE
    } else {
        Color32::from_gray(244)
    };
    let (cap, size) = ("knob_encoder_cap", Vec2::splat(54.0 * plate.u));
    let assets = plate.assets;
    assets.paint_sprite_rotated(&plate.p, cap, r.center(), size, hand.angle, tint);
    (resp, steps as i32)
}

/// How a button was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Plain,
    /// With Shift or the right mouse button: the second function.
    Second,
}

/// Button `b`; `hint` is asked for while the mouse is on it.
pub fn button(
    ui: &Ui,
    plate: &Plate,
    b: &BakedButton,
    hint: impl FnOnce() -> String,
) -> (Response, Option<Press>) {
    let r = plate.place([b.x, b.y, b.w, b.h]);
    let resp = ui
        .interact(r, Id::new(("lite_bay_button", b.index)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    plate.button(b, r, resp.hovered(), resp.is_pointer_button_down_on());
    let shift = ui.input(|i| i.modifiers.shift);
    let press = if resp.secondary_clicked() || (resp.clicked() && shift) {
        Some(Press::Second)
    } else {
        resp.clicked().then_some(Press::Plain)
    };
    let resp = if resp.hovered() {
        resp.on_hover_text(hint())
    } else {
        resp
    };
    (resp, press)
}

#[cfg(test)]
pub mod desk {
    //! A window with one bay in it, worked with a mouse.
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2};

    /// What a test does with the window: work it with the mouse, then draw a frame.
    pub type Work<'a> = dyn FnMut(&mut Desk, &mut dyn FnMut(&mut Ui, Rect)) + 'a;

    pub struct Desk {
        pub ctx: egui::Context,
        pub shift: bool,
        time: f64,
    }

    impl Default for Desk {
        fn default() -> Self {
            Self {
                ctx: egui::Context::default(),
                shift: false,
                time: 0.0,
            }
        }
    }

    impl Desk {
        pub fn lite() -> Rect {
            Rect::from_min_size(Pos2::ZERO, vec2(LITE_W, crate::layout::lite_h()))
        }

        /// Place on screen of the middle of a full-plate rectangle, `down` of its height lower.
        pub fn spot(face: Face, px: [i32; 4], down: f32) -> Pos2 {
            let [x, y, w, h] = px.map(|v| v as f32);
            let [fx, fy, ..] = face.from;
            let on = vec2(x + w * 0.5 - fx, y + h * (0.5 + down) - fy) * face.scale;
            pos2(ROOM[0], ROOM[1]) + on
        }

        pub fn frame(&mut self, events: Vec<Event>, show: &mut dyn FnMut(&mut Ui, Rect)) {
            let modifiers = Modifiers {
                shift: self.shift,
                ..Default::default()
            };
            self.time += 0.02;
            let input = egui::RawInput {
                time: Some(self.time),
                screen_rect: Some(Self::lite()),
                events,
                modifiers,
                ..Default::default()
            };
            let ctx = self.ctx.clone();
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| show(ui, Self::lite()));
            });
        }

        fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Default::default(),
            }
        }

        /// Rests the mouse at `at` until the tooltip found its place.
        pub fn hover(&mut self, at: Pos2, show: &mut dyn FnMut(&mut Ui, Rect)) {
            self.frame(vec![Event::PointerMoved(at)], show);
            self.time += 1.0;
            (0..4).for_each(|_| self.frame(vec![], show));
        }

        pub fn click(&mut self, at: Pos2, right: bool, show: &mut dyn FnMut(&mut Ui, Rect)) {
            let which = if right {
                PointerButton::Secondary
            } else {
                PointerButton::Primary
            };
            self.hover(at, show);
            self.frame(vec![Self::button(at, which, true)], show);
            self.frame(vec![Self::button(at, which, false)], show);
        }

        pub fn drag(&mut self, from: Pos2, to: Pos2, show: &mut dyn FnMut(&mut Ui, Rect)) {
            let which = PointerButton::Primary;
            self.hover(from, show);
            self.frame(vec![Self::button(from, which, true)], show);
            for n in 1..=8 {
                let at = from + (to - from) * (n as f32 / 8.0);
                self.frame(vec![Event::PointerMoved(at)], show);
            }
            self.frame(vec![Self::button(to, which, false)], show);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::desk::Desk;
    use super::*;

    #[test]
    fn the_bays_fill_the_room_and_keep_their_controls_in_it() {
        let l = full_layout();
        for (face, buttons) in [(PIANO, 16..=26), (ORGAN, 3..=15), (SYNTH, 54..=77)] {
            let [x, y, w, h] = face.area();
            assert!(w <= ROOM[2] + 0.01 && h <= ROOM[3] + 0.01);
            let room = Rect::from_min_size(pos2(x, y), vec2(w, h));
            for b in l.buttons.iter().filter(|b| buttons.contains(&b.index)) {
                assert!(room.contains(Desk::spot(face, b.px, 0.0)), "{}", b.index);
            }
        }
    }

    #[test]
    fn a_fader_follows_the_mouse_and_jumps_to_a_press_beside_the_cap() {
        let (l, mut desk, mut at) = (full_layout(), Desk::default(), 0.5f32);
        let px = l.faders[0].px;
        let mut show = |ui: &mut Ui, lite: Rect| {
            let assets = BakedPanelAssets::get_or_load(ui.ctx());
            let plate = ORGAN.plate(ui, lite, &assets);
            if let Some(v) = fader(ui, &plate, 0, &l, at, None) {
                at = v;
            }
        };
        let (middle, top) = (Desk::spot(ORGAN, px, 0.0), Desk::spot(ORGAN, px, -0.4));
        desk.drag(middle, middle + vec2(0.0, 200.0), &mut show);
        desk.click(top, false, &mut show);
        assert!(at > 0.98, "{at}");
    }
}
