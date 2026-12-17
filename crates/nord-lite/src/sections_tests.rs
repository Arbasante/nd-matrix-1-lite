//! Loading into the sections and the routing of the layers, up to the engine.

use super::*;
use crate::fixture::TempDir;
use crate::layout::effect_controls;
use crate::npno_file::NpnoLocation;
use crossbeam_channel::Receiver;
use nord_core::cbin::{nord_name_hash, OrganPresetDecoded, SynthPresetDecoded};
use nord_core::engine::Stage4Engine;
use nord_core::midi::MidiEvent;
use nord_core::morph::LayerId;
use nord_core::organ::OrganModel;
use nord_gui::audio::apply_audio_command;
use nord_gui::panel::ui_state::fx::ChainUi;

pub struct Bench {
    pub s: Sections,
    pub effects: Effects,
    pub sources: Sources,
    pub audio: AudioHandle,
    rx: Receiver<AudioCommand>,
    pub engine: Box<Stage4Engine>,
}

impl Bench {
    pub fn new(saved: &Saved) -> Self {
        let full = serde_json::from_str(nord_gui::baked::BAKED_LAYOUT_JSON).expect("layout");
        let (audio, rx) = AudioHandle::new();
        let chains = saved.chains(ChainUi::default());
        let effects = Effects::new(chains, effect_controls(full), &audio);
        let mut s = Sections::new(saved);
        s.resend(&effects, &audio);
        let mut b = Self {
            s,
            effects,
            sources: Sources::default(),
            audio,
            rx,
            engine: Box::new(Stage4Engine::new(48_000.0)),
        };
        b.pump();
        b
    }

    /// Gives the engine what was sent; the number of commands.
    pub fn pump(&mut self) -> usize {
        let sent = self.rx.try_iter();
        sent.map(|cmd| apply_audio_command(cmd, &mut self.engine, &mut 1.0))
            .count()
    }

    pub fn poll(&mut self) -> Option<ProgramPiano> {
        let out = self
            .s
            .poll(&mut self.sources, &mut self.effects, &self.audio);
        self.pump();
        out
    }

