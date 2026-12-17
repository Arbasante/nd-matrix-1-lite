//! What is different in samples of library version 3 (`.nsmp3`): a shorter key map, and stereo frames
//! that are one bitstream with the channels in turn. Everything else is as in `.nsmp4`
//! (`sample.rs`), see `docs/specs/cbin-and-presets.md` §5.9.

use super::sample::{fixed_lpc_predict, SampleZone};

/// Chunk id of `\0map` in version 3 (21 in version 4).
///
/// VERIFIED: all 29 `.nsmp3` entries of three vendor bundles (`.ns3fb`, `.nw2pbundle`,
/// `.ne6pbundle`) have it, checked by `every_sound_of_a_real_bank_is_heard` of `nord-lite`.
pub(crate) const MAP_ID: u32 = 12;
/// Chunk id of `\0stk` in version 3 (11 in version 4). VERIFIED: as [`MAP_ID`].
pub(crate) const STK_ID: u32 = 10;

/// Offset of the number of zones: 6 bytes, then 128 keys of 6 bytes. VERIFIED: the zones of all 29
/// files name exactly the strokes of the file, checked as [`MAP_ID`].
const COUNT_AT: usize = 6 + 128 * 6;
/// Bytes of a zone: lowest key, highest key, 3 bytes, stroke id (`u32` BE), 2 bytes. VERIFIED: as
/// [`COUNT_AT`].
const ZONE: usize = 11;

/// The zones of a version 3 key map. They have no velocity range, and the root key is the one of the
/// stroke (0 here).
pub(crate) fn zones(map: &[u8]) -> Vec<SampleZone> {
    let count = map.get(COUNT_AT).copied().map_or(0, usize::from);
    let records = map.get(COUNT_AT + 1..).unwrap_or_default();
    let zone = |(zone_index, r): (u16, &[u8; ZONE])| SampleZone {
        zone_index,
        root_key: 0,
        key_low: r[0],
        key_high: r[1],
        vel_low: 1,
        vel_high: 127,
        stroke_id: u32::from_be_bytes([r[5], r[6], r[7], r[8]]),
    };
    let records = records.as_chunks::<ZONE>().0.iter().take(count);
    (0..).zip(records).map(zone).collect()
}

/// Chunk id of `\0map` in the samples of the Wave 2 bank that have `\0stk` 11 (D320): the count at
/// [`COUNT_AT`], then zones of [`ZONE14`] bytes, and stereo frames as in version 3.
///
/// VERIFIED: in `Nord Wave 2 Factory Restore RevC v1.14.nw2b` every stereo stroke of a sample with
/// this map walks to its end sentinel as one joint bitstream (183 of 183; as split channels: 20 of
/// 183), while every stereo stroke under `\0map` 21 of the Stage 4, Piano 6 and Electro 7 banks
/// walks as split channels; the zones name the strokes
/// of their file with their root keys. Checked by `every_sound_of_a_real_bank_is_heard` of
/// `nord-lite` on that bank and `a_map_14_sample_has_its_zones_and_joint_stereo`.
pub(crate) const MAP14_ID: u32 = 14;
/// Bytes of a zone of [`MAP14_ID`]: root key, highest key, lowest key, 4 bytes, stroke id (`u32`
/// BE), 1 byte, lowest velocity, 1 byte, highest velocity. VERIFIED: as [`MAP14_ID`].
const ZONE14: usize = 16;

/// The zones of a [`MAP14_ID`] key map.
pub(crate) fn zones14(map: &[u8]) -> Vec<SampleZone> {
    let count = map.get(COUNT_AT).copied().map_or(0, usize::from);
    let records = map.get(COUNT_AT + 1..).unwrap_or_default();
    let zone = |(zone_index, r): (u16, &[u8; ZONE14])| SampleZone {
        zone_index,
        root_key: r[0],
        key_low: r[2],
        key_high: r[1],
        vel_low: r[13],
        vel_high: r[15],
        stroke_id: u32::from_be_bytes([r[8], r[9], r[10], r[11]]),
    };
    let records = records.as_chunks::<ZONE14>().0.iter().take(count);
    (0..).zip(records).map(zone).collect()
}

