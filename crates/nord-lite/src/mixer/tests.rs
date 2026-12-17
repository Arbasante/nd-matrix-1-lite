//! The LIVE mixer worked with the mouse.

use super::column::{BUTTON_STEP, BUTTON_Y, FIRST_X, PANEL};
use super::*;
use crate::catalog::scan;
use crate::effects::Effects;
use crate::fixture::{npno, StrokeSpec, TempDir};
use crate::layout::lite_h;
use crate::sections::{Saved, Sections};
use crate::sources::Sources;
use egui::{pos2, vec2, Pos2};
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::AudioHandle;
use nord_gui::panel::ui_state::fx::ChainUi;

struct Desk {
    ctx: egui::Context,
    mixer: Mixer,
    slots: Slots,
    sections: Sections,
    sources: Sources,
    effects: Effects,
    channel: usize,
    audio: AudioHandle,
    open: Option<Tab>,
}

impl Desk {
    fn new() -> Self {
        let audio = AudioHandle::new().0;
        let chains = Saved::default().chains(ChainUi::default());
        Self {
            ctx: egui::Context::default(),
            mixer: Mixer::default(),
            slots: Slots::new(FirmwareOptions::default()),
            sections: Sections::new(&Saved::default()),
            sources: Sources::default(),
            effects: Effects::new(chains, crate::plate::effect_controls(), &audio),
            channel: 0,
            audio,
            open: None,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        let plate = Rect::from_min_size(Pos2::ZERO, vec2(LITE_W, lite_h()));
        let input = egui::RawInput {
            screen_rect: Some(plate),
            events,
            ..Default::default()
        };
        let ctx = self.ctx.clone();
        let _ = ctx.run(input, |ctx| {
            let mut hand = Hand {
                slots: &mut self.slots,
                sections: &mut self.sections,
                sources: &mut self.sources,
                effects: &mut self.effects,
                channel: &mut self.channel,
                audio: &self.audio,
            };
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    self.open = self.mixer.show(ui, plate, &mut hand).or(self.open);
                });
        });
        // As the window does after the mixer.
        let hand = self.channel;
        self.sections
            .follow_channel(&mut self.slots, hand, &self.audio);
    }

    /// Clicks plate pixel `(x, y)` of column `i`.
    fn click(&mut self, i: usize, x: f32, y: f32) {
        let pos = pos2(FIRST_X + i as f32 * STRIP_W + x, y);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![]);
        self.frame(vec![egui::Event::PointerMoved(pos), button(true)]);
        self.frame(vec![button(false)]);
    }

    /// Drags from plate pixel `(x, y)` of column `i` by `up` points upwards.
    fn drag_up(&mut self, i: usize, x: f32, y: f32, up: f32) {
        let pos = pos2(FIRST_X + i as f32 * STRIP_W + x, y);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![]);
        self.frame(vec![egui::Event::PointerMoved(pos), button(pos, true)]);
        let mut at = pos;
        for _ in 0..8 {
            at.y -= up / 8.0;
            self.frame(vec![egui::Event::PointerMoved(at)]);
        }
        self.frame(vec![button(at, false)]);
    }

    /// Clicks button `k` of column `i`.
    fn press(&mut self, i: usize, k: usize) {
        self.click(i, 37.0, BUTTON_Y + 14.0 + k as f32 * BUTTON_STEP);
    }
}

#[test]
fn each_button_acts_on_its_own_channel_and_selects_it() {
    let mut d = Desk::new();
    d.press(3, 0);
    d.press(5, 1);
    d.press(6, 2);
    let on = |f: fn(&Strip) -> bool| -> Vec<usize> {
        (0..CHANNELS)
            .filter(|i| f(&d.slots.slots[*i].strip))
            .collect()
    };
    assert_eq!(on(|s| s.mute), [3]);
    assert_eq!(on(|s| s.solo), [5]);
    assert_eq!(on(|s| !s.fx), [6]);
    assert_eq!((d.channel, d.open), (6, None), "playing opens no tab");
    // The empty part beside the pan knob.
    d.click(1, 44.0, PAN.0 + 18.0);
    assert_eq!(d.channel, 1);
    assert_eq!(d.slots.slots[1].strip, Strip::default());
    d.click(2, 6.0, PANEL.0 + 8.0);
    assert_eq!((d.channel, d.open), (2, Some(Tab::Piano)));
}

#[test]
fn a_click_low_on_a_fader_turns_only_that_channel_down() {
    let mut d = Desk::new();
    let low = FADER.0 + FADER.1 - 12.0;
    d.click(7, 14.0, low);
    assert!(d.slots.slots[7].strip.level < 0.1);
    let rest = &d.slots.slots[..7];
    assert!(rest.iter().all(|s| s.strip == Strip::default()));
    d.click(8, 14.0, low);
    assert!(d.sections.organ.state.volume < 0.1 && d.sections.synth.state.volume == 1.0);
    // The fader of the synth is the one of its channel.
    d.sections.synth.state.on = true;
    d.sections.synth_to(3);
    d.click(3, 14.0, low);
    assert!(d.sections.synth.state.volume < 0.1);
    assert!(d.slots.slots[3].strip.level < 0.1);
}

