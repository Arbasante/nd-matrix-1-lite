//! The synth bay from the mouse to the engine, control by control.

use super::*;
use crate::bay::desk::{Desk, Work};
use crate::bay::{full_layout, SYNTH};
use crossbeam_channel::Receiver;
use egui::{vec2, Event, MouseWheelUnit, Pos2};
use nord_core::engine::Stage4Engine;
use nord_core::midi::MidiEvent;
use nord_core::synth::{ArpMode, FilterModel, VibratoMode};
use nord_gui::audio::apply_audio_command;
use nord_gui::baked::BakedPanelLayout;
use nord_gui::panel::ui_state::SynthPage;

pub struct Bay {
    desk: Desk,
    layout: BakedPanelLayout,
    synth: Synth,
    audio: AudioHandle,
    rx: Receiver<AudioCommand>,
    engine: Stage4Engine,
}

impl Bay {
    fn new() -> Self {
        let (audio, rx) = AudioHandle::new();
        let mut bay = Self {
            desk: Desk::default(),
            layout: full_layout(),
            synth: Synth::new(SynthState::default()),
            audio,
            rx,
            engine: Stage4Engine::new(48_000.0),
        };
        bay.synth.points = [true; 3];
        bay.synth.resend(&bay.audio);
        bay.run(&mut |desk, show| desk.frame(vec![], show));
        bay
    }

    /// Lets `work` use the mouse, then gives the engine what was sent; the number of commands.
    fn run(&mut self, work: &mut Work<'_>) -> usize {
        let (synth, l, audio) = (&mut self.synth, &self.layout, &self.audio);
        let mut show = |ui: &mut Ui, lite: Rect| synth.show(ui, lite, l, false, audio);
        work(&mut self.desk, &mut show);
        let sent: Vec<_> = self.rx.try_iter().collect();
        let n = sent.len();
        for cmd in sent {
            apply_audio_command(cmd, &mut self.engine, &mut 1.0);
        }
        n
    }

    fn click(&mut self, button: usize, right: bool) -> usize {
        let b = self.layout.buttons.iter().find(|b| b.index == button);
        let at = Desk::spot(SYNTH, b.expect("button").px, 0.0);
        self.run(&mut |desk, show| desk.click(at, right, show))
    }

    fn knob(&self, index: usize) -> Pos2 {
        let k = self.layout.knobs.iter().find(|k| k.index == index);
        Desk::spot(SYNTH, k.expect("knob").px, 0.0)
    }

    fn drag(&mut self, knob: usize, up: f32) -> usize {
        let at = self.knob(knob);
        self.run(&mut |desk, show| desk.drag(at, at - vec2(0.0, up), show))
    }
}

use egui::{Rect, Ui};

#[test]
fn every_button_does_something_with_both_functions() {
    for button in 54..=77 {
        for right in [false, true] {
            // MODE has no second function without a MIDI output.
            if (button, right) == (62, true) {
                continue;
            }
            let mut bay = Bay::new();
            let look = |b: &Bay| {
                let s = &b.synth;
                let groups = [&s.ui.group_lfo, &s.ui.group_filter, &s.ui.group_arp];
                let groups = groups.map(|g| g.is_active());
                (s.state.clone(), s.ui.page, groups, s.solo, s.view.pan)
            };
            // Away from what the buttons start at.
            bay.synth.ui.page = SynthPage::Arp(3);
            bay.synth.state.layer_mut(0).env_decay_ms = 3.0;
            bay.synth.refresh();
            let before = look(&bay);
            bay.click(button, right);
            let same_by_design = matches!(
                (button, right),
                // One function only, or the lowest zone already.
                (63, false) | (60 | 67 | 68 | 70 | 75 | 77, true)
            );
            let changed = look(&bay) != before;
            assert!(changed || same_by_design, "{button} right: {right}");
        }
    }
}

#[test]
fn the_buttons_reach_the_engine() {
    let mut bay = Bay::new();
    bay.click(66, false);
    assert!(bay.engine.synth_a.mono);
    bay.click(66, false);
    assert!(bay.engine.synth_a.legato);
    bay.click(77, false);
    assert_eq!(bay.engine.synth_a.unison, 1);
    bay.click(67, false);
    assert_eq!(bay.engine.synth_a.vibrato_mode, VibratoMode::On);
    bay.click(61, false);
    assert_eq!(bay.engine.synth_a.octave_offset, 1);
    bay.click(59, false);
    assert_ne!(bay.engine.synth_a.arp_mode, ArpMode::Off);
    let before = bay.engine.synth_a.arp_mode;
    bay.click(65, false);
    let n = bay.drag(5, 30.0);
    assert!(n > 0 && bay.engine.synth_a.arp_mode != before, "{before:?}");
    assert_ne!(bay.engine.synth_a.arp_mode, ArpMode::Off);
    bay.click(58, false);
    assert!(bay.synth.state.hold);
    bay.click(75, false);
    let open = bay.engine.synth_a.filter_on;
    bay.click(75, false);
    assert_ne!(bay.engine.synth_a.filter_on, open);
}

#[test]
fn the_filter_page_picks_every_filter() {
    let mut bay = Bay::new();
    bay.click(73, false);
    assert_eq!(bay.synth.ui.page, SynthPage::FilterType);
    let mut seen = vec![bay.engine.synth_a.filter_model];
    bay.drag(4, -120.0);
    for _ in 0..8 {
        bay.drag(4, 18.0);
        seen.push(bay.engine.synth_a.filter_model);
    }
    for want in [
        FilterModel::Lp12,
        FilterModel::Lp24,
        FilterModel::Ladder24,
        FilterModel::BandPass,
        FilterModel::HighPass,
    ] {
        assert!(seen.contains(&want), "{want:?} in {seen:?}");
    }
}