    /// Waits until everything asked for is loaded.
    pub fn settle(&mut self) -> Option<ProgramPiano> {
        let mut pianos = None;
        for _ in 0..20_000 {
            pianos = self.poll().or(pianos);
            if !self.s.busy() {
                return pianos;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("still loading");
    }

    fn arrive(&mut self, place: Place, item: &PatchItem, content: Content) -> Option<ProgramPiano> {
        let arrived = Arrived {
            place,
            item: item.clone(),
            content: Ok(content),
        };
        let out = self
            .s
            .arrive(arrived, &self.sources, &mut self.effects, &self.audio);
        self.poll();
        out
    }

    /// Layers the engine plays.
    fn playing(&self) -> u8 {
        self.engine.scene.scene_1_mask
    }

    /// Loudest sample of `seconds` with a held chord.
    pub fn peak(&mut self, seconds: f32) -> f32 {
        for note in [48, 55, 64] {
            self.engine.handle_midi(MidiEvent::NoteOn {
                channel: 0,
                note,
                velocity: 100,
            });
        }
        let frames = (seconds * 48_000.0) as usize;
        (0..frames).fold(0.0f32, |m, _| {
            let [l, r] = self.engine.render_frame();
            assert!(l.is_finite() && r.is_finite());
            m.max(l.abs()).max(r.abs())
        })
    }
}

fn item(dir: &TempDir, name: &str, bytes: &[u8]) -> PatchItem {
    dir.write(name, bytes);
    let at = NpnoLocation::whole_file(&dir.path().join(name)).expect("file");
    PatchItem::new(name, at).expect("a patch")
}

fn bytes(preset: SectionPreset) -> Vec<u8> {
    preset.to_file(0, 0, 0).expect("preset").to_bytes()
}

#[test]
fn organ_and_synth_presets_load_play_and_step_to_their_neighbours() {
    let dir = TempDir::new("sections");
    let organ = |model: OrganModel| {
        let mut o = OrganPresetDecoded::default();
        (o.model, o.layer_a_enabled, o.layer_a_level) = (model, true, 0.8);
        o.drawbars_a = [8, 8, 8, 0, 0, 0, 0, 0, 0];
        bytes(SectionPreset::Organ(Box::new(o)))
    };
    let mut synth = SynthPresetDecoded::default();
    (synth.layer_a.enabled, synth.layer_b.enabled) = (false, true);
    // Stored pan -64 (raw 64): far left (D318).
    (synth.layer_b.level, synth.layer_b.pan) = (0.8, 64.0 / 127.0);
    let synth = bytes(SectionPreset::Synth(Box::new(synth)));
    let mut b = Bench::new(&Saved::default());
    assert_eq!(b.playing(), 1 << PIANO, "only the pianos at first");
    b.sources.patches = vec![
        item(
            &dir,
            "Organ Preset/Bank 1/One.ns4o",
            &organ(OrganModel::Vox),
        ),
        item(
            &dir,
            "Organ Preset/Bank 1/Two.ns4o",
            &organ(OrganModel::Farfisa),
        ),
        item(&dir, "Synth Preset/Bank 1/Saw.ns4y", &synth),
    ];
    b.s.request(b.sources.patches[0].clone());
    b.settle();
    assert_eq!(b.engine.organ_a.model, OrganModel::Vox);
    assert_eq!(b.playing(), 0b101);
    assert_eq!(b.sources.playing.len(), 1);

    // Two quick steps: the second starts from where the first is going.
    b.s.step(PatchKind::Organ, true, &b.sources);
    assert_eq!(
        b.s.current(PatchKind::Organ).map(|p| &*p.title),
        Some("Two")
    );
    b.settle();
    assert_eq!(b.engine.organ_a.model, OrganModel::Farfisa);

    b.s.request(b.sources.patches[2].clone());
    b.settle();
    assert_eq!(b.playing(), 0b10_0101, "synth layer B beside the rest");
    assert_eq!(b.s.synth.state.focus, 1);
    let before = b.playing();
    b.s.synth.solo = true;
    b.poll();
    assert_eq!(b.playing(), 0b10_0000);
    assert!(b.peak(0.2) > 0.01);
    // Its pan is far left.
    let out: Vec<[f32; 2]> = (0..4800).map(|_| b.engine.render_frame()).collect();
    let power = |c: usize| out.iter().map(|f| f[c] * f[c]).sum::<f32>();
    assert!(power(1) < power(0) * 0.01, "{} {}", power(0), power(1));
    b.s.synth.solo = false;
    b.poll();
    assert_eq!(b.playing(), before);
    assert_eq!(b.s.sync(&b.audio), (), "nothing more to say");
    assert_eq!(b.pump(), 0);
}

#[test]
fn a_program_brings_both_sections_split_tempo_and_its_pianos() {
    let dir = TempDir::new("sections-program");
    let mut p = ProgramDecoded::default();
    p.global.scene_1_mask = 0b101_0110;
    (p.global.split_enabled, p.global.split_zone_enabled) = (true, [false, true, false]);
    p.global.split_points = [48, 60, 84];
    p.global.tempo_bpm = 97.0;
    // Code 0 is the lowest zone, code 6 the upper half.
    p.global.kb_zone = [6, 0, 6, 6, 0, 0, 0];
    let file = item(&dir, "Program/Bank A/Split.ns4p", b"");
    let mut b = Bench::new(&Saved::default());
    let pianos = b.arrive(Place::Section, &file, Content::Program(Box::new(p.clone())));
    let Some(ProgramPiano::Play(piano)) = pianos else {
        panic!("no pianos");
    };
    assert_eq!(piano.title, "Split");
    assert_eq!(b.playing(), 0b101_0110);
    assert_eq!(b.engine.master_clock.bpm, 97.0);
    assert_eq!(b.s.organ.state.zones[1], 0b0011);
    assert_eq!(b.s.synth.state.more[0].zone, 0b0011);
    assert_eq!(b.s.split.piano, 0b1100);
    assert_eq!(b.s.current(PatchKind::Synth), Some(&file));

    // Left the synth and organ, right the piano: as the full program plays it.
    let mut whole = Stage4Engine::new(48_000.0);
    whole.apply_program(&p);
    let on = |e: &Stage4Engine, n: u8| {
        [LayerId::OrganB, LayerId::SynthA, LayerId::PianoA].map(|l| e.split_router.note_gain(l, n))
    };
    assert_eq!(on(&b.engine, 40), [1.0, 1.0, 0.0]);
    assert_eq!(on(&b.engine, 80), [0.0, 0.0, 1.0]);

    p.global.scene_1_mask = 0b000_0001;
    let pianos = b.arrive(Place::Section, &file, Content::Program(Box::new(p)));
    assert!(matches!(pianos, Some(ProgramPiano::Off)));
    assert!(b.s.organ.state.on && !b.s.synth.state.on);
}

#[test]
fn samples_are_found_by_their_hash_shared_by_layers_and_resent() {
    let dir = TempDir::new("sections-samples");
    let tone: Vec<f32> = (0..4800).map(|n| (n as f32 * 0.05).sin()).collect();
    let sound = || {
        Arc::new(SynthSampleSound::new_synthetic(
            "Choir", 60, &tone, 48e3, None, 0,
        ))
    };
    let choir = item(&dir, "Samp Lib/Voice/Choir 4.1.nsmp4", b"");
    let flute = item(&dir, "Samp Lib/Wind/Flute 4.1.nsmp4", b"");
    let mut preset = SynthPresetDecoded::default();
    preset.layer_a.enabled = true;
    preset.layer_a.select_wave(true, 0, 0, 0);
    preset.layer_a.sample_id = nord_name_hash(&choir.stem);
    preset.layer_c = preset.layer_a.clone();
    let mut b = Bench::new(&Saved::default());
    b.sources.patches = vec![choir.clone(), flute.clone()];
    let load = |b: &mut Bench, p: &SynthPresetDecoded| {
        let p = SectionPreset::Synth(Box::new(p.clone()));
        b.arrive(Place::Section, &choir, Content::Section(Box::new(p)));
        // The files are empty: what their reading brings does not count here.
        b.s.loader = PatchLoader::default();
    };
    load(&mut b, &preset);
    assert_eq!(b.s.synth.state.more[0].sample.as_ref(), Some(&choir));
    assert_eq!(b.s.asked[0].as_ref(), Some(&choir));
    b.arrive(Place::Sample(0), &choir, Content::Sample(sound()));
    assert_eq!(b.engine.synth_a.loaded_sample_name(), Some("Choir"));
    // The other layer has it without reading the file again.
    assert_eq!(b.engine.synth_c.loaded_sample_name(), Some("Choir"));
    assert!(b.s.asked.iter().all(Option::is_none) && b.s.error.is_none());

    // A new engine gets everything once more.
    *b.engine = Stage4Engine::new(48_000.0);
    b.s.resend(&b.effects, &b.audio);
    b.pump();
    assert_eq!(b.engine.synth_a.loaded_sample_name(), Some("Choir"));
    assert!(b.s.synth.state.plays(0) && b.peak(0.1) > 0.01);

    // Choosing another sample goes to the layer in the hand.
    b.s.synth.state.focus = 2;
    b.s.request(flute.clone());
    b.poll();
    b.s.loader = PatchLoader::default();
    assert_eq!(b.s.current(PatchKind::Sample), Some(&flute));
    assert_eq!(b.s.asked[2].as_ref(), Some(&flute));
    assert_eq!(b.s.synth.state.more[0].sample.as_ref(), Some(&choir));

    // A preset whose sample nobody has tells so and stays silent.
    preset.layer_a.sample_id = 12345;
    load(&mut b, &preset);
    assert!(b.s.error.as_ref().is_some_and(|e| e.contains("Layer A")));
    assert_eq!(b.engine.synth_a.loaded_sample_name(), None);
}

#[test]
fn solo_works_across_the_pianos_the_organ_and_the_synth() {
    let mut b = Bench::new(&Saved::default());
    b.s.organ.press(3, false);
    b.s.synth.press(54, false);
    b.poll();
    assert_eq!(b.playing(), 0b001_0101);
    b.s.piano_solo = true;
    b.poll();
    assert_eq!(b.playing(), 1 << PIANO);
    b.s.organ.solo = true;
    b.poll();
    assert_eq!(b.playing(), 0b101, "both that are soloed");
}

#[test]
fn the_live_fader_of_a_section_scales_its_layers_and_survives_a_preset() {
    let dir = TempDir::new("sections-live");
    let file = item(&dir, "Synth Preset/Bank 1/Pad.ns4y", b"");
    let mut b = Bench::new(&Saved::default());
    let before = b.s.synth.state.clone();
    b.s.synth.state.volume = 0.5;
    b.s.synth.send_changes(&before, &b.audio);
    b.pump();
    let level = |b: &Bench| b.engine.layer_levels[FIRST_SYNTH].base;
    assert_eq!(level(&b), before.sound.layer_a.level * 0.5);
    let mut preset = SynthPresetDecoded::default();
    (preset.layer_a.enabled, preset.layer_a.level) = (true, 0.6);
    let preset = SectionPreset::Synth(Box::new(preset));
    b.arrive(Place::Section, &file, Content::Section(Box::new(preset)));
    assert!((level(&b) - 0.3).abs() < 1e-6, "{}", level(&b));
    let old = b.s.organ.state.clone();
    b.s.organ.state.volume = 0.0;
    b.s.organ.send_changes(&old, &b.audio);
    b.pump();
    assert_eq!(b.engine.layer_levels[0].base, 0.0);
}

#[test]
fn everything_comes_back_after_a_restart() {
    let mut b = Bench::new(&Saved::default());
    b.s.organ.press(3, false);
    b.s.organ.press(9, false);
    b.s.synth.press(54, false);
    b.s.synth.press(77, false);
    b.s.split.toggle();
    b.s.split.piano = 0b1100;
    b.s.tempo.turn(5.0);
    b.s.pedals.stick = true;
    b.s.organ.state.volume = 0.4;
    b.effects.focus = focus::ORGAN;
    let chain = ChainUi {
        reverb_on: true,
        ..Default::default()
    };
    b.effects.set(focus::ORGAN, chain, &b.audio);
    let saved = b.s.save(&b.effects, crate::tabs::Tab::Organ);
    let text = serde_json::to_string(&saved).expect("json");
    let back: Saved = serde_json::from_str(&text).expect("settings");
    assert_eq!(back, saved);
    let mut b = Bench::new(&back);
    b.poll();
    assert_eq!(b.engine.synth_a.unison, 1);
    assert_eq!(b.engine.master_clock.bpm, 125.0);
    assert!(b.engine.pedals.pstick[PIANO] && b.engine.pedals.sustped[PIANO]);
    assert_eq!(b.s.organ.state.volume, 0.4);
    assert!(b.s.organ.state.on && b.effects.chains[focus::ORGAN].reverb_on);
    assert_eq!(b.playing(), 0b001_0101);
    assert_eq!(b.engine.split_router.note_gain(LayerId::PianoA, 40), 0.0);
}

#[test]
fn a_pad_on_the_right_sounds_only_from_the_split_key_up() {
    let mut b = Bench::new(&Saved::default());
    b.s.synth.press(54, false);
    b.poll();
    assert!(b.s.synth.state.on && !b.s.split.on);
    // KB ZONE (right click on OCTAVE SHIFT up) twice: left, then right; it turns the split on.
    b.s.synth.press(61, true);
    b.poll();
    b.s.synth.press(61, true);
    b.poll();
    assert!(b.s.split.on, "choosing a part turns the split on");
    assert_eq!(b.s.synth.state.more[0].zone, 0b1100);
    assert_eq!(crate::split::note_name(b.s.split.note()), "C4");
    let synth = |b: &mut Bench, note: u8| {
        *b.engine = Stage4Engine::new(48_000.0);
        b.s.resend(&b.effects, &b.audio);
        b.pump();
        b.engine.handle_midi(MidiEvent::NoteOn {
            channel: 0,
            note,
            velocity: 100,
        });
        for _ in 0..4800 {
            b.engine.render_frame();
        }
        b.engine.telemetry().layer_peak[FIRST_SYNTH]
    };
    let (low, high) = (synth(&mut b, 48), synth(&mut b, 72));
    assert!(low < 1e-4 && high > 0.01, "low {low}, high {high}");
    // The pianos go to the left with their button: the same split.
    assert_eq!(b.engine.split_router.note_gain(LayerId::SynthA, 59), 0.0);
    assert_eq!(b.engine.split_router.note_gain(LayerId::SynthA, 60), 1.0);
}

#[test]
fn an_organ_part_chosen_with_the_split_off_turns_it_on() {
    let mut b = Bench::new(&Saved::default());
    b.s.organ.press(3, false);
    b.s.organ.press(7, true);
    b.poll();
    assert!(b.s.split.on);
    b.s.organ.press(8, true);
    b.poll();
    assert_eq!(b.s.organ.state.zones[b.s.organ.state.focus], 0b0011);
}

#[test]
fn clearing_the_library_leaves_a_blank_silent_organ_and_synth_with_their_faders() {
    let dir = TempDir::new("sections-forget");
    let mut synth = SynthPresetDecoded::default();
    (synth.layer_a.enabled, synth.layer_a.level) = (true, 0.9);
    let synth = item(
        &dir,
        "Synth Preset/Bank 1/Pad.ns4y",
        &bytes(SectionPreset::Synth(Box::new(synth))),
    );
    let mut b = Bench::new(&Saved::default());
    b.s.request(synth);
    b.settle();
    (
        b.s.synth.state.volume,
        b.s.synth.state.gain,
        b.s.organ.state.volume,
    ) = (0.6, 0.5, 0.7);
    b.s.synth.solo = true;
    assert!(b.s.holds_sounds() && b.peak(0.2) > 0.01);

    // No sample takes only the sample of the layer in the hand.
    b.s.synth.state.more[1].sample =
        b.s.synth.state.more[0]
            .sample
            .clone()
            .or(b.s.synth.state.patch.clone());
    b.s.synth.state.focus = 0;
    b.s.empty(PatchKind::Sample, &b.audio);
    assert!(b.s.synth.state.more[0].sample.is_none() && b.s.synth.state.more[1].sample.is_some());
    assert!(b.s.synth.state.patch.is_some(), "the synth stays");

    b.s.forget(&b.audio);
    b.poll();
    let (organ, synth) = (&b.s.organ.state, &b.s.synth.state);
    assert!(!b.s.holds_sounds() && !organ.on && !synth.on && !b.s.synth.solo);
    assert_eq!(
        synth.sound,
        SynthPresetDecoded::default(),
        "nothing of the pad"
    );
    assert_eq!(organ.sound, OrganPresetDecoded::default());
    assert_eq!((synth.volume, synth.gain, organ.volume), (0.6, 0.5, 0.7));
    assert_eq!(b.playing() & 0b111_0011, 0, "organ and synth layers off");
    // Three seconds: the meters fall with 0.22 s and must be down to nothing.
    for _ in 0..144_000 {
        b.engine.render_frame();
    }
    b.peak(0.2);
    let peaks = b.engine.telemetry().layer_peak;
    let rest = [0, 1, 4, 5, 6].map(|i| peaks[i]);
    assert!(
        rest.iter().all(|p| *p < 1e-4),
        "organ and synth silent: {rest:?}"
    );
}
