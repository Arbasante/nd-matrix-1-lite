//! The tabs and the strip beside the bays, worked with the mouse.

use super::*;
use crate::bay::desk::{Desk, Work};
use crate::fixture::TempDir;
use crate::npno_file::NpnoLocation;
use crate::patches::PatchItem;
use crate::sections::{Saved, Sections};
use crate::slots::Slots;
use crate::strips::PIANO_STRIP;
use egui::Event;
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::AudioHandle;
use nord_gui::panel::ui_state::fx::ChainUi;

struct Window {
    desk: Desk,
    tabs: Tabs,
    effects: Effects,
    slots: Slots,
    sections: Sections,
    sources: Sources,
    channel: usize,
    audio: AudioHandle,
}

impl Window {
    fn new() -> Self {
        let (audio, _) = AudioHandle::new();
        let chains = Saved::default().chains(ChainUi::default());
        let mut w = Self {
            desk: Desk::default(),
            tabs: Tabs::new(Tab::Effects),
            effects: Effects::new(chains, plate::effect_controls(), &audio),
            slots: Slots::new(FirmwareOptions::default()),
            sections: Sections::new(&Saved::default()),
            sources: Sources::default(),
            channel: 0,
            audio,
        };
        w.run(&mut |desk, show| desk.frame(vec![], show));
        w
    }

    fn run(&mut self, work: &mut Work<'_>) {
        let mut hand = Hand {
            slots: &mut self.slots,
            sections: &mut self.sections,
            sources: &mut self.sources,
            effects: &mut self.effects,
            channel: &mut self.channel,
            audio: &self.audio,
        };
        let (desk, tabs) = (&mut self.desk, &mut self.tabs);
        let mut show = |ui: &mut Ui, lite: Rect| tabs.show(ui, lite, &mut hand);
        work(desk, &mut show);
    }

    fn click(&mut self, [x, y, w, h]: [f32; 4], right: bool) {
        let at = pos2(x + w * 0.5, y + h * 0.5);
        self.run(&mut |desk, show| desk.click(at, right, show));
    }

    fn tab(&mut self, n: usize, right: bool) {
        let [x, y, w, h] = TABS;
        self.click([x + n as f32 * TAB_STEP, y, w, h], right);
        // The bay is drawn from the next frame on.
        self.run(&mut |desk, show| desk.frame(vec![], show));
    }
}

#[test]
fn a_tab_opens_its_bay_and_the_right_button_switches_the_section() {
    let mut w = Window::new();
    assert_eq!(w.effects.focus, focus::PIANO);
    w.tab(2, false);
    assert_eq!((w.tabs.open, w.effects.focus), (Tab::Organ, focus::ORGAN));
    // Buttons of the open bay work, those of the closed ones do not.
    let organ_on = w.tabs.layout.buttons.iter().find(|b| b.index == 3);
    let at = Desk::spot(ORGAN, organ_on.expect("ON").px, 0.0);
    w.run(&mut |desk, show| desk.click(at, false, show));
    assert!(w.sections.organ.state.on);
    w.tab(3, false);
    w.run(&mut |desk, show| desk.click(at, false, show));
    assert!(w.sections.organ.state.on);
    w.sections.synth.state.focus = 2;
    w.sections.synth.refresh();
    w.tab(2, true);
    w.tab(3, true);
    assert!(!w.sections.organ.state.on && w.sections.synth.state.on);
    assert_eq!(w.tabs.open, Tab::Synth, "switching does not open");
    // The piano tab works on the channel in the hand.
    w.channel = 4;
    w.tab(1, true);
    assert!(w.slots.slots[4].strip.mute && !w.slots.slots[0].strip.mute);
    w.tab(3, false);
    // Back in the effects, the last layer is the one that is edited.
    w.tab(0, false);
    assert_eq!(
        (w.tabs.open, w.effects.focus),
        (Tab::Effects, focus::SYNTH.start + 2)
    );
}

#[test]
fn the_window_keeps_its_size_and_the_strips_stay_beside_the_bays() {
    let inside = |r: Rect, [x, y, w, h]: [f32; 4]| {
        r.contains_rect(Rect::from_min_size(pos2(x, y), vec2(w, h)))
    };
    let room = Rect::from_min_size(pos2(ROOM[0], ROOM[1]), vec2(ROOM[2], ROOM[3]));
    let organ_end = ROOM[0] + ORGAN.area()[2];
    for (s, left, top) in [
        (ORGAN_STRIP, organ_end, 60.0),
        (SYNTH_STRIP, ROOM[0], 360.0),
        (PIANO_STRIP, ROOM[0] + PIANO.area()[2], 60.0),
    ] {
        let free = Rect::from_min_max(pos2(left, top), room.max);
        let fields = [s.name, s.split, s.piano, s.tempo, s.error];
        for r in fields.into_iter().chain(s.steps).chain(s.key).chain(s.wave) {
            assert!(inside(free, r), "{r:?} in {free:?}");
        }
    }
    let [x, y, w, h] = TABS;
    assert!(inside(room, [x, y, w + 3.0 * TAB_STEP, h]));
}

#[test]
fn the_strip_chooses_steps_splits_and_sets_the_tempo() {
    let dir = TempDir::new("tabs");
    let mut w = Window::new();
    w.sources.patches = ["A", "B"]
        .map(|n| {
            let name = format!("Synth Preset/Bank 1/{n}.ns4y");
            let at = NpnoLocation::whole_file(&dir.write(&name, b"")).expect("file");
            PatchItem::new(&name, at).expect("patch")
        })
        .to_vec();
    w.tab(3, false);
    let s = SYNTH_STRIP;
    w.click(s.name, false);
    assert_eq!(w.sources.show.take(), Some(PatchKind::Synth));
    w.click(s.wave.expect("wave"), false);
    assert_eq!(w.sources.show.take(), Some(PatchKind::Sample));
    w.click(s.steps[1], false);
    let now = w
        .sections
        .current(PatchKind::Synth)
        .map(|p| p.title.clone());
    assert_eq!(now.as_deref(), Some("A"));
    w.click(s.steps[1], false);
    let now = w
        .sections
        .current(PatchKind::Synth)
        .map(|p| p.title.clone());
    assert_eq!(now.as_deref(), Some("B"));
    w.click(s.steps[0], false);
    let now = w
        .sections
        .current(PatchKind::Synth)
        .map(|p| p.title.clone());
    assert_eq!(now.as_deref(), Some("A"));

    w.click(s.split, false);
    w.click(s.key[2], false);
    w.click(s.key[2], false);
    w.click(s.key[0], false);
    assert!(w.sections.split.on && w.sections.split.note() == 61);
    for zones in [0b0011, 0b1100, 0b1111] {
        w.click(s.piano, false);
        assert_eq!(w.sections.split.piano, zones);
    }
    let [x, y, tw, h] = s.tempo;
    let at = pos2(x + tw * 0.5, y + h * 0.5);
    w.run(&mut |desk, show| desk.drag(at, at - vec2(0.0, 60.0), show));
    let up = w.sections.tempo.bpm - 120.0;
    assert!((14.0..=20.0).contains(&up), "{up}");
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, -1.0),
        modifiers: Default::default(),
    };
    w.run(&mut |desk, show| {
        desk.hover(at, show);
        desk.frame(vec![wheel.clone()], show);
    });
    assert_eq!(w.sections.tempo.bpm, 119.0 + up);

    // An error lies over the wave until it is clicked away.
    w.sections.error = Some("broken".into());
    w.click(s.error, false);
    assert!(w.sections.error.is_none() && w.sources.show.is_none());
}