#[test]
fn every_knob_moves_its_own_setting_of_the_engine() {
    let read = |e: &Stage4Engine| {
        let s = &e.synth_a;
        [
            s.arp_rate_bpm,
            f32::from(s.arp_octave_range),
            s.glide_sec,
            s.lfo_amount,
            s.lfo_rate_hz,
            s.supersaw_detune,
            s.osc_env_amount,
            s.filter_env_amount,
            s.cutoff_hz,
            s.resonance,
        ]
    };
    for n in 0..10 {
        let mut bay = Bay::new();
        let before = read(&bay.engine);
        // To the far end and back: wherever it starts, it moves.
        bay.drag(knobs::FIRST + n, 300.0);
        let top = read(&bay.engine);
        bay.drag(knobs::FIRST + n, -300.0);
        let low = read(&bay.engine);
        assert_ne!(top[n], low[n], "knob {n}");
        for k in (0..10).filter(|k| *k != n) {
            assert_eq!((top[k], low[k]), (before[k], before[k]), "{n} moved {k}");
        }
    }
}

#[test]
fn faders_set_level_and_pan() {
    let mut bay = Bay::new();
    for (n, slot) in [4usize, 5, 6].into_iter().enumerate() {
        let low = Desk::spot(SYNTH, bay.layout.faders[slot].px, 0.4);
        bay.run(&mut |desk, show| desk.click(low, false, show));
        assert!(bay.engine.layer_levels[4 + n].base < 0.02, "layer {n}");
    }
    bay.click(57, true);
    assert!(bay.synth.shows_pan());
    let top = Desk::spot(SYNTH, bay.layout.faders[4].px, -0.4);
    bay.run(&mut |desk, show| desk.click(top, false, show));
    let place = super::pan::place(bay.synth.state.sound.layer_a.pan);
    assert!(place > 0.98, "far right: {place}");
    assert!(
        bay.synth.state.sound.layer_a.level < 0.02,
        "the level stays"
    );
}

#[test]
fn rate_knobs_lock_to_the_clock_with_shift_and_the_stick_range_turns() {
    let mut bay = Bay::new();
    bay.desk.shift = true;
    bay.drag(11, 60.0);
    assert!(bay.synth.state.sound.layer_a.lfo_mst_clk);
    assert!(bay.engine.synth_a.perf.lfo_clock_sync);
    bay.drag(7, 60.0);
    assert!(bay.synth.state.sound.layer_a.arp.mst_clk);
    let b = bay.layout.buttons.iter().find(|b| b.index == 56);
    let at = Desk::spot(SYNTH, b.expect("layer B").px, 0.0);
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0.0, 1.0),
        modifiers: Default::default(),
    };
    bay.run(&mut |desk, show| {
        desk.hover(at, show);
        desk.frame(vec![wheel.clone()], show);
    });
    assert_eq!(bay.synth.state.stick_range, 3);
}

#[test]
fn group_edits_reach_all_layers_and_others_only_one() {
    let mut s = Synth::new(SynthState::default());
    s.edit(knobs::group(Knob::FilterRes), |d| d.filter_resonance = 0.9);
    let res = |s: &Synth| [0, 1, 2].map(|i| s.state.layer(i).filter_resonance == 0.9);
    assert_eq!(res(&s), [true, false, false]);
    s.press(73, true);
    s.edit(knobs::group(Knob::FilterRes), |d| d.filter_resonance = 0.9);
    assert_eq!(res(&s), [true; 3]);
}

use nord_gui::panel::ui_state::Knob;

#[test]
fn sound_init_starts_over_but_keeps_the_wave() {
    let mut s = Synth::new(SynthState::default());
    s.state.sound.layer_a.select_wave(false, 3, 1, 2);
    s.state.sound.layer_a.filter_cutoff_hz = 100.0;
    s.state.sound.layer_a.env_attack_ms = 900.0;
    s.refresh();
    s.press(63, true);
    let d = &s.state.sound.layer_a;
    assert_eq!((d.osc_type, d.osc_category, d.osc_wave), (3, 1, 2));
    let fresh = SynthLayerDecoded::default();
    assert_eq!(d.filter_cutoff_hz, fresh.filter_cutoff_hz);
    assert_eq!(d.env_attack_ms, fresh.env_attack_ms);
}

#[test]
fn an_edited_sound_is_the_sound_of_a_preset_with_that_value() {
    // The same note from a preset that has the value and from one that was turned to it.
    let play = |sent: Vec<AudioCommand>| -> Vec<f32> {
        let mut e = Stage4Engine::new(48_000.0);
        e.scene.scene_1_mask = 1 << 4;
        for cmd in sent {
            apply_audio_command(cmd, &mut e, &mut 1.0);
        }
        e.handle_midi(MidiEvent::NoteOn {
            channel: 0,
            note: 60,
            velocity: 100,
        });
        (0..4096).map(|_| e.render_frame()[0]).collect()
    };
    let mut want = SynthState::default();
    knobs::set(&mut want.sound.layer_a, Knob::FilterFreq, 0.5);
    let (audio, rx) = AudioHandle::new();
    Synth::new(want).resend(&audio);
    let want = play(rx.try_iter().collect());

    let mut s = Synth::new(SynthState::default());
    s.resend(&audio);
    let before = s.state.clone();
    s.turn(Knob::FilterFreq, crate::bay::Turn::To(0.5), 0.9, false);
    s.send_changes(&before, &audio);
    assert_eq!(play(rx.try_iter().collect()), want);
    assert!(want.iter().any(|x| x.abs() > 0.01));
}
