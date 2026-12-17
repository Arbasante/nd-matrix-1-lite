//! Builds the Lite plate picture from the full baked plate and hands it to the shared renderer.
//!
//! `nord_gui::panel::baked_view` draws whatever `BakedPanelAssets` is cached in the egui context,
//! so the Lite app stores its own before the first frame and the full panel code stays untouched.

use crate::bay::{self, Face};
use crate::layout::{
    lite_layout, BAND_Y, CHEEK, FULL_H, FULL_W, KEYS_Y, LITE_W, MIXER_W, MIXER_X, PIANO_STRIP,
    STRIPS,
};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::imageops::{self, FilterType};
use image::RgbaImage;
use nord_gui::baked::{
    BakedPanelAssets, BakedPlateTile, BAKED_LAYOUT_JSON, BAKED_PLATE_2X_PNG, BAKED_SPRITES_2X_PNG,
    BAKED_SPRITES_JSON,
};
use std::sync::Arc;

/// Cache key `BakedPanelAssets::get_or_load` reads (`nord_gui::baked`).
/// VERIFIED: checked by `the_shared_renderer_gets_the_lite_panel`.
const ASSETS_ID: &str = "ns4_baked_panel_assets_v1";
const FACES_ID: &str = "ns4_lite_faces";
/// Plate pixels per chassis pixel of the baked picture. VERIFIED: the picture is 5264 x 1300 for a
/// 2632 x 650 chassis, checked by `composed_plate_has_the_lite_size`.
const PX: f32 = 2.0;

fn px(v: f32) -> u32 {
    (v * PX).round() as u32
}

fn decode(png: &[u8]) -> Result<RgbaImage, String> {
    image::load_from_memory(png)
        .map(|i| i.to_rgba8())
        .map_err(|e| format!("embedded panel picture: {e}"))
}

/// Draws the empty frame of the mixer: the edges of the Piano strip, with the bare
/// texture between its faders and its PIANO SELECT frame repeated in the middle.
///
/// ASSUMED: the columns and the 5 px repeat of the dots are readings of the plate picture, checked
/// by eye on `nd-matrix-1-lite --screenshot`.
fn draw_mixer_frame(full: &RgbaImage, out: &mut RgbaImage) {
    /// Clean columns at the left and right edge of the strip.
    const EDGES: (f32, f32) = (9.0, 8.0);
    /// First bare column and the repeat of its texture.
    const BARE: (f32, f32) = (856.0, 5.0);
    let (x0, x1) = PIANO_STRIP;
    let (dst, end) = (px(MIXER_X), px(MIXER_X + MIXER_W));
    for x in dst..end {
        let (from_left, from_right) = (x - dst, end - 1 - x);
        let src = if from_left < px(EDGES.0) {
            px(x0) + from_left
        } else if from_right < px(EDGES.1) {
            px(x1) - 1 - from_right
        } else {
            // In step with the dots of the left edge.
            let step = px(x0) + from_left;
            px(BARE.0) + (step + 10 * px(BARE.1) - px(BARE.0) % px(BARE.1)) % px(BARE.1)
        };
        for y in 0..px(BAND_Y) {
            out.put_pixel(x, y, *full.get_pixel(src, y));
        }
    }
}

/// The embedded picture of the full plate at 2x.
fn full_plate() -> Result<RgbaImage, String> {
    let full = decode(BAKED_PLATE_2X_PNG)?;
    if full.dimensions() != (px(FULL_W), px(FULL_H)) {
        return Err(format!("unexpected plate size {:?}", full.dimensions()));
    }
    Ok(full)
}

/// The Lite plate at 2x: the deck strips and the mixer frame over the squeezed keybed.
pub fn compose(full: &RgbaImage) -> RgbaImage {
    let mut out = RgbaImage::new(px(LITE_W), px(crate::layout::lite_h()));
    for (x0, x1, dst) in STRIPS {
        let strip = imageops::crop_imm(full, px(x0), 0, px(x1 - x0), px(BAND_Y)).to_image();
        imageops::replace(&mut out, &strip, i64::from(px(dst)), 0);
    }
    draw_mixer_frame(full, &mut out);
    // Keybed band: lip above the keys (full height) and the keys, each with unscaled cheeks.
    let rows = [(BAND_Y, KEYS_Y), (KEYS_Y, FULL_H)];
    let cols = [
        (0.0, CHEEK, 0.0, CHEEK),
        (CHEEK, FULL_W - CHEEK, CHEEK, LITE_W - CHEEK),
        (FULL_W - CHEEK, FULL_W, LITE_W - CHEEK, LITE_W),
    ];
    let mut top = px(BAND_Y);
    for (y0, y1) in rows {
        let bottom = if y1 >= FULL_H {
            out.height()
        } else {
            top + px(y1 - y0)
        };
        for (x0, x1, dx0, dx1) in cols {
            let part = imageops::crop_imm(full, px(x0), px(y0), px(x1 - x0), px(y1 - y0));
            let part = imageops::resize(
                &part.to_image(),
                px(dx1) - px(dx0),
                bottom - top,
                FilterType::Triangle,
            );
            imageops::replace(&mut out, &part, i64::from(px(dx0)), i64::from(top));
        }
        top = bottom;
    }
    out
}

