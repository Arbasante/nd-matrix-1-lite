//! Knobs, buttons and lights of the plate, painted like the full panel does
//! (`nord_gui::panel::baked_view`), whose drawing code is tied to its own state.
//!
//! ASSUMED: sizes, offsets and colours are those of `baked_view.rs`, compared by eye on
//! `--screenshot`.

use egui::{pos2, vec2, Color32, Painter, Rect, Shape, Stroke};
use nord_gui::baked::{BakedButton, BakedLed, BakedPanelAssets, BakedTri};
use nord_gui::style::{LED_ACCENT, LED_AMBER, LED_GREEN, LED_OFF_WELL};

/// Where to paint: the plate on screen and its points per plate pixel.
pub struct Plate<'a> {
    pub p: Painter,
    pub assets: &'a BakedPanelAssets,
    pub rect: Rect,
    pub u: f32,
}

impl Plate<'_> {
    /// Screen place of a normalized `[x, y, w, h]`.
    pub fn place(&self, [x, y, w, h]: [f32; 4]) -> Rect {
        let size = self.rect.size();
        let min = self.rect.min + vec2(x * size.x, y * size.y);
        Rect::from_min_size(min, vec2(w * size.x, h * size.y))
    }

    /// A knob at `value`, `0..=1` over 270 degrees.
    pub fn knob(&self, r: Rect, value: f32, hot: bool) {
        let (centre, u) = (r.center(), self.u);
        let shade = |dy: f32, radius: f32, dark: u8| {
            let at = centre + vec2(0.0, dy * u);
            self.p
                .circle_filled(at, radius * u, Color32::from_black_alpha(dark));
        };
        shade(2.8, 14.7, 60);
        shade(1.8, 13.4, 110);
        let angle = (-135.0 + value * 270.0).to_radians();
        let tint = if hot {
            Color32::WHITE
        } else {
            Color32::from_gray(244)
        };
        let size = vec2(56.0, 56.0) * u;
        self.assets
            .paint_sprite_rotated(&self.p, "knob_pot_cap", centre, size, angle, tint);
    }

    pub fn button(&self, b: &BakedButton, r: Rect, hot: bool, down: bool) {
        let sprite = match (b.variant == "grey", down) {
            (true, true) => "btn_grey_down",
            (true, false) => "btn_grey_up",
            (false, true) => "btn_black_down",
            (false, false) => "btn_black_up",
        };
        let tint = if hot && !down {
            Color32::WHITE
        } else {
            Color32::from_gray(242)
        };
        if b.vertical {
            let size = vec2(r.height() * 1.45, r.width() * 1.75);
            let quarter = std::f32::consts::FRAC_PI_2;
            self.assets
                .paint_sprite_rotated(&self.p, sprite, r.center(), size, quarter, tint);
        } else {
            self.assets
                .paint_sprite(&self.p, sprite, r.expand(4.0 * self.u), tint);
        }
    }

    pub fn led(&self, r: Rect, on: bool) {
        self.light(r, on, LED_ACCENT);
    }

    /// Light `l` of the panel picture in its own colour.
    pub fn lamp(&self, l: &BakedLed, on: bool) {
        let color = match l.color.as_str() {
            "green" => LED_GREEN,
            "amber" => LED_AMBER,
            _ => LED_ACCENT,
        };
        self.light(self.place([l.x, l.y, l.w, l.h]), on, color);
    }

    fn light(&self, r: Rect, on: bool, color: Color32) {
        let radius = (r.width().min(r.height()) * 0.46).max(2.0);
        let c = r.center();
        if !on {
            self.p.circle_filled(c, radius * 0.85, LED_OFF_WELL);
            return;
        }
        for (k, a) in [(2.1, 0.14), (1.45, 0.28), (1.0, 1.0)] {
            self.p.circle_filled(c, radius * k, color.gamma_multiply(a));
        }
        let spot = c - vec2(radius * 0.25, radius * 0.25);
        let light = Color32::from_white_alpha(140);
        self.p.circle_filled(spot, (radius * 0.35).max(1.0), light);
    }

    /// A triangle of a type matrix, pointing as the picture says.
    pub fn tri(&self, t: &BakedTri, on: bool) {
        let r = self.place([t.x, t.y, t.w, t.h]);
        let (a, b, c, d) = (
            r.left_top(),
            r.right_top(),
            r.left_bottom(),
            r.right_bottom(),
        );
        let points = match t.dir.as_str() {
            "left" => vec![pos2(r.left(), r.center().y), b, d],
            "up" => vec![pos2(r.center().x, r.top()), c, d],
            "down" => vec![pos2(r.center().x, r.bottom()), a, b],
            _ => vec![pos2(r.right(), r.center().y), a, c],
        };
        let (fill, edge) = if on {
            let edge = Stroke::new(1.0_f32, LED_ACCENT.gamma_multiply(0.5));
            (LED_ACCENT, edge)
        } else {
            (LED_OFF_WELL, Stroke::NONE)
        };
        self.p.add(Shape::convex_polygon(points, fill, edge));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sprites_of_the_bay_exist_and_places_follow_the_plate() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            let assets = BakedPanelAssets::load(ctx);
            for name in [
                "knob_pot_cap",
                "btn_black_up",
                "btn_black_down",
                "btn_grey_up",
                "btn_grey_down",
            ] {
                assert!(assets.manifest.sprites.contains_key(name), "{name}");
            }
            let plate = Plate {
                p: ctx.debug_painter(),
                assets: &assets,
                rect: Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 100.0)),
                u: 1.0,
            };
            let r = plate.place([0.5, 0.5, 0.25, 0.25]);
            assert_eq!((r.min, r.size()), (pos2(110.0, 70.0), vec2(50.0, 25.0)));
        });
    }
}
