//! The per-frame render of `Stage4Engine`: layers, FX racks, rotary bus, output routing, master.
//!
//! Split out of `mod.rs` so the four-output mix (see `output_routing.rs`) has room. With the default
//! routing every source feeds outputs 1-2 in the order of the previous stereo mix, so the Main
//! pair is bit-identical (`output_routing::tests::default_routing_is_bit_identical_to_the_stereo_mix`
//! and the render hash tests).

use super::output_routing::LAYER_SOURCE;
use super::*;

/// Mixer values that only a MIDI event or an edit changes.
pub(super) struct MixPlan {
    dest: [OutChoice; OUTPUT_SOURCES],
    gains: [f32; 7],
    /// Left and right factor of each layer.
    pans: [[f32; 2]; 7],
    trim: [f32; 4],
}

/// Left and right gain of a pan position, `-1..=1`: the far side fades, the near one stays.
///
/// ASSUMED: a linear balance, exactly `1.0` on both sides in the centre. The hardware law is not
/// measured; comparing the two outputs of a panned layer would confirm it.
fn balance(pan: f32) -> [f32; 2] {
    [(1.0 - pan).min(1.0), (1.0 + pan).min(1.0)]
}

impl MixPlan {
    pub(super) fn new(e: &Stage4Engine, ctrl: &MorphControllers) -> Self {
        Self {
            dest: e.output_routing.destinations(e.rotary_follow_source()),
            gains: std::array::from_fn(|i| e.layer_gain(i, ctrl) * e.layer_boost[i]),
            pans: e.layer_pan.map(balance),
            trim: e.output_routing.trim_gains(),
        }
    }
}

impl Stage4Engine {
    /// Renders one frame of all four physical outputs `[1, 2, 3, 4]`. Outputs 1-2 are the Main
    /// pair that [`Self::render_frame`] returns. Allocation free.
    pub fn render_frame_multi(&mut self) -> [f32; 4] {
        let ctrl = self.begin_frame();
        let mut dry = None;
        let mut layers = [
            self.organ_a.render_frame(),
            // Organ B takes A's tonewheel waveforms while their phases are bit-identical.
            self.organ_b
                .render_frame_sharing(Some(self.organ_a.wheel_cache())),
            match &mut self.piano_rack {
                Some(rack) => {
                    let buses = rack.render_frame();
                    dry = Some(buses.dry);
                    buses.fx
                }
                None => self.piano_a.render_frame(),
            },
            self.piano_b.render_frame(),
            self.synth_a.render_frame(),
            self.synth_b.render_frame(),
            self.synth_c.render_frame(),
        ];
        self.apply_organ_swell(&mut layers);
        for (fx, frame) in self.fx_chains.iter_mut().zip(&mut layers) {
            fx.apply_morph(&ctrl);
            *frame = fx.process_frame_with_bpm(*frame, self.master_clock.bpm);
        }
        let plan = MixPlan::new(self, &ctrl);
        self.mix_outputs(layers, dry, &plan, &ctrl)
    }

    /// The counters that advance every frame, with nothing a layer reads.
    pub(super) fn tick_clocks(&mut self) {
        self.master_clock.advance(self.sample_rate);
        self.pedals.triple.tick();
        self.tick_organ_trigger();
    }

    /// Control work before a frame: counters, clock resets and the morphs of the Synth layers.
    /// Returns the weighted controllers. Without a MIDI event or an edit in between, all of it
    /// except [`Self::tick_clocks`] gives the same result again, so one call serves a whole pass
    /// of `block_render.rs`.
    pub(super) fn begin_frame(&mut self) -> MorphControllers {
        self.tick_clocks();
        self.sync_synth_clock();
        self.sync_vibrato_controllers();

        // Opt-in firmware weights `v / 128` (D159); the default keeps `v / 127`.
        let ctrl = if self.firmware_morph {
            self.morph_controllers.firmware_weighted()
        } else {
            self.morph_controllers
        };
        // Apply Morphing Matrix to Synth filter cutoffs via OS v1.66 14 Hz .. 32 kHz curve
        for i in 0..3 {
            let m = &self.synth_cutoff_morph[i];
            if m.delta_wheel.abs() > 1e-5
                || m.delta_pedal.abs() > 1e-5
                || m.delta_aftertouch.abs() > 1e-5
            {
                let norm = m.evaluate(&ctrl);
                let norm = if self.firmware_morph {
                    crate::synth_morph::sender_norm(norm)
                } else {
                    norm
                };
                let cut = crate::cbin::cutoff_norm_to_hz(norm);
                match i {
                    0 => self.synth_a.cutoff_hz = cut,
                    1 => self.synth_b.cutoff_hz = cut,
                    _ => self.synth_c.cutoff_hz = cut,
                }
            }
        }

        let osc_env = self.synth_osc_env_morph && self.firmware_morph;
        self.synth_a.osc_env_fw_pitch = osc_env;
        self.synth_b.osc_env_fw_pitch = osc_env;
        self.synth_c.osc_env_fw_pitch = osc_env;
        if self.firmware_morph {
            self.synth_morph[0].apply_with(&ctrl, &mut self.synth_a, osc_env);
            self.synth_morph[1].apply_with(&ctrl, &mut self.synth_b, osc_env);
            self.synth_morph[2].apply_with(&ctrl, &mut self.synth_c, osc_env);
        }
        ctrl
    }

