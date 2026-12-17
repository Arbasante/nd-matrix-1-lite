//! Geometry of the Lite panel: which parts of the baked full plate stay and where they go.
//!
//! The full plate is one 2632 x 650 picture with a JSON list of control rectangles
//! (`nord_gui::baked`). The Lite deck keeps two vertical strips of it at their own size (master strip
//! with the wheels, Layer Effects), puts the piano mixer between them (`mixer/`) and squeezes the
//! 88-key bed under all three. The same [`map_rect`] moves the pixels (`plate.rs`) and the controls,
//! so they cannot drift apart.
//!
//! ASSUMED: every number below is a reading of `assets/baked/panel_layout.json` and the plate
//! picture in 1x chassis pixels, a layout choice of this application and not a hardware fact;
//! checked by the tests here and by eye on `nd-matrix-1-lite --screenshot`.

use egui::{pos2, vec2, Rect};
use nord_gui::baked::{BakedButton, BakedKnob, BakedLed, BakedPanelLayout, BakedRect, BakedTri};

/// Vertical strips kept from the full deck: source `x` range and destination `x`.
pub const STRIPS: [(f32, f32, f32); 2] = [(0.0, MIXER_X, 0.0), (1985.0, FULL_W, MIXER_X + MIXER_W)];
/// Place of the piano mixer in the deck. The width leaves each of the eight channels 62 px.
pub const MIXER_X: f32 = 250.0;
pub const MIXER_W: f32 = 513.0;
/// Source `x` range of the full plate's Piano strip, whose frame the mixer reuses.
pub const PIANO_STRIP: (f32, f32) = (745.0, 993.0);
/// Width of the full plate and of the Lite plate.
pub const FULL_W: f32 = 2632.0;
pub const LITE_W: f32 = MIXER_X + MIXER_W + 647.0;
/// First row of the keybed band (the deck bays end at 403) and first row of the keys.
pub const BAND_Y: f32 = 404.0;
pub const KEYS_Y: f32 = 425.0;
pub const FULL_H: f32 = 650.0;
/// Key height relative to the full plate: the keys get about 2 times narrower, so they are also
/// shortened to leave the window a usable aspect.
pub const KEY_H_SCALE: f32 = 0.72;
/// Width of each end cheek, kept unscaled.
pub const CHEEK: f32 = 46.0;

/// Height of the Lite plate.
pub fn lite_h() -> f32 {
    map_y(FULL_H).round()
}

/// Normalized `x` / `y` far outside the plate. LEDs, triangles and faders are addressed by their
/// position in the list, so the hidden ones are parked here instead of being removed.
const PARKED: f32 = -100.0;

fn map_y(y: f32) -> f32 {
    if y <= KEYS_Y {
        y
    } else {
        KEYS_Y + (y - KEYS_Y) * KEY_H_SCALE
    }
}

/// Keybed band: the cheeks keep their size, the keys between them share what is left.
fn map_band_x(x: f32) -> f32 {
    let inner = (LITE_W - 2.0 * CHEEK) / (FULL_W - 2.0 * CHEEK);
    if x <= CHEEK {
        x
    } else if x >= FULL_W - CHEEK {
        x - FULL_W + LITE_W
    } else {
        CHEEK + (x - CHEEK) * inner
    }
}

/// Lite rectangle of the full-plate rectangle `[x, y, w, h]` (1x px), `None` when it is hidden.
pub fn map_rect(px: [f32; 4]) -> Option<Rect> {
    let [x, y, w, h] = px;
    let (cx, cy) = (x + w * 0.5, y + h * 0.5);
    if cy >= BAND_Y {
        return Some(Rect::from_min_max(
            pos2(map_band_x(x), map_y(y)),
            pos2(map_band_x(x + w), map_y(y + h)),
        ));
    }
    // Deck: moved with its strip.
    let (x0, _, dst) = *STRIPS.iter().find(|(a, b, _)| cx >= *a && cx < *b)?;
    Some(Rect::from_min_size(pos2(x - x0 + dst, y), vec2(w, h)))
}

/// Normalized `(x, y, w, h)` and pixel box of a full-plate `px` on the Lite plate.
fn moved(px: [i32; 4]) -> Option<([f32; 4], [i32; 4])> {
    map_rect(px.map(|v| v as f32)).map(normalized)
}

fn normalized(r: Rect) -> ([f32; 4], [i32; 4]) {
    (
        [
            r.left() / LITE_W,
            r.top() / lite_h(),
            r.width() / LITE_W,
            r.height() / lite_h(),
        ],
        [r.left(), r.top(), r.width(), r.height()].map(|v| v.round() as i32),
    )
}

/// Writes the Lite place of a control into its fields; `false` when the control is hidden.
macro_rules! relocate {
    ($c:expr) => {{
        match moved($c.px) {
            Some(([x, y, w, h], px)) => {
                ($c.x, $c.y, $c.w, $c.h, $c.px) = (x, y, w, h, px);
                true
            }
            None => {
                ($c.x, $c.y) = (PARKED, PARKED);
                false
            }
        }
    }};
}