fn texture(ctx: &Context, name: &str, img: &RgbaImage) -> TextureHandle {
    let size = [img.width() as usize, img.height() as usize];
    let pixels = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    ctx.load_texture(name, pixels, TextureOptions::LINEAR)
}

/// The Layer Effects controls of the embedded panel, at their Lite places.
pub fn effect_controls() -> crate::layout::EffectControls {
    let full = serde_json::from_str(BAKED_LAYOUT_JSON).expect("embedded panel layout");
    crate::layout::effect_controls(full)
}

/// The rotary speaker controls of the embedded panel, at their Lite places.
pub fn master_controls() -> crate::layout::MasterControls {
    crate::layout::master_controls(crate::bay::full_layout())
}

/// The pictures of the bays that are shown in the place of the effects.
#[derive(Clone)]
pub struct Faces {
    pub piano: TextureHandle,
    pub organ: TextureHandle,
    pub synth: TextureHandle,
}

/// Cuts `face` out of the full plate. The round corners of the frame show the ground of the deck.
fn cut(ctx: &Context, full: &RgbaImage, name: &str, face: Face) -> TextureHandle {
    let [x, y, w, h] = face.from.map(px);
    texture(ctx, name, &imageops::crop_imm(full, x, y, w, h).to_image())
}

/// The bay pictures [`install`] put into `ctx`.
pub fn faces(ctx: &Context) -> Option<Faces> {
    ctx.data(|d| d.get_temp(egui::Id::new(FACES_ID)))
}

/// Makes `ctx` draw the Lite panel. Call once, before the first frame that shows the panel.
pub fn install(ctx: &Context) -> Result<(), String> {
    let full = full_plate()?;
    let plate = compose(&full);
    let max_side = ctx.input(|i| i.max_texture_side).clamp(512, 2048) as u32;
    let (w, h) = plate.dimensions();
    let plate_tiles = (0..w)
        .step_by(max_side as usize)
        .map(|x| {
            let tw = max_side.min(w - x);
            let tile = imageops::crop_imm(&plate, x, 0, tw, h).to_image();
            BakedPlateTile {
                texture: texture(ctx, &format!("ns4_lite_plate_{x}"), &tile),
                u_start: x as f32 / w as f32,
                u_end: (x + tw) as f32 / w as f32,
            }
        })
        .collect();
    let layout = serde_json::from_str(BAKED_LAYOUT_JSON).map_err(|e| e.to_string())?;
    let assets = BakedPanelAssets {
        plate_tiles,
        sprites: texture(ctx, "ns4_lite_sprites", &decode(BAKED_SPRITES_2X_PNG)?),
        manifest: Arc::new(serde_json::from_str(BAKED_SPRITES_JSON).map_err(|e| e.to_string())?),
        layout: Arc::new(lite_layout(layout)),
    };
    let faces = Faces {
        piano: cut(ctx, &full, "ns4_lite_piano", bay::PIANO),
        organ: cut(ctx, &full, "ns4_lite_organ", bay::ORGAN),
        synth: cut(ctx, &full, "ns4_lite_synth", bay::SYNTH),
    };
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new(ASSETS_ID), assets);
        d.insert_temp(egui::Id::new(FACES_ID), faces);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_plate_has_the_lite_size() {
        let img = compose(&full_plate().expect("plate"));
        assert_eq!(img.width(), px(LITE_W));
        assert_eq!(img.height(), px(crate::layout::lite_h()));
        // Opaque at the seams and in the middle of the keys.
        for (x, y) in [
            (499, 400),
            (500, 400),
            (1525, 400),
            (1526, 400),
            (1100, 1100),
        ] {
            assert_eq!(img.get_pixel(x, y)[3], 255, "{x},{y}");
        }
    }

    #[test]
    fn the_shared_renderer_gets_the_lite_panel() {
        let ctx = Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            install(ctx).expect("install");
            let a = BakedPanelAssets::get_or_load(ctx);
            assert_eq!(a.layout.chassis_px.width, LITE_W as u32);
            assert!(!a.layout.bays.contains_key("bay-organ"));
            let last = a.plate_tiles.last().expect("tiles");
            assert!((last.u_end - 1.0).abs() < 1e-6);
            let sizes = faces(ctx).map(|f| [f.piano, f.organ, f.synth].map(|t| t.size()));
            assert_eq!(sizes, Some([[488, 744], [984, 744], [1316, 744]]));
        });
    }
}