    /// Linear gain of layer `i`: morphed fader through its level law, times the program gain.
    fn layer_gain(&self, i: usize, ctrl: &MorphControllers) -> f32 {
        let level = self.layer_levels[i].evaluate(ctrl);
        // organ layers follow the firmware level law `(v / 127)^2` when it is selected
        let level = match i {
            0 => self.organ_a.level_law().layer_gain(level),
            1 => self.organ_b.level_law().layer_gain(level),
            2 => crate::piano::downstream::layer_gain(level, self.piano_a.firmware_layer_law),
            3 => crate::piano::downstream::layer_gain(level, self.piano_b.firmware_layer_law),
            _ => crate::piano::downstream::layer_gain(level, self.synth_layer_law),
        };
        level * self.program_gain
    }

    /// Faders, rotary bus, routing, shared reverb, volume pedal and the Main master bus, for one
    /// frame of the seven FX rack outputs. `dry` is what the piano rack sends past its FX rack.
    pub(super) fn mix_outputs(
        &mut self,
        layers: [[f32; 2]; 7],
        dry: Option<[f32; 2]>,
        plan: &MixPlan,
        ctrl: &MorphControllers,
    ) -> [f32; 4] {
        let dest = &plan.dest;
        let mut acc = [0.0f32; 4];
        let mut rot_in = 0.0f32;
        let mut rot_used = false;

        for (i, [fx_l, fx_r]) in layers.into_iter().enumerate() {
            let gain = plan.gains[i];
            let peak = &mut self.layer_peak[i];
            *peak = (*peak * self.layer_meter_fall).max(fx_l.abs().max(fx_r.abs()) * gain);
            // TO ROTARY (Piano / Synth layers): the mono sum after the fader feeds the shared rotary.
            if i >= 2 && self.fx_chains[i].amp_cabinet == AmpCabinet::ToRotary {
                rot_in += 0.5 * (fx_l + fx_r) * gain;
                rot_used = true;
                continue;
            }
            let [pan_l, pan_r] = plan.pans[i];
            dest[LAYER_SOURCE[i]].add(&mut acc, fx_l * gain * pan_l, fx_r * gain * pan_r);
        }
        if let Some([l, r]) = dry {
            let i = LayerId::PianoA as usize;
            let gain = plan.gains[i];
            dest[LAYER_SOURCE[i]].add(&mut acc, l * gain, r * gain);
        }
        if rot_used {
            self.rotary_bus.mirror_rotary_settings(&self.organ_a);
            let [rl, rr] = self.rotary_bus.process_external_rotary(rot_in);
            dest[super::output_routing::SRC_ROTARY].add(&mut acc, rl, rr);
        }
        if self.fx_sharing.reverb_global.is_some() {
            self.global_reverb.apply_morph(ctrl);
            [acc[0], acc[1]] = self.global_reverb.process_reverb_frame([acc[0], acc[1]]);
        }

        let volume = self.pedals.volume_gain();
        if volume != 1.0 {
            for a in &mut acc {
                *a *= volume;
            }
        }
        // The master bus (compressor, EQ) and Mono Output act on the Main pair (ASSUMED).
        let main = self.master_bus.process_frame([acc[0], acc[1]]);
        let main = if self.settings.mono_output {
            let mid = 0.5 * (main[0] + main[1]);
            [mid, mid]
        } else {
            main
        };
        let trim = plan.trim;
        [
            main[0] * trim[0],
            main[1] * trim[1],
            acc[2] * trim[2],
            acc[3] * trim[3],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_engine_renders_four_silent_outputs() {
        let mut e = Stage4Engine::new(48_000.0);
        for _ in 0..16 {
            assert_eq!(e.render_frame_multi(), [0.0; 4]);
        }
    }

    #[test]
    fn a_panned_layer_leaves_the_far_side_and_the_centre_changes_no_bit() {
        assert_eq!(balance(0.0), [1.0, 1.0]);
        let render = |pan: f32| {
            let mut e = Stage4Engine::new(44_100.0);
            e.scene.scene_1_mask = 1 << LayerId::SynthB as u8;
            e.set_layer_pan(LayerId::SynthB, pan);
            e.handle_midi(MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100,
            });
            (0..2048).fold([0.0f32; 2], |peak, _| {
                let f = e.render_frame_multi();
                [peak[0].max(f[0].abs()), peak[1].max(f[1].abs())]
            })
        };
        let (left, right) = (render(-1.0), render(7.0));
        assert!(left[0] > 0.01 && left[1] == 0.0, "{left:?}");
        assert!(right[1] > 0.01 && right[0] == 0.0, "{right:?}");
        assert!(render(f32::NAN).iter().all(|p| *p > 0.01), "centre");
    }

    #[test]
    fn a_layer_boost_raises_only_its_layer_and_one_changes_no_bit() {
        let render = |boost: Option<f32>| {
            let mut e = Stage4Engine::new(44_100.0);
            e.scene.scene_1_mask = 1 << LayerId::SynthA as u8 | 1 << LayerId::SynthB as u8;
            if let Some(g) = boost {
                e.set_layer_boost(LayerId::SynthB, g);
            }
            e.handle_midi(MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100,
            });
            (0..2048)
                .map(|_| e.render_frame_multi())
                .collect::<Vec<_>>()
        };
        assert_eq!(render(None), render(Some(1.0)), "1.0 changes no bit");
        assert_eq!(render(Some(f32::NAN)), render(None), "not finite is 1");
        let peak = |x: &[[f32; 4]]| x.iter().fold(0.0f32, |m, f| m.max(f[0].abs()));
        let (plain, loud) = (peak(&render(None)), peak(&render(Some(9.0))));
        assert!(loud > plain * 1.5, "{plain} {loud}");
        let mut e = Stage4Engine::new(44_100.0);
        e.set_layer_boost(LayerId::SynthC, 99.0);
        assert_eq!(e.layer_boost[LayerId::SynthC as usize], LAYER_BOOST_MAX);
    }

