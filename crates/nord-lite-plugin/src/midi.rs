//! The notes and controllers of the host, as the engine reads them.

use nih_plug::prelude::NoteEvent;
use nord_core::midi::MidiEvent;

/// `0..=1` of the host as a MIDI value.
fn seven_bit(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 127.0).round() as u8
}

/// The event for the engine, `None` for what it does not play. CLAP names "every key" with a number
/// that is no MIDI note: it is left out.
pub fn event(from: &NoteEvent<()>) -> Option<MidiEvent> {
    let event = match *from {
        NoteEvent::NoteOn {
            channel,
            note,
            velocity,
            ..
        } => MidiEvent::NoteOn {
            channel,
            note,
            // 0 would be a note off; the softest note is still a note.
            velocity: seven_bit(velocity).max(1),
        },
        NoteEvent::NoteOff {
            channel,
            note,
            velocity,
            ..
        } => MidiEvent::NoteOff {
            channel,
            note,
            velocity: seven_bit(velocity),
        },
        NoteEvent::Choke { channel, note, .. } => MidiEvent::NoteOff {
            channel,
            note,
            velocity: 0,
        },
        NoteEvent::MidiCC {
            channel, cc, value, ..
        } => MidiEvent::ControlChange {
            channel,
            controller: cc,
            value: seven_bit(value),
        },
        NoteEvent::MidiChannelPressure {
            channel, pressure, ..
        } => MidiEvent::ChannelAftertouch {
            channel,
            pressure: seven_bit(pressure),
        },
        NoteEvent::MidiProgramChange {
            channel, program, ..
        } => MidiEvent::ProgramChange { channel, program },
        NoteEvent::MidiPitchBend { channel, value, .. } => MidiEvent::PitchBend {
            channel,
            value: (value.clamp(0.0, 1.0) * 16383.0).round() as u16,
        },
        _ => return None,
    };
    match event {
        MidiEvent::NoteOn { note, .. } | MidiEvent::NoteOff { note, .. } if note > 127 => None,
        _ => Some(event),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(note: u8, velocity: f32) -> NoteEvent<()> {
        NoteEvent::NoteOn {
            timing: 0,
            voice_id: None,
            channel: 2,
            note,
            velocity,
        }
    }

    #[test]
    fn notes_keep_their_key_and_strength() {
        let want = |velocity| {
            Some(MidiEvent::NoteOn {
                channel: 2,
                note: 60,
                velocity,
            })
        };
        assert_eq!(event(&on(60, 1.0)), want(127));
        assert_eq!(event(&on(60, 0.0)), want(1));
        assert_eq!(event(&on(255, 0.5)), None, "every key of CLAP");
    }

    #[test]
    fn the_pedal_and_the_bender_arrive() {
        let pedal = NoteEvent::MidiCC {
            timing: 0,
            channel: 0,
            cc: 64,
            value: 1.0,
        };
        let want = MidiEvent::ControlChange {
            channel: 0,
            controller: 64,
            value: 127,
        };
        assert_eq!(event(&pedal), Some(want));
        let bend = NoteEvent::MidiPitchBend {
            timing: 0,
            channel: 0,
            value: 0.5,
        };
        let want = MidiEvent::PitchBend {
            channel: 0,
            value: 8192,
        };
        assert_eq!(event(&bend), Some(want));
    }
}