/// Decodes the `frames` stereo frames in `data`: left and right residuals of `nbits` bits in turn.
pub(crate) fn decode_stereo(
    data: &[u8],
    frames: usize,
    order: u8,
    nbits: u32,
    hist: [&mut [i64; 4]; 2],
    out: [&mut Vec<f32>; 2],
) {
    let (mut buf, mut have) = (0u64, 0u32);
    let mut words = data.as_chunks::<4>().0.iter();
    for i in 0..frames * 2 {
        if have < nbits {
            let word = words.next().copied().unwrap_or_default();
            buf = (buf << 32) | u64::from(u32::from_be_bytes(word));
            have += 32;
        }
        have -= nbits;
        let raw = (buf >> have) as u32;
        let residual = ((raw << (32 - nbits)) as i32) >> (32 - nbits);
        let h = &mut *hist[i % 2];
        let sample = fixed_lpc_predict(order, h) + i64::from(residual);
        *h = [h[1], h[2], h[3], sample];
        out[i % 2].push(sample as f32 / 8192.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::SynthSampleSound;

    fn chunk(tag: &[u8; 4], id: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = tag.to_vec();
        out.extend(id.to_be_bytes());
        out.extend((payload.len() as u32).to_be_bytes());
        out.extend(payload);
        out
    }

    /// A stereo stroke of one frame of order 0 with 12-bit samples.
    fn stroke(id: u32, root: u8, pairs: &[(i32, i32)]) -> Vec<u8> {
        let mut s = vec![0u8; 0x44];
        s[..4].copy_from_slice(&id.to_be_bytes());
        (s[5], s[8]) = (root, 2);
        s[6..8].copy_from_slice(&35_002u16.to_be_bytes());
        s[0x2A] = 1;
        let ns = 2 * pairs.len() as u32;
        s.extend((ns | 11 << 19).to_be_bytes());
        let mut bits = String::new();
        for v in pairs.iter().flat_map(|p| [p.0, p.1]) {
            bits.push_str(&format!("{:012b}", v & 0xFFF));
        }
        while !bits.len().is_multiple_of(32) {
            bits.push('0');
        }
        for byte in bits.as_bytes().chunks(8) {
            let text = std::str::from_utf8(byte).expect("text");
            s.push(u8::from_str_radix(text, 2).expect("bits"));
        }
        s.extend(0x0080_0040u32.to_be_bytes());
        s
    }

    #[test]
    fn a_version_3_stereo_sample_becomes_a_playable_sound() {
        let mut map = vec![0u8; COUNT_AT];
        map.push(2);
        for (low, high, id) in [(0u8, 59u8, 7u32), (60, 127, 9)] {
            map.extend([low, high, 0, 0, 1]);
            map.extend(id.to_be_bytes());
            map.extend([0, 1]);
        }
        map.extend([0, 0]);
        let mut file = vec![0u8; 0x3C];
        file[..4].copy_from_slice(b"CBIN");
        file[4] = 1;
        file[8..12].copy_from_slice(b"nsmp");
        file[0x2C..0x30].copy_from_slice(b"NSMP");
        // Five pairs: the frame does not end on a word, nor would one channel alone.
        let pairs = [(1, -1), (200, -300), (2047, -2048), (5, 6), (-7, 8)];
        file.extend(chunk(b"\0map", MAP_ID, &map));
        file.extend(chunk(b"\0stk", STK_ID, &stroke(7, 48, &pairs)));
        file.extend(chunk(b"\0stk", STK_ID, &stroke(9, 72, &pairs[1..])));
        let sound = SynthSampleSound::from_nsmp4_bytes(&file).expect("sound");
        let zones: Vec<_> = sound
            .zones
            .iter()
            .map(|z| (z.root_key, z.key_low, z.key_high, z.pcm.len()))
            .collect();
        assert_eq!(zones, [(48, 0, 59, 5), (72, 60, 127, 4)]);
        let first = &sound.zones[0];
        let right = first.pcm_right.as_ref().expect("stereo");
        for (i, (l, r)) in pairs.into_iter().enumerate() {
            assert_eq!(first.pcm[i], l as f32 / 8192.0, "left {i}");
            assert_eq!(right[i], r as f32 / 8192.0, "right {i}");
        }
    }

    #[test]
    fn a_map_14_sample_has_its_zones_and_joint_stereo() {
        let mut map = vec![0u8; COUNT_AT];
        map.push(2);
        // The first two zones of `3-Bassoons Legato_SO 3.01`.
        for (root, high, low, id) in [(0x22u8, 0x23u8, 0u8, 15u32), (0x25, 0x7F, 0x24, 19)] {
            map.extend([root, high, low, 0, 0, 0, 0, 1]);
            map.extend(id.to_be_bytes());
            map.extend([0, 1, 0, 0x7F]);
        }
        map.push(0);
        let found = zones14(&map);
        let got: Vec<_> = found
            .iter()
            .map(|z| {
                (
                    z.root_key,
                    z.key_low,
                    z.key_high,
                    z.vel_low,
                    z.vel_high,
                    z.stroke_id,
                )
            })
            .collect();
        assert_eq!(got, [(34, 0, 35, 1, 127, 15), (37, 36, 127, 1, 127, 19)]);

        let mut file = vec![0u8; 0x3C];
        file[..4].copy_from_slice(b"CBIN");
        file[4] = 1;
        file[8..12].copy_from_slice(b"nsmp");
        file[0x2C..0x30].copy_from_slice(b"NSMP");
        let pairs = [(1, -1), (200, -300), (2047, -2048), (5, 6), (-7, 8)];
        file.extend(chunk(b"\0map", MAP14_ID, &map));
        // `\0stk` 11 as in version 4, but one joint bitstream.
        file.extend(chunk(b"\0stk", 11, &stroke(15, 34, &pairs)));
        file.extend(chunk(b"\0stk", 11, &stroke(19, 37, &pairs[1..])));
        let sound = SynthSampleSound::from_nsmp4_bytes(&file).expect("sound");
        let zones: Vec<_> = sound
            .zones
            .iter()
            .map(|z| (z.root_key, z.key_low, z.key_high, z.pcm.len()))
            .collect();
        assert_eq!(zones, [(34, 0, 35, 5), (37, 36, 127, 4)]);
        let right = sound.zones[0].pcm_right.as_ref().expect("stereo");
        assert_eq!(right[2], -2048.0 / 8192.0);
        assert!(zones14(&[]).is_empty());
    }

    #[test]
    fn a_short_map_has_the_zones_that_are_there() {
        assert!(zones(&[]).is_empty());
        let mut map = vec![0u8; COUNT_AT];
        map.push(9);
        map.extend([1u8; ZONE + 4]);
        assert_eq!(zones(&map).len(), 1);
    }
}
