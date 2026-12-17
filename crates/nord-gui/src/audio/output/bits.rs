//! Sample sizes of the sound card and how a frame is written in each.

// Exclusive mode, which writes them, is of Windows; the choice itself is in every settings file.
#![cfg_attr(not(windows), allow(dead_code))]

use super::super::frame::render_frame_to_i16;
use serde::{Deserialize, Serialize};

/// Sample size the player chooses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bits {
    B16,
    #[default]
    B24,
    B32,
}

impl Bits {
    pub const ALL: [Self; 3] = [Self::B16, Self::B24, Self::B32];

    pub fn label(self) -> &'static str {
        match self {
            Self::B16 => "16 bit",
            Self::B24 => "24 bit",
            Self::B32 => "32 bit",
        }
    }

    /// Layouts a device may use for this size, the usual one first.
    pub(super) fn layouts(self) -> &'static [Layout] {
        match self {
            Self::B16 => &[Layout::I16, Layout::I16Plain],
            Self::B24 => &[Layout::I24, Layout::I24In32],
            Self::B32 => &[Layout::I32, Layout::F32],
        }
    }
}

/// Memory layout of a sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    I16,
    /// The same samples, announced with the old short format header some drivers insist on.
    I16Plain,
    I24,
    /// 24 bits at the top of a 32 bit word.
    I24In32,
    I32,
    F32,
}

impl Layout {
    /// Bits a sample takes in memory.
    pub fn container(self) -> u16 {
        match self {
            Self::I16 | Self::I16Plain => 16,
            Self::I24 => 24,
            Self::I24In32 | Self::I32 | Self::F32 => 32,
        }
    }

    /// Bits that carry sound.
    pub fn valid(self) -> u16 {
        match self {
            Self::I24In32 => 24,
            other => other.container(),
        }
    }

    pub fn label(self) -> String {
        let kind = if self == Self::F32 { " float" } else { "" };
        format!("{} bit{kind}", self.valid())
    }
}

/// `x` (full scale 1.0) as a 32 bit integer, clamped.
fn to_i32(x: f32) -> i32 {
    // f64: an f32 cannot hold the largest i32. The cast saturates and maps NaN to 0.
    (f64::from(x) * f64::from(i32::MAX)) as i32
}

/// Writes one stereo frame with `one` per sample; further channels stay silent.
fn write<S: Copy>(l: f32, r: f32, frame: &mut [S], silence: S, one: impl Fn(f32) -> S) {
    match frame {
        [only] => *only = one(0.5 * (l + r)),
        [a, b, rest @ ..] => {
            (*a, *b) = (one(l), one(r));
            rest.fill(silence);
        }
        [] => {}
    }
}

pub(super) fn frame_i16(channels: usize, l: f32, r: f32, frame: &mut [i16]) {
    render_frame_to_i16(channels, l, r, frame);
}

pub(super) fn frame_i24(_: usize, l: f32, r: f32, frame: &mut [[u8; 3]]) {
    write(l, r, frame, [0; 3], |x| {
        let [_, a, b, c] = to_i32(x).to_le_bytes();
        [a, b, c]
    });
}

pub(super) fn frame_i24_in_32(_: usize, l: f32, r: f32, frame: &mut [i32]) {
    write(l, r, frame, 0, |x| to_i32(x) & !0xFF);
}

pub(super) fn frame_i32(_: usize, l: f32, r: f32, frame: &mut [i32]) {
    write(l, r, frame, 0, to_i32);
}

pub(super) fn frame_f32(_: usize, l: f32, r: f32, frame: &mut [f32]) {
    write(l, r, frame, 0.0, |x| x.clamp(-1.0, 1.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn i24(b: [u8; 3]) -> i32 {
        i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8
    }

    #[test]
    fn full_scale_half_and_overload_in_every_size() {
        let mut a = [[0u8; 3]; 2];
        frame_i24(2, 0.5, -0.5, &mut a);
        assert_eq!(a.map(i24), [4_194_303, -4_194_304]);
        frame_i24(2, 3.0, -3.0, &mut a);
        assert_eq!(a.map(i24), [8_388_607, -8_388_608]);
        let mut b = [0i32; 2];
        frame_i32(2, 1.0, f32::NAN, &mut b);
        assert_eq!(b, [i32::MAX, 0]);
        frame_i24_in_32(2, 1.0, 0.5, &mut b);
        assert_eq!(b.map(|x| x & 0xFF), [0, 0]);
        assert_eq!(b[0] >> 8, 8_388_607);
        let mut c = [0.0f32; 2];
        frame_f32(2, 2.0, -0.25, &mut c);
        assert_eq!(c, [1.0, -0.25]);
        let mut d = [0i16; 2];
        frame_i16(2, 1.0, -1.0, &mut d);
        assert_eq!(d[0], i16::MAX);
    }

    #[test]
    fn mono_gets_the_mean_and_more_channels_stay_silent() {
        let mut one = [0.0f32];
        frame_f32(1, 0.5, 0.1, &mut one);
        assert!((one[0] - 0.3).abs() < 1e-6);
        let mut four = [9.0f32; 4];
        frame_f32(4, 0.5, 0.1, &mut four);
        assert_eq!(four, [0.5, 0.1, 0.0, 0.0]);
    }

    #[test]
    fn every_layout_carries_the_size_it_is_offered_for() {
        for (bits, want) in Bits::ALL.into_iter().zip([16, 24, 32]) {
            assert!(bits.layouts().iter().all(|l| l.valid() == want));
            assert!(bits.label().starts_with(&want.to_string()));
        }
        assert_eq!(Layout::F32.label(), "32 bit float");
        assert_eq!(Layout::I24In32.container(), 32);
    }
}