    #[test]
    fn mono_output_acts_on_the_main_pair_only() {
        let mut e = Stage4Engine::new(44_100.0);
        e.scene.scene_1_mask = 1 << LayerId::PianoA as u8;
        e.output_routing.global_out[2] = 6; // 12+34
        e.set_global_settings(GlobalSettings {
            mono_output: true,
            ..GlobalSettings::default()
        });
        e.handle_midi(MidiEvent::NoteOn {
            channel: 0,
            note: 60,
            velocity: 100,
        });
        let mut sub_differs = false;
        for _ in 0..4096 {
            let f = e.render_frame_multi();
            assert_eq!(f[0], f[1]);
            sub_differs |= f[2] != f[3];
        }
        assert!(sub_differs, "the sub pair keeps its stereo image");
    }

    #[test]
    fn synth_layer_law_squares_the_fader_only_when_selected() {
        let rms = |law: bool| {
            let mut e = Stage4Engine::new(44_100.0);
            e.scene.scene_1_mask = 1 << LayerId::SynthA as u8;
            e.synth_layer_law = law;
            e.layer_levels[LayerId::SynthA as usize] = MorphParameter::new(0.5);
            e.handle_midi(MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100,
            });
            let mut sum = 0.0f64;
            for _ in 0..8192 {
                let f = e.render_frame_multi();
                sum += f64::from(f[0]) * f64::from(f[0]) + f64::from(f[1]) * f64::from(f[1]);
            }
            sum.sqrt()
        };
        let (linear, squared) = (rms(false), rms(true));
        assert!(linear > 0.0, "the synth sounds");
        assert!(
            (squared / linear - 0.5).abs() < 0.02,
            "{}",
            squared / linear
        );
    }

    #[test]
    fn piano_layer_law_squares_the_fader_only_when_selected() {
        let rms = |law: bool| {
            let mut e = Stage4Engine::new(44_100.0);
            e.scene.scene_1_mask = 1 << LayerId::PianoA as u8;
            e.piano_a.firmware_layer_law = law;
            e.layer_levels[LayerId::PianoA as usize] = MorphParameter::new(0.5);
            e.handle_midi(MidiEvent::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100,
            });
            let mut sum = 0.0f64;
            for _ in 0..8192 {
                let f = e.render_frame_multi();
                sum += f64::from(f[0]) * f64::from(f[0]) + f64::from(f[1]) * f64::from(f[1]);
            }
            sum.sqrt()
        };
        let (linear, squared) = (rms(false), rms(true));
        assert!(linear > 0.0, "the piano sounds");
        // level 0.5: linear 0.5, firmware law 0.25 (the engine path is linear after the fader)
        assert!(
            (squared / linear - 0.5).abs() < 0.02,
            "{}",
            squared / linear
        );
    }
}
