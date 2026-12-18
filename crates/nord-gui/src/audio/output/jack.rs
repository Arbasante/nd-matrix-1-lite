//! Output through JACK, served by PipeWire or a JACK server (Linux), with the buffer the player
//! chooses.
//!
//! `cpal`'s JACK host keeps its client to itself, so the buffer was whatever the server ran at
//! (PipeWire: 1024 frames, 21 ms, unless something asked for less). This client asks for the
//! chosen size with `jack_set_buffer_size`; PipeWire's JACK library turns that into
//! `node.force-quantum` of this program's node, so the graph runs at that size while the program
//! plays and goes back when it closes. Other programs on the same device follow meanwhile, as they
//! do with any JACK server.
//!
//! The process callback renders interleaved frames into a buffer made here (no allocation on the
//! audio thread) and copies them to the two ports.

use super::super::frame::render_frame_to_f32;
use super::lease::Lease;
use super::{Driver, Playing};

/// Frames rendered at a time in the process callback; a larger server block takes several runs.
/// ASSUMED: 8192, the largest buffer JACK servers commonly offer.
const CHUNK: usize = 8192;
/// Client name the server and patchbays show.
const NAME: &str = "ND Matrix 1 Lite";
/// Playback ports `cpal` connected to as well: under PipeWire they follow the default output.
const SYSTEM_PLAYBACK: &str = "system:playback_.*";

/// An open JACK client; closing is dropping.
pub(super) struct Stream {
    _client: jack::AsyncClient<Notes, Process>,
}

/// Fills `left` and `right` from `run`, which renders interleaved stereo frames into the slice it
/// gets, at most `scratch.len() / 2` frames at a time.
fn fill(scratch: &mut [f32], left: &mut [f32], right: &mut [f32], mut run: impl FnMut(&mut [f32])) {
    let per_run = (scratch.len() / 2).max(1);
    for (l, r) in left.chunks_mut(per_run).zip(right.chunks_mut(per_run)) {
        let frames = &mut scratch[..2 * l.len()];
        run(frames);
        for (k, pair) in frames.as_chunks::<2>().0.iter().enumerate() {
            l[k] = pair[0];
            r[k] = pair[1];
        }
    }
}

struct Process {
    left: jack::Port<jack::AudioOut>,
    right: jack::Port<jack::AudioOut>,
    lease: Lease,
    scratch: Box<[f32]>,
}

impl jack::ProcessHandler for Process {
    fn process(&mut self, _: &jack::Client, ps: &jack::ProcessScope) -> jack::Control {
        let (lease, scratch) = (&mut self.lease, &mut self.scratch[..]);
        let left = self.left.as_mut_slice(ps);
        let right = self.right.as_mut_slice(ps);
        fill(scratch, left, right, |frames| {
            lease.run(frames, render_frame_to_f32)
        });
        jack::Control::Continue
    }
}

/// Tells the worker when the server goes away.
struct Notes {
    lost: Box<dyn Fn(String) + Send + Sync>,
}

impl jack::NotificationHandler for Notes {
    fn shutdown(&mut self, _: jack::ClientStatus, reason: &str) {
        (self.lost)(format!("the JACK server stopped ({reason})"));
    }
}

/// Opens the client, asks for `frames` (`None` keeps the server's size) and connects to the
/// system playback ports. The engine runs at the server's rate: `lease_for` gets it, so the
/// engine is built for it.
pub(super) fn open(
    frames: Option<u32>,
    lease_for: impl FnOnce(u32) -> Lease,
    lost: impl Fn(String) + Send + Sync + 'static,
) -> Result<(Stream, Playing), String> {
    let no_server = "no JACK server answers (PipeWire needs the package pipewire-jack)";
    let (client, _) = jack::Client::new(NAME, jack::ClientOptions::NO_START_SERVER)
        .map_err(|e| format!("{no_server}: {e}"))?;
    let port = |name: &str| {
        client
            .register_port(name, jack::AudioOut)
            .map_err(|e| e.to_string())
    };
    let (left, right) = (port("out_L")?, port("out_R")?);
    let rate = client.sample_rate() as u32;
    let process = Process {
        left,
        right,
        lease: lease_for(rate),
        scratch: vec![0.0; 2 * CHUNK].into_boxed_slice(),
    };
    let notes = Notes {
        lost: Box::new(lost),
    };
    let active = client
        .activate_async(notes, process)
        .map_err(|e| e.to_string())?;
    let c = active.as_client();
    // PipeWire applies the size at its next cycle, so `buffer_size` still tells the old one here:
    // what was granted is the request.
    let granted = frames.filter(|&n| match c.set_buffer_size(n) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("[Audio] JACK kept its buffer of {} ({e})", c.buffer_size());
            false
        }
    });
    let ours = [format!("{NAME}:out_L"), format!("{NAME}:out_R")];
    let system = c.ports(Some(SYSTEM_PLAYBACK), None, jack::PortFlags::IS_INPUT);
    for (from, to) in ours.iter().zip(&system) {
        if let Err(e) = c.connect_ports_by_name(from, to) {
            eprintln!("[Audio] could not connect {from} to {to}: {e}");
        }
    }
    let playing = Playing {
        device: "JACK".into(),
        driver: Driver::Jack,
        rate: c.sample_rate() as u32,
        format: "32 bit float".into(),
        frames: Some(granted.unwrap_or_else(|| c.buffer_size())),
    };
    Ok((Stream { _client: active }, playing))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes frame number `k` as `(k, -k)`, counting across runs.
    fn counter() -> impl FnMut(&mut [f32]) {
        let mut k = 0.0;
        move |frames: &mut [f32]| {
            for pair in frames.as_chunks_mut::<2>().0 {
                pair[0] = k;
                pair[1] = -k;
                k += 1.0;
            }
        }
    }

    #[test]
    fn interleaved_frames_land_on_the_two_ports_in_order() {
        let mut scratch = vec![0.0; 2 * 64];
        let (mut l, mut r) = (vec![9.0; 48], vec![9.0; 48]);
        fill(&mut scratch, &mut l, &mut r, counter());
        assert!(l.iter().enumerate().all(|(k, &v)| v == k as f32), "{l:?}");
        assert!(
            r.iter().enumerate().all(|(k, &v)| v == -(k as f32)),
            "{r:?}"
        );
    }

    #[test]
    fn a_block_larger_than_the_scratch_takes_several_runs() {
        let mut scratch = vec![0.0; 2 * 16];
        let (mut l, mut r) = (vec![0.0; 50], vec![0.0; 50]);
        let mut runs = Vec::new();
        let mut inner = counter();
        fill(&mut scratch, &mut l, &mut r, |f| {
            runs.push(f.len() / 2);
            inner(f)
        });
        assert_eq!(runs, [16, 16, 16, 2]);
        assert_eq!(l[49], 49.0);
        assert_eq!(r[17], -17.0);
    }

    #[test]
    fn the_scratch_holds_the_largest_usual_block() {
        assert!(CHUNK >= 4096 && SYSTEM_PLAYBACK.starts_with("system:"));
        assert!(!NAME.contains(':'), "a colon would break the port names");
    }
}