#[test]
fn the_organ_has_the_buttons_of_a_piano_and_the_synth_those_of_its_channel() {
    let mut d = Desk::new();
    for k in 0..3 {
        d.press(8, k);
    }
    let organ = &d.sections.organ;
    assert!(organ.state.on && organ.solo);
    d.sections.synth.state.on = true;
    d.sections.synth_to(4);
    d.press(4, 1);
    d.press(4, 2);
    assert!(d.slots.slots[4].strip.solo && d.sections.synth.solo);
    let lit: Vec<bool> = d.effects.chains.iter().map(|c| c.all_on).collect();
    assert_eq!(
        lit,
        [false, true, false, false, false],
        "organ and synth dry"
    );
    d.press(8, 0);
    assert!(!d.sections.organ.state.on && !d.sections.organ.solo);
    for (column, tab) in [(8, Tab::Organ), (4, Tab::Synth)] {
        d.click(column, 6.0, PANEL.0 + 8.0);
        assert_eq!(d.open, Some(tab));
        d.open = None;
        d.click(column, 25.0, NAME.0 + 10.0);
        assert!(d.mixer.picker.is_some() && d.mixer.from == column);
        d.mixer.close_list();
    }
    // Only one channel holds the synth.
    d.sections.synth_to(6);
    d.frame(vec![]);
    assert_eq!(d.sections.synth_at, Some(6));
}

#[test]
fn a_piano_chosen_on_the_synth_channel_takes_its_place() {
    let dir = TempDir::new("synth_place");
    dir.write("a.npno", &npno("a", 0, 1, &[StrokeSpec::default()]));
    let mut d = Desk::new();
    d.sources.items = scan(dir.path()).expect("scan");
    d.sections.synth.state.on = true;
    d.sections.synth_to(2);
    d.frame(vec![]);
    d.mixer.open_list(2);
    d.frame(vec![]);
    let enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    d.frame(vec![enter]);
    assert!(d.slots.slots[2].current().is_some());
    assert_eq!(d.sections.synth_at, None, "the synth left");
    assert!(!d.sections.synth_present());
}
#[test]
fn the_name_opens_the_list_of_its_channel_and_closes_it_again() {
    let mut d = Desk::new();
    let y = NAME.0 + 10.0;
    d.click(2, 25.0, y);
    assert_eq!(d.mixer.picker.as_ref().map(|p| p.channel), Some(2));
    // Far to the right, over the effects.
    d.click(0, LITE_W - FIRST_X - 20.0, y);
    assert!(d.mixer.picker.is_none());
    d.sources.show_pianos = true;
    d.frame(vec![]);
    assert_eq!(d.mixer.picker.as_ref().map(|p| p.channel), Some(2));
    d.mixer.close_list();
    assert!(d.mixer.picker.is_none());
}

#[test]
fn the_arrows_step_through_the_group_of_the_channel() {
    let dir = TempDir::new("arrows");
    for (name, kind) in [("a", 0), ("b", 0), ("c", 0), ("ep", 2)] {
        let raw = npno(name, kind, 1, &[StrokeSpec::default()]);
        dir.write(&format!("{name}.npno"), &raw);
    }
    let mut d = Desk::new();
    d.sources.items = scan(dir.path()).expect("scan");
    let mut seen = Vec::new();
    for k in [4, 4, 4, 4, 3] {
        d.press(2, k);
        let now = d.slots.slots[2].current().expect("a sound");
        seen.push(now.title.clone());
    }
    assert_eq!(seen, ["a", "b", "c", "a", "c"], "never the EP");
    assert_eq!((d.channel, d.open), (2, None));
    assert!(d.slots.slots[1].current().is_none());
    assert_eq!(d.slots.slots[2].strip, Strip::default());
}

#[test]
fn the_gain_knob_of_the_synth_channel_turns_it_up_and_leaves_the_rest() {
    let mut d = Desk::new();
    d.sections.synth.state.on = true;
    d.sections.synth_to(5);
    d.frame(vec![]);
    let x = synth_strip::gain_x() + PAN.1 * 0.5;
    d.drag_up(5, x, PAN.0 + PAN.1 * 0.5, 30.0);
    let gain = d.sections.synth.state.gain;
    assert!(gain > 0.3, "{gain}");
    assert_eq!(d.sections.synth.state.volume, 1.0, "the fader stays");
    assert!(d.slots.slots.iter().all(|s| s.strip == Strip::default()));
    // The pan knob beside it is the channel's.
    let x = synth_strip::pan_x(true) + PAN.1 * 0.5;
    d.drag_up(5, x, PAN.0 + PAN.1 * 0.5, 30.0);
    let pan = d.slots.slots[5].strip.pan;
    assert!(pan > 0.3 && d.sections.synth.channel_pan == pan, "{pan}");
}

#[test]
fn the_buttons_under_the_names_switch_the_banks_and_the_one_under_the_organ_saves() {
    let mut d = Desk::new();
    let y = super::column::BANK.0 + 10.0;
    d.click(2, 25.0, y);
    assert_eq!(d.mixer.pressed.take(), Some(BankPress::Switch(2)));
    d.click(8, 25.0, y);
    assert_eq!(d.mixer.pressed.take(), Some(BankPress::Save));
    assert_eq!(d.channel, 0, "a bank button leaves the channel in the hand");
}
