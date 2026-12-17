//! Sample storage of a piano stroke: `f32`, or the 16 bit integers of the `.npno` decoder.
//!
//! A decoded `.npno` sample is the integer `y` over 8192. Keeping `y` itself takes half the memory
//! of the float and plays the same bits (`tests::both_forms_play_the_same_bits`), so eight pianos
//! fit where four did (D308). The float form stays for WAV / SFZ material and the full application.

use super::q31_kernel::Y_PER_UNIT;
use std::sync::Arc;

/// One stored sample, read by the interpolation kernels.
pub trait Tap: Copy {
    /// The sample in PCM units (full scale 1.0).
    fn unit(self) -> f32;
    /// The sample as the decoder's integer `y`.
    fn y(self) -> i32;
    /// The stored number as a float; `raw() * UNIT` is the sample in PCM units.
    fn raw(self) -> f32;
    const UNIT: f32;
}

impl Tap for f32 {
    const UNIT: f32 = 1.0;

    #[inline(always)]
    fn raw(self) -> f32 {
        self
    }

    #[inline(always)]
    fn unit(self) -> f32 {
        self
    }

    /// `(x * 8192).round() as i32` without the C library call `f32::round` is on baseline x86-64:
    /// in `f64` adding half away from zero is exact for every `f32`, the cast truncates.
    #[inline(always)]
    fn y(self) -> i32 {
        let y = f64::from(self * Y_PER_UNIT);
        (y + 0.5f64.copysign(y)) as i32
    }
}

impl Tap for i16 {
    const UNIT: f32 = 1.0 / Y_PER_UNIT;

    #[inline(always)]
    fn raw(self) -> f32 {
        f32::from(self)
    }

    #[inline(always)]
    fn unit(self) -> f32 {
        f32::from(self) / Y_PER_UNIT
    }

    #[inline(always)]
    fn y(self) -> i32 {
        i32::from(self)
    }
}

/// PCM of one channel of a stroke, shared between voices. Two values are equal when every sample
/// is, whatever the storage.
#[derive(Debug, Clone)]
pub enum PianoPcm {
    Float(Arc<[f32]>),
    Int16(Arc<[i16]>),
}

impl PianoPcm {
    pub fn len(&self) -> usize {
        match self {
            Self::Float(p) => p.len(),
            Self::Int16(p) => p.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Memory the samples take.
    pub fn bytes(&self) -> usize {
        match self {
            Self::Float(p) => std::mem::size_of_val(&**p),
            Self::Int16(p) => std::mem::size_of_val(&**p),
        }
    }

    /// Sample `i` in PCM units; panics past the end.
    pub fn get(&self, i: usize) -> f32 {
        match self {
            Self::Float(p) => p[i],
            Self::Int16(p) => p[i].unit(),
        }
    }

    /// All samples in PCM units.
    pub fn iter(&self) -> impl Iterator<Item = f32> + '_ {
        (0..self.len()).map(|i| self.get(i))
    }
}

impl PartialEq for PianoPcm {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl From<Arc<[f32]>> for PianoPcm {
    fn from(p: Arc<[f32]>) -> Self {
        Self::Float(p)
    }
}

impl From<Vec<f32>> for PianoPcm {
    fn from(p: Vec<f32>) -> Self {
        Self::Float(p.into())
    }
}

impl From<Arc<[i16]>> for PianoPcm {
    fn from(p: Arc<[i16]>) -> Self {
        Self::Int16(p)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{NpnoSound, PianoLayer};
    use super::*;

    #[test]
    fn taps_round_trip_every_integer() {
        for y in i16::MIN..=i16::MAX {
            assert_eq!(y.unit().y(), y.y());
        }
    }

    #[test]
    fn equality_and_size_look_at_the_samples() {
        let ints: Vec<i16> = vec![0, 8192, -4096, i16::MAX];
        let int = PianoPcm::from(Arc::<[i16]>::from(ints.clone()));
        let float = PianoPcm::from(ints.iter().map(|y| y.unit()).collect::<Vec<f32>>());
        assert_eq!(int, float);
        assert_eq!((int.bytes(), float.bytes()), (8, 16));
        assert_eq!((int.get(1), int.len(), int.is_empty()), (1.0, 4, false));
        assert_ne!(int, PianoPcm::from(vec![0.0; 4]));
    }

    #[test]
    fn both_forms_play_the_same_bits() {
        let ys: Arc<[i16]> = (0..9600)
            .map(|n| ((n as f32 * 0.05).sin() * 6000.0) as i16)
            .collect();
        let play = |pcm: PianoPcm| {
            let mut snd = NpnoSound::new_synthetic("pcm", 60, &[0.0], 44_100.0);
            snd.strokes[0].pcm = pcm;
            snd.strokes[0].integer_pcm = true;
            let mut piano = PianoLayer::new(48_000.0);
            piano.set_sound(Some(Arc::new(snd)));
            piano.note_on(64, 100);
            (0..9600)
                .map(|_| piano.render_frame().map(f32::to_bits))
                .collect::<Vec<_>>()
        };
        let float: Vec<f32> = ys.iter().map(|y| y.unit()).collect();
        let want = play(float.into());
        assert!(want.iter().any(|f| f[0] != 0));
        assert_eq!(play(ys.into()), want);
    }
}
