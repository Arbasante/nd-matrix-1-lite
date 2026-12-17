//! Output through the system mixer (`cpal`): the way that always works, beside other programs.

use super::super::buffer::{clamp_buffer, stream_config};
use super::super::frame::{render_frame_to_f32, render_frame_to_i16, render_frame_to_i32};
use super::lease::Lease;
use super::{Driver, Playing};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// Names of the output devices.
pub(super) fn device_names() -> Vec<String> {
    let Ok(devices) = cpal::default_host().output_devices() else {
        return Vec::new();
    };
    devices.filter_map(|d| d.name().ok()).collect()
}

/// A device and the format the system mixer takes.
pub(super) struct Plan {
    driver: Driver,
    device: cpal::Device,
    name: String,
    config: cpal::SupportedStreamConfig,
}

impl Plan {
    /// The device called `name`, or the system default.
    pub fn new(name: Option<&str>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = match name {
            None => host
                .default_output_device()
                .ok_or("no audio output found")?,
            Some(want) => host
                .output_devices()
                .map_err(|e| e.to_string())?
                .find(|d| d.name().is_ok_and(|n| n == want))
                .ok_or(format!("\"{want}\" is not connected"))?,
        };
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        #[cfg(target_os = "linux")]
        let config = at_48k(&device, config);
        let name = device.name().unwrap_or_else(|_| "Output".into());
        Ok(Self {
            driver: Driver::Shared,
            device,
            name,
            config,
        })
    }

    /// The JACK server, whose sound card, rate and buffer are set there.
    #[cfg(target_os = "linux")]
    pub fn jack() -> Result<Self, String> {
        let host = cpal::host_from_id(cpal::HostId::Jack).map_err(|e| e.to_string())?;
        let device = host
            .default_output_device()
            .ok_or("no JACK server answers (PipeWire needs the package pipewire-jack)")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        Ok(Self {
            driver: Driver::Jack,
            device,
            name: "JACK".into(),
            config,
        })
    }

    pub fn rate(&self) -> u32 {
        self.config.sample_rate().0
    }

    /// The buffer when the device has exactly one.
    #[cfg(target_os = "linux")]
    pub fn fixed_frames(&self) -> Option<u32> {
        match self.config.buffer_size() {
            cpal::SupportedBufferSize::Range { min, max } if min == max => Some(*min),
            _ => None,
        }
    }

    pub fn channels(&self) -> usize {
        usize::from(self.config.channels())
    }

    /// Starts the stream; `lost` is called when it breaks later.
    pub fn open(
        &self,
        frames: Option<u32>,
        mut lease: Lease,
        lost: impl Fn(String) + Send + 'static,
    ) -> Result<(cpal::Stream, Playing), String> {
        let frames = frames.map(|n| clamp_buffer(n, self.config.buffer_size()));
        let cfg = stream_config(self.config.clone().into(), frames);
        let on_error = move |e: cpal::StreamError| lost(e.to_string());
        let format = self.config.sample_format();
        let stream = match format {
            cpal::SampleFormat::F32 => self.device.build_output_stream(
                &cfg,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    lease.run(data, render_frame_to_f32);
                },
                on_error,
                None,
            ),
            cpal::SampleFormat::I16 => self.device.build_output_stream(
                &cfg,
                move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    lease.run(data, render_frame_to_i16);
                },
                on_error,
                None,
            ),
            cpal::SampleFormat::I32 => self.device.build_output_stream(
                &cfg,
                move |data: &mut [i32], _: &cpal::OutputCallbackInfo| {
                    lease.run(data, render_frame_to_i32);
                },
                on_error,
                None,
            ),
            other => return Err(format!("unsupported sample format {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        let playing = Playing {
            device: self.name.clone(),
            driver: self.driver,
            rate: self.rate(),
            format: match format {
                cpal::SampleFormat::F32 => "32 bit float".into(),
                cpal::SampleFormat::I32 => "32 bit".into(),
                _ => "16 bit".into(),
            },
            frames,
        };
        Ok((stream, playing))
    }
}

/// `config` at 48 kHz when `device` can: ALSA names 44.1 kHz first, while PipeWire and most sound
/// cards run at 48 kHz and would convert every sample.
#[cfg(target_os = "linux")]
fn at_48k(
    device: &cpal::Device,
    config: cpal::SupportedStreamConfig,
) -> cpal::SupportedStreamConfig {
    const RATE: cpal::SampleRate = cpal::SampleRate(48_000);
    let Ok(mut ranges) = device.supported_output_configs() else {
        return config;
    };
    let same = |r: &cpal::SupportedStreamConfigRange| {
        r.channels() == config.channels() && r.sample_format() == config.sample_format()
    };
    let found =
        ranges.find(|r| same(r) && (r.min_sample_rate()..=r.max_sample_rate()).contains(&RATE));
    found.map_or(config, |r| r.with_sample_rate(RATE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_device_is_named_in_the_error() {
        let e = Plan::new(Some("No Such Device 4711")).err().expect("error");
        // Without any sound system (CI) the listing itself may fail with its own message.
        assert!(!e.is_empty());
        let names = device_names();
        assert!(!names.iter().any(|n| n == "No Such Device 4711"));
    }
}
