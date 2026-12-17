use super::super::show::shown;
use super::*;

fn ui(dec: &SynthLayerDecoded, more: &LayerExtras) -> SynthLayerUi {
    shown(dec, more, &SynthLayerUi::default())
}

/// Changes the display with `edit`, takes the change over and shows the result.
fn turned(edit: impl Fn(&mut SynthLayerUi)) -> (SynthLayerDecoded, LayerExtras, SynthLayerUi) {
    let (mut dec, mut more) = (SynthLayerDecoded::default(), LayerExtras::default());
    let was = ui(&dec, &more);
    let mut now = was.clone();
    edit(&mut now);
    assert_ne!(was, now);
    absorb(&mut dec, &mut more, &was, &now);
    let back = ui(&dec, &more);
    (dec, more, back)
}

#[test]
fn every_choice_of_the_display_goes_there_and_back() {
    let edits: [fn(&mut SynthLayerUi); 24] = [
        |u| u.sample_mode = true,
        |u| (u.wave_type, u.wave_cat, u.wave_idx) = (3, 2, 5),
        |u| (u.wave_type, u.fm_algo, u.wave_idx) = (1, 3, 7),
        |u| u.pitch_semi = -12,
        |u| u.fine_cents = 7,
        |u| u.sample_bright = true,
        |u| u.sample_dyn = 1,
        |u| u.env_to_pitch = true,
        |u| u.osc_vel = true,
        |u| u.kb_track = 1,
        |u| u.drive = 3,
        |u| u.filter_vel = true,
        |u| u.amp_vel = 1,
        |u| u.lfo_shape = 4,
        |u| u.lfo_dest = 2,
        |u| u.lfo_sync = true,
        |u| u.voice = 2,
        |u| u.priority = 2,
        |u| u.unison = 3,
        |u| u.vib_mode = 4,
        |u| (u.vib_rate, u.vib_amount, u.vib_delay) = (6.5, 4.0, 2),
        |u| (u.arp_run, u.arp_kind, u.arp_dir, u.zigzag) = (true, 1, 3, true),
        |u| (u.arp_sync, u.kb_sync, u.kb_hold_exclude) = (true, true, true),
        |u| (u.octave, u.kb_zone) = (-2, 3),
    ];
    for (n, edit) in edits.into_iter().enumerate() {
        let (.., back) = turned(edit);
        let mut want = ui(&SynthLayerDecoded::default(), &LayerExtras::default());
        edit(&mut want);
        assert_eq!(back, want, "edit {n}");
    }
}

#[test]
fn every_filter_type_goes_there_and_back() {
    for n in 0..6 {
        let (mut dec, more) = (SynthLayerDecoded::default(), LayerExtras::default());
        set_filter(&mut dec, n);
        assert_eq!(ui(&dec, &more).filter_type, n);
    }
}

#[test]
fn clock_steps_go_there_and_back() {
    for n in 0..9 {
        let (dec, _, back) = turned(|u| (u.lfo_div, u.arp_div) = (n, n));
        let same = dec == SynthLayerDecoded::default();
        assert!(same || (back.lfo_div, back.arp_div) == (n, n), "{n}");
    }
}

#[test]
fn one_click_is_one_step_of_the_hardware() {
    let up = nord_gui::panel::ui_state::step_time(0.01, 1);
    assert!((up / 0.01 - CLICK).abs() < 1e-6);
    for table in [&ENV_ATTACK_MS_TABLE, &ENV_DECAY_MS_TABLE] {
        // Every place can be left in both directions, also where two steps show the same time.
        for at in table {
            let (more, less) = (step(table, *at, 1.0, CLICK), step(table, *at, CLICK, 1.0));
            assert!(more > *at || *at == table[127], "{at} up");
            assert!(less < *at || *at == table[0], "{at} down");
        }
    }
    let far = step(&ENV_DECAY_MS_TABLE, 1.0, 0.001, 2.0);
    assert!((far / 2000.0).ln().abs() < 0.1, "{far}");
}

#[test]
fn envelope_dials_move_the_knobs_the_engine_plays_from() {
    let mut dec = SynthLayerDecoded {
        knobs: Some(StripKnobs::default()),
        ..Default::default()
    };
    let mut more = LayerExtras::default();
    let was = ui(&dec, &more);
    let mut now = was.clone();
    // Further than the clicks of one frame: set, not turned.
    now.amp_env.release = 20.0;
    now.filter_env.attack = 0.5;
    absorb(&mut dec, &mut more, &was, &now);
    let knobs = dec.knobs.expect("knobs");
    let time = ENV_DECAY_MS_TABLE[usize::from(knobs.amp.release)];
    assert_eq!(time, dec.env_release_ms);
    assert!((time / 20_000.0).ln().abs() < 0.1, "{time}");
    let time = ENV_ATTACK_MS_TABLE[usize::from(knobs.filter.attack)];
    assert_eq!(time, dec.filter_env_attack_ms);
}

#[test]
fn pattern_steps_take_the_four_stored_lengths() {
    let (mut dec, mut more) = (SynthLayerDecoded::default(), LayerExtras::default());
    let mut turn = |edit: &dyn Fn(&mut SynthLayerUi)| {
        let was = ui(&dec, &more);
        let mut now = was.clone();
        edit(&mut now);
        absorb(&mut dec, &mut more, &was, &now);
        ui(&dec, &more)
    };
    let preset = |u: &mut SynthLayerUi| {
        u.select_preset(5);
        u.pattern_on = true;
    };
    let shown = turn(&preset);
    assert!(shown.pattern_on && shown.pattern_preset == 5);
    // From wherever the first step is, down to a rest and up to a tied step.
    for _ in 0..3 {
        turn(&|u| {
            let at = u.step_gate[0] + u8::from(u.step_tie[0]);
            if at > 0 {
                (u.step_gate[0], u.step_tie[0]) = (at - 1, false);
            }
        });
    }
    let mut seen = vec![0];
    for _ in 0..3 {
        let s = turn(&|u| match u.step_gate[0] {
            8 => u.step_tie[0] = true,
            _ => u.step_gate[0] += 1,
        });
        seen.push(s.step_gate[0] + u8::from(s.step_tie[0]));
    }
    assert_eq!(seen, [0, 4, 8, 9]);
    let s = turn(&|u| (u.step_accent[2], u.step_pan[3], u.pattern_len) = (true, 2, 6));
    assert!(s.step_accent[2] && s.step_pan[3] == 2 && s.pattern_len == 6);
}
