//! The bay from the mouse to the sound: what a click and a drag do in the engine.

use super::*;
use crate::layout::{effect_controls, lite_h};
use crossbeam_channel::Receiver;
use egui::{pos2, vec2, Event, PointerButton, Pos2};
use nord_core::engine::Stage4Engine;
use nord_core::fx::{AmpCabinet, LayerFxChain, Mod1Type, Mod2Type, ReverbModel};
use nord_gui::audio::apply_audio_command;
use nord_gui::baked::BAKED_LAYOUT_JSON;

/// Frames the amp stage of the rack holds the whole signal back.
const LATENCY: usize = 6;

struct Bay {
    ctx: egui::Context,
    fx: Effects,
    audio: AudioHandle,
    rx: Receiver<AudioCommand>,
    engine: Stage4Engine,
    time: f64,
}

impl Bay {
    fn new() -> Self {
        let full = serde_json::from_str(BAKED_LAYOUT_JSON).expect("layout");
        let (audio, rx) = AudioHandle::new();
        let mut bay = Self {
            ctx: egui::Context::default(),
            fx: Effects::new(Default::default(), effect_controls(full), &audio),
            audio,
            rx,
            engine: Stage4Engine::new(48_000.0),
            time: 0.0,
        };
        bay.frame(vec![]);
        bay
    }

    /// One frame of the window; the engine gets what it sent.
    fn frame(&mut self, events: Vec<Event>) {
        let plate = Rect::from_min_size(Pos2::ZERO, vec2(LITE_W, lite_h()));
        self.time += 0.02;
        let input = egui::RawInput {
            screen_rect: Some(plate),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let ctx = self.ctx.clone();
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| self.fx.show(ui, plate, &self.audio));
        });
        for cmd in self.rx.try_iter() {
            apply_audio_command(cmd, &mut self.engine, &mut 1.0);
        }
    }

    fn pointer(&mut self, at: Pos2, button: PointerButton, pressed: bool) {
        let press = Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![Event::PointerMoved(at), press]);
    }

    /// Rests the mouse at `at` long enough for the tooltip to come up and find its place.
    fn hover(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.time += 1.0;
        (0..4).for_each(|_| self.frame(vec![]));
    }

    fn press(&mut self, index: usize, button: PointerButton) {
        let found = self.fx.controls.buttons.iter().find(|b| b.index == index);
        let b = found.expect("button");
        let at = pos2((b.x + b.w * 0.5) * LITE_W, (b.y + b.h * 0.5) * lite_h());
        self.hover(at);
        self.pointer(at, button, true);
        self.pointer(at, button, false);
        // Long enough that the next click is not a double click.
        self.time += 1.0;
    }

    fn click(&mut self, index: usize) {
        self.press(index, PointerButton::Primary);
    }

    /// Drags knob `index` up by `up` points.
    fn drag(&mut self, index: usize, up: f32) {
        let found = self.fx.controls.knobs.iter().find(|k| k.index == index);
        let k = found.expect("knob");
        let at = pos2((k.x + k.w * 0.5) * LITE_W, (k.y + k.h * 0.5) * lite_h());
        self.hover(at);
        self.pointer(at, PointerButton::Primary, true);
        for step in 1..=10 {
            let to = at - vec2(0.0, up * step as f32 / 10.0);
            self.frame(vec![Event::PointerMoved(to)]);
        }
        self.pointer(at - vec2(0.0, up), PointerButton::Primary, false);
        self.time += 1.0;
    }

    fn chain(&self) -> &LayerFxChain {
        &self.engine.fx_chains[2]
    }

    /// What the rack plays after one sample of sound.
    fn response(&mut self, seconds: f32) -> Vec<f32> {
        let fx = &mut self.engine.fx_chains[2];
        (0..(seconds * 48_000.0) as usize)
            .map(|n| fx.process_frame([if n == 0 { 1.0 } else { 0.0 }; 2])[0])
            .collect()
    }

    /// Milliseconds from a sound to its first echo.
    fn first_echo(&mut self) -> f32 {
        let out = self.response(2.0);
        let n = (100..out.len()).find(|n| out[*n].abs() > 0.02);
        (n.expect("an echo") - LATENCY) as f32 / 48.0
    }

    /// Loudest sample from 0.1 s to 1 s after a sound.
    fn tail(&mut self) -> f32 {
        let out = self.response(1.0);
        out[4800..].iter().fold(0.0f32, |m, x| m.max(x.abs()))
    }
}

