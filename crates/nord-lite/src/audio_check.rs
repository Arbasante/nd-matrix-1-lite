//! `--audio-check`: lists the audio outputs, or runs one of them silently in every way the
//! MIDI / AUDIO window offers and reports what the device really does.

use nord_gui::audio::midi_ports::MidiChoice;
use nord_gui::audio::output::{AudioOutput, Bits, Driver, OutputSetup, OutputView};
use nord_gui::audio::{start_configurable, AudioHandle};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Wait for an output to open, and time it then runs.
const OPEN_WAIT: Duration = Duration::from_secs(10);
const RUN: Duration = Duration::from_millis(1500);
/// Buffers tried, in frames.
const BUFFERS: [Option<u32>; 5] = [None, Some(64), Some(128), Some(256), Some(512)];

/// What to try on `device` after the mixer: every rate and size, then every buffer.
fn plan(device: &str, formats: &[(u32, Bits)]) -> Vec<OutputSetup> {
    let direct = |rate, bits, frames| OutputSetup {
        driver: Driver::Exclusive,
        device: Some(device.to_string()),
        rate,
        bits,
        frames,
    };
    let every = formats
        .iter()
        .map(|(r, b)| direct(Some(*r), *b, Some(256)))
        .collect::<Vec<_>>();
    let buffers = BUFFERS.map(|n| direct(None, Bits::default(), n));
    every.into_iter().chain(buffers).collect()
}

fn opened(out: &AudioOutput) -> OutputView {
    let start = Instant::now();
    loop {
        let v = out.snapshot();
        if v.playing.is_some() || !v.status.is_empty() || start.elapsed() > OPEN_WAIT {
            return v;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn report(audio: &AudioHandle, v: &OutputView) -> String {
    let Some(p) = &v.playing else {
        return format!("no sound: {}", v.status);
    };
    let m = audio.meter().snapshot();
    let wish = format!(
        "{:?} {:?} Hz {:?} {:?}",
        v.setup.driver, v.setup.rate, v.setup.bits, v.setup.frames
    );
    format!(
        "{wish} -> {:?} {} Hz, {}, buffer {:?} | {} blocks, last {} frames, late {}, worst gap {:.1} ms {}",
        p.driver, p.rate, p.format, p.frames, m.blocks, m.frames, m.late, m.worst_gap_ms, v.status
    )
}

/// Runs the check; `device` is part of a device name.
pub fn run(device: Option<&str>) -> Result<(), String> {
    let keys = Arc::new(std::array::from_fn(|_| AtomicBool::new(false)));
    let (audio, out) = start_configurable(keys, OutputSetup::default(), MidiChoice::Off);
    let v = opened(&out);
    println!("default: {}", report(&audio, &v));
    for d in &v.devices {
        println!("output: {d}");
    }
    let Some(part) = device else {
        return Ok(());
    };
    let name = v.devices.iter().find(|d| d.contains(part));
    let name = name.ok_or(format!("no output called \"{part}\""))?.clone();
    let mixer = OutputSetup {
        device: Some(name.clone()),
        ..OutputSetup::default()
    };
    out.apply(mixer);
    let formats = opened(&out).formats;
    println!("exclusive formats of {name}: {formats:?}");
    for setup in plan(&name, &formats) {
        out.apply(setup);
        opened(&out);
        std::thread::sleep(RUN);
        println!("{}", report(&audio, &out.snapshot()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_covers_every_format_and_buffer() {
        let formats = [(44_100, Bits::B16), (48_000, Bits::B24)];
        let p = plan("Box", &formats);
        assert_eq!(p.len(), formats.len() + BUFFERS.len());
        assert!(p.iter().all(|s| s.driver == Driver::Exclusive));
        assert!(p.iter().all(|s| s.device.as_deref() == Some("Box")));
        assert_eq!((p[1].rate, p[1].bits), (Some(48_000), Bits::B24));
    }

    #[test]
    fn a_report_without_sound_says_why() {
        let (audio, _rx) = AudioHandle::new();
        let v = OutputView {
            status: "No sound: unplugged.".into(),
            ..OutputView::default()
        };
        assert!(report(&audio, &v).contains("unplugged"));
    }
}