fn relocate_rect(r: &mut BakedRect) -> bool {
    relocate!(r)
}

/// First knob and button, and the lights, of the Layer Effects in the lists of the full panel.
const FX_KNOBS: usize = 17;
const FX_BUTTONS: usize = 78;
const FX_LEDS: std::ops::RangeInclusive<usize> = 142..=186;
/// Buttons and lights of ROTARY SPEAKER on the master strip.
const ROTARY_BUTTONS: std::ops::RangeInclusive<usize> = 0..=2;
const ROTARY_LEDS: std::ops::RangeInclusive<usize> = 0..=6;

/// Controls of the Layer Effects, which `effects/` draws and serves.
pub struct EffectControls {
    pub knobs: Vec<BakedKnob>,
    pub buttons: Vec<BakedButton>,
    pub leds: Vec<BakedLed>,
    pub tris: Vec<BakedTri>,
}

/// Controls of the rotary speaker, which `organ/rotary.rs` draws and serves.
pub struct MasterControls {
    pub buttons: Vec<BakedButton>,
    pub leds: Vec<BakedLed>,
}

/// Takes the lights `which` out of the list, where a parked copy stays.
fn take_leds(l: &mut BakedPanelLayout, which: std::ops::RangeInclusive<usize>) -> Vec<BakedLed> {
    let mut out = Vec::new();
    for led in &mut l.leds {
        if which.contains(&led.index) && led.x >= 0.0 {
            out.push(led.clone());
            (led.x, led.y) = (PARKED, PARKED);
        }
    }
    out
}

fn take_master(l: &mut BakedPanelLayout) -> MasterControls {
    let all = std::mem::take(&mut l.buttons);
    let (buttons, rest) = all
        .into_iter()
        .partition(|b| ROTARY_BUTTONS.contains(&b.index));
    l.buttons = rest;
    MasterControls {
        buttons,
        leds: take_leds(l, ROTARY_LEDS),
    }
}

/// Takes the effects out of a Lite layout. Lists that are addressed by position keep a parked copy.
fn take_effects(l: &mut BakedPanelLayout) -> EffectControls {
    let knobs = std::mem::take(&mut l.knobs);
    let buttons = std::mem::take(&mut l.buttons);
    let (knobs, rest) = knobs.into_iter().partition(|k| k.index >= FX_KNOBS);
    l.knobs = rest;
    let (buttons, rest) = buttons.into_iter().partition(|b| b.index >= FX_BUTTONS);
    l.buttons = rest;
    let leds = take_leds(l, FX_LEDS);
    let mut tris = Vec::new();
    for t in l.tris.iter_mut().filter(|t| t.group.starts_with("fx-")) {
        tris.push(t.clone());
        (t.x, t.y) = (PARKED, PARKED);
    }
    EffectControls {
        knobs,
        buttons,
        leds,
        tris,
    }
}

/// The part of the Lite panel the shared renderer draws, from the control list of the full panel.
pub fn lite_layout(full: BakedPanelLayout) -> BakedPanelLayout {
    let mut l = relocated(full);
    take_effects(&mut l);
    take_master(&mut l);
    l
}

/// The rotary speaker of the Lite panel, from the control list of the full panel.
pub fn master_controls(full: BakedPanelLayout) -> MasterControls {
    take_master(&mut relocated(full))
}

/// The Layer Effects of the Lite panel, from the control list of the full panel.
pub fn effect_controls(full: BakedPanelLayout) -> EffectControls {
    take_effects(&mut relocated(full))
}