#[test]
fn the_start_state_is_the_engines_and_the_lights_tell_it() {
    let bay = Bay::new();
    let c = bay.chain();
    assert!(!c.delay_enabled && !c.comp_enabled);
    assert_eq!(c.reverb_model, ReverbModel::Stage);
    let lit = |n| switches::led(bay.fx.chain(), n, 500) == Some(true);
    // Delay, reverb, Mod 1, Mod 2, amp.
    let lights = [175, 185, 153, 157, 161].map(lit);
    assert_eq!(lights, [false, true, false, false, false]);
}

#[test]
fn the_tempo_knob_moves_the_first_echo() {
    let mut bay = Bay::new();
    bay.click(96); // Reverb off.
    bay.click(92); // Delay on.
    assert!(bay.chain().delay_enabled);
    assert!((bay.first_echo() - 375.0).abs() < 0.1, "the default");
    bay.drag(26, 35.0);
    let ms = bay.chain().delay_time_ms;
    assert!(ms > 800.0 && ms < 1490.0, "{ms}");
    // Off and on: an empty line, at the new time.
    bay.click(92);
    bay.response(0.1);
    bay.click(92);
    let heard = bay.first_echo();
    assert!((heard - ms).abs() < 0.1, "set {ms}, heard {heard}");
}

#[test]
fn the_reverb_knob_respects_the_switch_and_sets_the_tail() {
    let mut bay = Bay::new();
    bay.click(96);
    bay.drag(30, 200.0);
    assert_eq!(bay.chain().reverb_model, ReverbModel::Off, "still off");
    assert!(bay.tail() < 1e-6);
    bay.click(96);
    assert_eq!(bay.chain().reverb_model, ReverbModel::Stage);
    assert_eq!(bay.chain().reverb_mix, 1.0);
    assert!(bay.tail() > 0.005);
}

#[test]
fn rates_and_tone_controls_reach_the_ends_of_their_ranges() {
    let mut bay = Bay::new();
    for button in [84, 86, 88, 93] {
        bay.click(button);
    }
    for knob in [17, 19, 23, 25, 29] {
        bay.drag(knob, 200.0);
    }
    bay.drag(22, -200.0);
    bay.drag(24, -200.0);
    let c = bay.chain();
    for (got, want) in [
        (c.mod1_rate_hz, 20.0),
        (c.mod2_rate_hz, 10.0),
        (c.eq_bass_db, 16.0),
        (c.eq_treble_db, 16.0),
        (c.eq_mid_db, -16.0),
        (c.eq_mid_freq_hz, 200.0),
        (c.comp_amount, 1.0),
    ] {
        assert!((got / want - 1.0).abs() < 1e-3, "{got} {want}");
    }
    assert!(c.comp_enabled);
    let mods = (c.mod1_type, c.mod2_type);
    assert_eq!(mods, (Mod1Type::AutoPan, Mod2Type::Phaser));
}

#[test]
fn right_click_and_shift_reach_the_second_functions() {
    let mut bay = Bay::new();
    bay.press(91, PointerButton::Secondary);
    assert!(bay.chain().delay_ping_pong);
    bay.click(switches::SHIFT);
    bay.click(90);
    assert!(bay.chain().delay_analog);
    bay.click(95);
    let model = bay.chain().reverb_model;
    assert_eq!(model, ReverbModel::Hall, "shift is used up");
    bay.click(87);
    assert_eq!(bay.chain().amp_cabinet, AmpCabinet::Off, "the amp is off");
    bay.click(88);
    assert_eq!(bay.chain().amp_cabinet, AmpCabinet::Small);
}

#[test]
fn the_master_switch_turns_every_unit_off_and_on_again() {
    let mut bay = Bay::new();
    bay.click(92);
    for on in [false, true] {
        bay.click(78);
        assert_eq!(bay.chain().delay_enabled, on);
        assert_eq!(bay.chain().reverb_model != ReverbModel::Off, on);
    }
}
