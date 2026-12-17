//! The plugin as a host uses it.

use super::*;
use std::mem::MaybeUninit;

struct Init;
impl InitContext<LitePlugin> for Init {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }
    fn execute(&self, _: ()) {}
    fn set_latency_samples(&self, _: u32) {}
    fn set_current_voice_capacity(&self, _: u32) {}
}

struct Block {
    transport: Transport,
    events: std::vec::IntoIter<NoteEvent<()>>,
}
impl ProcessContext<LitePlugin> for Block {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }
    fn execute_background(&self, _: ()) {}
    fn execute_gui(&self, _: ()) {}
    fn transport(&self) -> &Transport {
        &self.transport
    }
    fn next_event(&mut self) -> Option<NoteEvent<()>> {
        self.events.next()
    }
    fn send_event(&mut self, _: NoteEvent<()>) {}
    fn set_latency_samples(&self, _: u32) {}
    fn set_current_voice_capacity(&self, _: u32) {}
}

fn started(process_mode: ProcessMode) -> LitePlugin {
    let mut plugin = LitePlugin::with_program(None);
    let config = BufferConfig {
        sample_rate: 48_000.0,
        min_buffer_size: None,
        max_buffer_size: 512,
        process_mode,
    };
    let layout = &LitePlugin::AUDIO_IO_LAYOUTS[0];
    assert!(plugin.initialize(layout, &config, &mut Init));
    plugin
}

/// One block; the left side.
fn block(plugin: &mut LitePlugin, events: Vec<NoteEvent<()>>) -> [f32; 512] {
    let (mut l, mut r) = ([9.0f32; 512], [9.0f32; 512]);
    {
        let mut buffer = Buffer::default();
        // SAFETY: both sides outlive `buffer` and hold 512 frames; a zeroed `Transport` is plain
        // data without pointers.
        let transport = unsafe {
            buffer.set_slices(512, |out| *out = vec![&mut l[..], &mut r[..]]);
            MaybeUninit::zeroed().assume_init()
        };
        let mut aux = AuxiliaryBuffers {
            inputs: &mut [],
            outputs: &mut [],
        };
        let mut context = Block {
            transport,
            events: events.into_iter(),
        };
        let status = plugin.process(&mut buffer, &mut aux, &mut context);
        assert_eq!(status, ProcessStatus::KeepAlive);
    }
    l
}

fn note(timing: u32, down: bool) -> NoteEvent<()> {
    let (voice_id, channel, note, velocity) = (None, 0, 60, 0.8);
    if down {
        NoteEvent::NoteOn {
            timing,
            voice_id,
            channel,
            note,
            velocity,
        }
    } else {
        NoteEvent::NoteOff {
            timing,
            voice_id,
            channel,
            note,
            velocity,
        }
    }
}

#[test]
fn a_bounce_waits_for_the_app_and_every_frame_is_written() {
    let mut plugin = started(ProcessMode::Offline);
    let out = block(&mut plugin, vec![note(0, true), note(200, false)]);
    assert!(plugin.shared.loaded());
    assert!(out.iter().all(|x| x.abs() < 2.0), "sound, not garbage");
}

#[test]
fn notes_of_the_host_light_the_keys() {
    let mut plugin = started(ProcessMode::Realtime);
    let lit = |p: &LitePlugin| p.shared.keys[60].load(Ordering::Relaxed);
    block(&mut plugin, vec![note(100, true)]);
    assert!(lit(&plugin));
    block(&mut plugin, vec![note(0, false)]);
    assert!(!lit(&plugin));
    block(&mut plugin, vec![note(511, true)]);
    plugin.reset();
    assert!(!lit(&plugin));
}

/// Projects find the plugin by these.
#[test]
fn the_names_hosts_know_stay_the_same() {
    assert_eq!(LitePlugin::NAME, "ND Matrix 1 Lite");
    assert_eq!(LitePlugin::CLAP_ID, "org.ndmatrix.nd-matrix-1-lite");
    assert_eq!(&LitePlugin::VST3_CLASS_ID, b"NDMatrix1LiteVst");
    assert!(LitePlugin::EMAIL.is_empty());
}
