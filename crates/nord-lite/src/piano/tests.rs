//! The piano bay from the mouse to the engine, control by control.

use super::strip::{CHANNEL, CHANNEL_STEP, EDIT_FX, FX, PARTS};
use super::*;
use crate::bay::desk::{Desk, Work};
use crate::bay::{full_layout, PIANO};
use crate::catalog::scan;
use crate::effects::Effects;
use crate::fixture::{npno, preset, StrokeSpec, TempDir};
use crate::groups::{resolve, sort};
use crate::layout::LITE_W;
use crate::sections::{Saved, Sections};
use crate::slots::Slots;
use crate::sources::Sources;
use crate::strips::PIANO_STRIP;
use crossbeam_channel::Receiver;
use egui::{pos2, vec2, Event, MouseWheelUnit, Pos2};
use nord_core::engine::{PianoRack, Stage4Engine};
use nord_core::piano::{PianoLayer, PianoTimbre, VelocityTouch};
use nord_core::render_opts::FirmwareOptions;
use nord_gui::audio::{apply_audio_command, standalone_engine, AudioCommand, AudioHandle};
use nord_gui::panel::ui_state::fx::ChainUi;

pub(super) struct Bench {
    desk: Desk,
    layout: BakedPanelLayout,
    bay: PianoBay,
    pub slots: Slots,
    pub sections: Sections,
    sources: Sources,
    pub effects: Effects,
    pub channel: usize,
    pub audio: AudioHandle,
    rx: Receiver<AudioCommand>,
    pub engine: Stage4Engine,
    to_effects: bool,
}

impl Bench {
    /// Channel 3 in the hand; the library has two electric pianos, a grand and a layered preset.
    fn new(tag: &str) -> Self {
        let dir = TempDir::new(tag);
        let spec = StrokeSpec {
            pages: 8,
            ..StrokeSpec::default()
        };
        for (name, kind) in [("EP a", 2), ("EP b", 2), ("Grand", 0)] {
            let raw = npno(name, kind, 1, std::slice::from_ref(&spec));
            dir.write(&format!("{name}.npno"), &raw);
        }
        let both = preset(&[("EP a", 1.0, 0), ("Grand", 0.5, 1)]);
        dir.write("Both.ns4n", &both);
        let mut sources = Sources::default();
        sources.items = scan(dir.path()).expect("scan");
        resolve(&mut sources.items);
        sort(&mut sources.items);
        let mut b = Self::with(sources);
        // Everything is read before the folder goes.
        for title in ["Grand", "EP b", "Both", "EP a"] {
            b.load(title);
        }
        b
    }

    pub fn with(sources: Sources) -> Self {
        let (audio, rx) = AudioHandle::new();
        audio.meter().set_sample_rate(48_000);
        let chains = Saved::default().chains(ChainUi::default());
        Self {
            desk: Desk::default(),
            layout: full_layout(),
            bay: PianoBay::default(),
            slots: Slots::new(FirmwareOptions::default()),
            sections: Sections::new(&Saved::default()),
            sources,
            effects: Effects::new(chains, crate::plate::effect_controls(), &audio),
            channel: 2,
            audio,
            rx,
            engine: standalone_engine(48_000.0),
            to_effects: false,
        }
    }

    fn load(&mut self, title: &str) {
        let item = self.sources.items.iter().find(|i| i.title == title);
        self.slots.request(self.channel, item.expect("a piano"));
        self.settle();
    }