/// Every control of the full panel at its Lite place.
fn relocated(mut l: BakedPanelLayout) -> BakedPanelLayout {
    l.chassis_px.width = LITE_W as u32;
    l.chassis_px.height = lite_h() as u32;
    // Looked up by name or carrying their own index: hidden ones are removed.
    // The Piano bay is the mixer: the zoom jumps to it.
    let mixer = l.bays.get("bay-piano").map(|b| {
        let mut b = b.clone();
        b.px = [MIXER_X as i32 + 2, b.px[1], MIXER_W as i32 - 4, b.px[3]];
        let px = b.px.map(|v| v as f32);
        let r = Rect::from_min_size(pos2(px[0], px[1]), vec2(px[2], px[3]));
        ([b.x, b.y, b.w, b.h], b.px) = normalized(r);
        b
    });
    l.bays.retain(|_, r| relocate_rect(r));
    l.bays.extend(mixer.map(|b| ("bay-piano".to_string(), b)));
    l.wheels.retain(|_, r| relocate_rect(r));
    l.oleds.clear();
    l.drawbars.clear();
    l.drawbar_ladders.clear();
    l.knobs.retain_mut(|k| relocate!(k));
    l.buttons.retain_mut(|b| relocate!(b));
    l.keys.retain_mut(|k| relocate!(k));
    // Addressed by position: hidden ones are parked off the plate.
    for f in &mut l.faders {
        relocate_rect(f);
    }
    for seg in l.fader_ladders.iter_mut().flatten() {
        relocate_rect(seg);
    }
    for t in &mut l.tris {
        relocate!(t);
    }
    for led in &mut l.leds {
        relocate!(led);
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use nord_gui::baked::BAKED_LAYOUT_JSON;

    fn full() -> BakedPanelLayout {
        serde_json::from_str(BAKED_LAYOUT_JSON).expect("layout json")
    }

    #[test]
    fn only_master_piano_and_effects_remain() {
        let l = lite_layout(full());
        let bays: Vec<&str> = l.bays.keys().map(String::as_str).collect();
        assert_eq!(bays, ["bay-fx", "bay-master", "bay-piano"]);
        let b: Vec<usize> = l.buttons.iter().map(|b| b.index).collect();
        assert!(b.is_empty(), "{b:?}");
        let k: Vec<usize> = l.knobs.iter().map(|k| k.index).collect();
        assert_eq!(k, [0, 1]);
        assert!(l.oleds.is_empty() && l.drawbars.is_empty());
        assert_eq!((l.wheels.len(), l.keys.len()), (2, 88));
    }

    #[test]
    fn the_effects_are_taken_out_complete_and_lie_on_the_plate() {
        let fx = effect_controls(full());
        let k: Vec<usize> = fx.knobs.iter().map(|k| k.index).collect();
        assert_eq!(k, (17..=30).collect::<Vec<_>>());
        let b: Vec<usize> = fx.buttons.iter().map(|b| b.index).collect();
        assert_eq!(b, (78..=96).collect::<Vec<_>>());
        assert_eq!((fx.leds.len(), fx.tris.len()), (45, 24));
        let rotary = master_controls(full());
        assert_eq!((rotary.buttons.len(), rotary.leds.len()), (3, 7));
        let on = |x: f32| x > 0.0 && x * LITE_W < MIXER_X;
        assert!(rotary.buttons.iter().all(|c| on(c.x)));
        let on = |x: f32, y: f32| x * LITE_W >= MIXER_X + MIXER_W && x < 1.0 && y > 0.0;
        assert!(fx.knobs.iter().all(|c| on(c.x, c.y)));
        assert!(fx.buttons.iter().all(|c| on(c.x, c.y)));
        assert!(fx.leds.iter().all(|c| on(c.x, c.y)));
        assert!(fx.tris.iter().all(|c| on(c.x, c.y)));
        for (i, led) in full().leds.iter().enumerate() {
            assert_eq!(led.index, i, "the lights are known by their place");
        }
    }

    #[test]
    fn position_addressed_lists_keep_their_length_and_park_the_hidden_ones() {
        let (f, l) = (full(), lite_layout(full()));
        assert_eq!(l.leds.len(), f.leds.len());
        assert_eq!(l.tris.len(), f.tris.len());
        assert_eq!(l.faders.len(), 7);
        let shown: Vec<bool> = l.faders.iter().map(|r| r.x > 0.0).collect();
        assert_eq!(shown, [false; 7], "the mixer has its own");
        for t in &l.tris {
            assert!(t.x < -1.0, "{}", t.group);
        }
        for id in [
            "org-a",
            "syn-a",
            "fxf-org-a",
            "fxf-pno-b",
            "fxf-syn-c",
            "rotary-organ",
        ] {
            let led = l.leds.iter().find(|x| x.id.as_deref() == Some(id));
            assert!(led.is_some_and(|x| x.x < -1.0), "{id} is hidden");
        }
    }

    #[test]
    fn every_visible_control_lies_on_the_plate_and_the_keys_stay_in_order() {
        let l = lite_layout(full());
        for b in &l.buttons {
            assert!(b.x > 0.0 && b.x + b.w < 1.0 && b.y > 0.0 && b.y + b.h < 1.0);
        }
        let whites: Vec<&nord_gui::baked::BakedKey> = l.keys.iter().filter(|k| !k.black).collect();
        assert_eq!(whites.len(), 52);
        for p in whites.windows(2) {
            assert!(p[0].x < p[1].x);
            assert!(
                (p[0].x + p[0].w - p[1].x).abs() < 0.002,
                "no gap or overlap"
            );
        }
        assert!(whites[0].x * LITE_W >= CHEEK);
        assert!((whites[51].x + whites[51].w) * LITE_W <= LITE_W - CHEEK + 1.0);
    }

    #[test]
    fn the_mixer_lies_between_the_master_strip_and_the_effects() {
        let l = lite_layout(full());
        let (b, fx) = (&l.bays["bay-piano"], &l.bays["bay-fx"]);
        assert!(l.bays["bay-master"].x + l.bays["bay-master"].w <= b.x);
        assert!(b.x + b.w <= fx.x);
        for c in l.buttons.iter().filter(|c| c.y < b.y + b.h) {
            assert!(c.x + c.w <= b.x || c.x >= b.x + b.w, "button {}", c.index);
        }
    }
}