    pub fn settle(&mut self) {
        for _ in 0..60_000 {
            self.slots.poll(&self.audio);
            if self.slots.rack.ready() && !self.slots.loader.busy() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.pump();
    }

    fn pump(&mut self) {
        self.sections.sync(&self.audio);
        for cmd in self.rx.try_iter() {
            apply_audio_command(cmd, &mut self.engine, &mut 1.0);
        }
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
        let (bay, l, effects) = (&mut self.bay, &self.layout, &mut self.to_effects);
        let mut show = |ui: &mut Ui, lite: Rect| {
            let c = Canvas {
                p: ui.painter().clone(),
                origin: lite.min,
                u: lite.width() / LITE_W,
            };
            *effects |= bay.show(ui, lite, l, &c, &mut hand);
        };
        work(&mut self.desk, &mut show);
        self.pump();
    }

    fn at(&mut self, at: Pos2, right: bool) {
        self.run(&mut |desk, show| desk.click(at, right, show));
    }

    pub fn press(&mut self, button: usize, right: bool) {
        let b = self.layout.buttons.iter().find(|b| b.index == button);
        let at = Desk::spot(PIANO, b.expect("button").px, 0.0);
        self.at(at, right);
    }

    fn click(&mut self, [x, y, w, h]: [f32; 4]) {
        self.at(pos2(x + w * 0.5, y + h * 0.5), false);
    }

    /// Piano `part` of the channel in the engine.
    fn piano(&mut self, part: usize) -> &mut PianoLayer {
        let rack: &mut PianoRack = self.engine.piano_rack_mut().expect("rack");
        rack.layers_mut()
            .nth(self.channel * 2 + part)
            .expect("a piano")
    }

    fn lit(&mut self) -> Vec<usize> {
        let hand = Hand {
            slots: &mut self.slots,
            sections: &mut self.sections,
            sources: &mut self.sources,
            effects: &mut self.effects,
            channel: &mut self.channel,
            audio: &self.audio,
        };
        let lit = LEDS.filter(|n| buttons::led(&hand, self.bay.part, *n));
        lit.collect()
    }
}

#[test]
fn every_button_reaches_the_engine_and_its_light() {
    let mut b = Bench::new("piano-buttons");
    // Sustain pedal, all four zones, string resonance, pedal noise and medium touch are the start.
    assert_eq!(b.lit(), [26, 27, 29, 30, 37, 38, 39, 40, 42, 43, 46]);
    let timbres = [
        PianoTimbre::Soft,
        PianoTimbre::Mid,
        PianoTimbre::Bright,
        PianoTimbre::Dyno1,
        PianoTimbre::Dyno2,
        PianoTimbre::Off,
    ];
    for want in timbres {
        b.press(19, false);
        assert_eq!(b.piano(0).timbre, want);
    }
    for want in [
        VelocityTouch::Light,
        VelocityTouch::Heavy,
        VelocityTouch::Medium,
    ] {
        b.press(24, false);
        assert_eq!(b.piano(0).touch, want);
    }
    for want in [1, 2, 3, 0] {
        b.press(23, false);
        b.press(25, false);
        let p = b.piano(0);
        assert_eq!((p.unison, p.dyn_comp), (want, want));
    }
    for (button, want) in [(21, 1), (21, 2), (21, 2), (20, 1), (20, 0), (20, -1)] {
        b.press(button, false);
        assert_eq!(b.piano(0).octave_shift, want);
    }
    for want in [(true, true), (false, false), (true, false), (false, true)] {
        b.press(22, false);
        let p = b.piano(0);
        assert_eq!((p.soft_release, p.string_resonance_enabled), want);
    }
    b.press(22, true);
    assert!(!b.piano(0).pedal_noise_enabled);
    b.press(17, true);
    b.press(18, true);
    assert!(!b.engine.pedals.sustped[2] && b.engine.pedals.pstick[2]);
    b.press(16, true);
    b.press(16, false);
    let strip = b.slots.slots[2].strip;
    assert!(strip.solo && strip.mute && !b.lit().contains(&27));
    b.sections.split.toggle();
    b.press(21, true);
    assert_eq!(b.sections.split.piano, 0b0011);
    b.press(20, true);
    assert_eq!(b.sections.split.piano, 0b1111);
}

#[test]
fn both_pianos_of_a_layered_sound_are_edited_one_by_one() {
    let mut b = Bench::new("piano-layers");
    b.press(18, false);
    assert_eq!(b.bay.part, 0, "a single piano has no B");
    b.load("Both");
    assert_eq!(b.slots.parts(2), 2);
    b.press(18, false);
    assert_eq!(b.bay.part, 1);
    b.press(21, false);
    b.press(19, false);
    assert_eq!((b.piano(0).octave_shift, b.piano(1).octave_shift), (0, 2));
    assert_eq!(b.piano(0).timbre, PianoTimbre::Off);
    assert_eq!(b.piano(1).timbre, PianoTimbre::Soft);
    // Again: off, and the faders are the balance.
    b.press(18, false);
    assert!(!b.lit().contains(&32) && b.lit().contains(&29));
    b.press(18, false);
    assert!(b.lit().contains(&32));
    let fader = Desk::spot(PIANO, b.layout.faders[3].px, -0.4);
    b.at(fader, false);
    let (at, on) = b.slots.balance(2, 1).expect("layered");
    assert!(at > 0.98 && on);
    let level = b.slots.slots[2].strip.level;
    assert_eq!(level, crate::strip::Strip::default().level);
    b.click(PARTS[0]);
    assert_eq!(b.bay.part, 0);
}

#[test]
fn the_type_button_the_dial_and_the_strip_choose_sounds() {
    let mut b = Bench::new("piano-choose");
    let now = |b: &Bench| b.slots.slots[2].current().map(|c| c.title.clone());
    assert_eq!(now(&b).as_deref(), Some("EP a"));
    let dial = b.layout.knobs.iter().find(|k| k.index == DIAL);
    let at = Desk::spot(PIANO, dial.expect("dial").px, 0.0);
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        modifiers: Default::default(),
    };
    b.run(&mut |desk, show| {
        desk.hover(at, show);
        desk.frame(vec![wheel.clone()], show);
    });
    assert_eq!(now(&b).as_deref(), Some("EP b"));
    b.click(PIANO_STRIP.steps[0]);
    assert_eq!(now(&b).as_deref(), Some("EP a"));
    b.settle();
    b.press(26, false);
    assert_eq!(now(&b).as_deref(), Some("Grand"));
    for click in 0..3 {
        match click {
            0 => b.at(at, false),
            1 => b.press(26, true),
            _ => b.click(PIANO_STRIP.name),
        }
        assert!(std::mem::take(&mut b.sources.show_pianos), "{click}");
    }
    b.click(FX);
    assert!(!b.slots.slots[2].strip.fx);
    b.click(EDIT_FX);
    assert!(b.to_effects);
    let [x, y, w, h] = CHANNEL;
    b.click([x + 6.0 * CHANNEL_STEP, y, w, h]);
    assert_eq!(b.channel, 6);
}
