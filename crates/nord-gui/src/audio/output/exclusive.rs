//! WASAPI exclusive mode: the sound card runs at the chosen rate, bits and buffer (Windows).
//!
//! `cpal` opens shared streams only, where the system mixer fixes the format and adds its own
//! buffer. Here the engine fills the device buffer itself, on every event of the device. After the
//! set-up the loop makes no allocation and takes no lock.

use super::bits::{frame_f32, frame_i16, frame_i24, frame_i24_in_32, frame_i32, Bits, Layout};
use super::lease::Lease;
use super::{Driver, Playing};
use crossbeam_channel::{bounded, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows::core::{Error, BSTR, PCWSTR};
use windows::Win32::Devices::Properties::DEVPKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
    MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED,
    AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED, AUDCLNT_E_INVALID_DEVICE_PERIOD,
    AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, DEVICE_STATE_ACTIVE,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, WAVE_FORMAT_PCM,
};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

/// Rates offered. ASSUMED: higher ones cost the engine two to four times the work for nothing a
/// listener would notice.
const RATES: [u32; 4] = [44_100, 48_000, 88_200, 96_000];
const CHANNELS: u16 = 2;
/// Front left and front right.
const STEREO_MASK: u32 = 3;
/// 100 ns steps in a second, the time unit of WASAPI.
const HNS: i64 = 10_000_000;
/// Wait for a device event, and how many misses in a row mean the device is gone. ASSUMED: one
/// second in all, far above any device period.
const WAIT_MS: u32 = 250;
const MISSES: u32 = 4;

/// Initialises COM on the calling thread; a thread that has it already keeps its mode.
fn com() {
    // SAFETY: no pointer is passed; the result only says that the thread was initialised before.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

/// The error in words a player can act on.
fn explain(e: &Error) -> String {
    let code = e.code();
    if code == AUDCLNT_E_DEVICE_IN_USE {
        "another program is using the device".into()
    } else if code == AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED {
        "Windows does not allow exclusive mode for this device \
         (Sound settings, device properties, Advanced)"
            .into()
    } else {
        format!("{} ({:#010x})", e.message().trim(), code.0)
    }
}

fn device_name(device: &IMMDevice) -> Result<String, Error> {
    // SAFETY: the property key is a constant with the layout of PROPERTYKEY (same two fields).
    let key = DEVPKEY_Device_FriendlyName;
    let value = unsafe {
        let key = std::ptr::addr_of!(key).cast();
        device.OpenPropertyStore(STGM_READ)?.GetValue(key)?
    };
    Ok(BSTR::try_from(&value)?.to_string())
}

/// The output called `name`, or the default one, with its name.
fn find(name: Option<&str>) -> Result<(IMMDevice, String), String> {
    com();
    let search = || -> Result<Option<(IMMDevice, String)>, Error> {
        // SAFETY: plain COM calls on interfaces that live in this block.
        unsafe {
            let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let Some(want) = name else {
                let device = all.GetDefaultAudioEndpoint(eRender, eConsole)?;
                let name = device_name(&device)?;
                return Ok(Some((device, name)));
            };
            let list = all.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..list.GetCount()? {
                let device = list.Item(i)?;
                if device_name(&device).is_ok_and(|n| n == want) {
                    return Ok(Some((device, want.to_string())));
                }
            }
            Ok(None)
        }
    };
    search()
        .map_err(|e| explain(&e))?
        .ok_or(format!("\"{}\" is not connected", name.unwrap_or("Output")))
}

fn client(device: &IMMDevice) -> Result<IAudioClient, Error> {
    // SAFETY: plain COM call.
    unsafe { device.Activate(CLSCTX_ALL, None) }
}

/// Header that describes `layout` at `rate` to the driver.
fn header(layout: Layout, rate: u32) -> WAVEFORMATEXTENSIBLE {
    let bytes = CHANNELS * layout.container() / 8;
    let plain = layout == Layout::I16Plain;
    let extra = size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>();
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: if plain {
                WAVE_FORMAT_PCM as u16
            } else {
                WAVE_FORMAT_EXTENSIBLE as u16
            },
            nChannels: CHANNELS,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * u32::from(bytes),
            nBlockAlign: bytes,
            wBitsPerSample: layout.container(),
            cbSize: if plain { 0 } else { extra as u16 },
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: layout.valid(),
        },
        dwChannelMask: STEREO_MASK,
        SubFormat: if layout == Layout::F32 {
            KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        } else {
            KSDATAFORMAT_SUBTYPE_PCM
        },
    }
}

/// The layout of `bits` the device takes at `rate`.
fn supported(client: &IAudioClient, bits: Bits, rate: u32) -> Option<Layout> {
    bits.layouts().iter().copied().find(|layout| {
        let h = header(*layout, rate);
        // SAFETY: `h` lives through the call and its `cbSize` matches its type.
        unsafe { client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, &h.Format, None) }.is_ok()
    })
}

/// Every offered rate and size the device takes.
pub(super) fn formats(name: Option<&str>) -> Vec<(u32, Bits)> {
    let Some(client) = find(name).ok().and_then(|(d, _)| client(&d).ok()) else {
        return Vec::new();
    };
    let all = RATES.into_iter().flat_map(|r| Bits::ALL.map(|b| (r, b)));
    all.filter(|(r, b)| supported(&client, *b, *r).is_some())
        .collect()
}

/// Rate the system mixer runs the device at.
fn mixer_rate(client: &IAudioClient) -> Option<u32> {
    // SAFETY: the returned header is read before it is freed, once.
    unsafe {
        let h = client.GetMixFormat().ok()?;
        let rate = (*h).nSamplesPerSec;
        CoTaskMemFree(Some(h.cast_const().cast()));
        Some(rate)
    }
}

/// What will be opened.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Plan {
    name: String,
    pub rate: u32,
    layout: Layout,
}

impl Plan {
    /// The nearest to the wish the device can do: another size before another rate.
    pub fn new(name: Option<&str>, rate: Option<u32>, bits: Bits) -> Result<Self, String> {
        let (device, name) = find(name)?;
        let client = client(&device).map_err(|e| explain(&e))?;
        let rates = [rate, mixer_rate(&client), Some(48_000), Some(44_100)];
        for rate in rates.into_iter().flatten() {
            for bits in [bits, Bits::B24, Bits::B16, Bits::B32] {
                if let Some(layout) = supported(&client, bits, rate) {
                    return Ok(Self { name, rate, layout });
                }
            }
        }
        Err("the device takes no format in exclusive mode".into())
    }

    /// Starts the stream; `lost` is called when it breaks later.
    pub fn open(
        self,
        frames: Option<u32>,
        lease: Lease,
        lost: impl Fn(String) + Send + 'static,
    ) -> Result<(Stream, Playing), String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = bounded(1);
        let (plan, flag) = (self.clone(), Arc::clone(&stop));
        let thread = std::thread::Builder::new()
            .name("ns4-wasapi".into())
            .spawn(move || {
                if let Err(e) = plan.run(frames, lease, &flag, &ready) {
                    // Before the start the opener gets the error, afterwards the worker.
                    let text = explain(&e);
                    if ready.send(Err(text.clone())).is_err() {
                        lost(text);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let stream = Stream {
            stop,
            thread: Some(thread),
        };
        let frames = started.recv().map_err(|e| e.to_string())??;
        let playing = Playing {
            device: self.name,
            driver: Driver::Exclusive,
            rate: self.rate,
            format: self.layout.label(),
            frames: Some(frames),
        };
        Ok((stream, playing))
    }

    /// Opens the device with a buffer of about `frames`.
    fn start(&self, frames: Option<u32>) -> Result<IAudioClient, Error> {
        let (device, _) = find(Some(&self.name)).map_err(|_| Error::from_win32())?;
        let h = header(self.layout, self.rate);
        let hns = |n: u32| (i64::from(n) * HNS + i64::from(self.rate) / 2) / i64::from(self.rate);
        let init = |period: i64| {
            let client = client(&device)?;
            // SAFETY: `h` lives through the call and its `cbSize` matches its type.
            let result = unsafe {
                client.Initialize(
                    AUDCLNT_SHAREMODE_EXCLUSIVE,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    period,
                    period,
                    &h.Format,
                    None,
                )
            };
            Ok::<_, Error>((client, result))
        };
        let (mut usual, mut least) = (0, 0);
        // SAFETY: both targets outlive the call.
        unsafe { client(&device)?.GetDevicePeriod(Some(&mut usual), Some(&mut least))? };
        let period = frames.map_or(usual, |n| hns(n).max(least));
        let (mut client, mut result) = init(period)?;
        if matches!(&result, Err(e) if e.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED) {
            // The device tells the next size it can do; a new client has to ask for it.
            // SAFETY: documented use of the client after this error.
            let n = unsafe { client.GetBufferSize()? };
            drop(client);
            (client, result) = init(hns(n))?;
        }
        if matches!(&result, Err(e) if e.code() == AUDCLNT_E_INVALID_DEVICE_PERIOD) {
            (client, result) = init(usual)?;
        }
        result.map(|()| client)
    }

    /// The audio thread: set-up, then one buffer per device event until `stop`.
    fn run(
        &self,
        frames: Option<u32>,
        mut lease: Lease,
        stop: &AtomicBool,
        ready: &Sender<Result<u32, String>>,
    ) -> Result<(), Error> {
        com();
        let client = self.start(frames)?;
        // SAFETY: interfaces, event and buffer live in this function; every `GetBuffer` is paired
        // with a `ReleaseBuffer` of the same size, and `fill` writes inside that size only.
        unsafe {
            let event = Event(CreateEventW(None, false, false, PCWSTR::null())?);
            client.SetEventHandle(event.0)?;
            let n = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            render.GetBuffer(n)?;
            render.ReleaseBuffer(n, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
            client.Start()?;
            let _ = ready.send(Ok(n));
            let mut missed = 0;
            while !stop.load(Ordering::Relaxed) {
                if WaitForSingleObject(event.0, WAIT_MS) != WAIT_OBJECT_0 {
                    missed += 1;
                    if missed >= MISSES {
                        // Either the device says what is wrong here, or it hangs.
                        client.GetCurrentPadding()?;
                        return Err(Error::from_win32());
                    }
                    continue;
                }
                missed = 0;
                let data = render.GetBuffer(n)?;
                self.fill(&mut lease, data, n as usize);
                render.ReleaseBuffer(n, 0)?;
            }
            client.Stop()
        }
    }

    /// Plays `frames` frames into `data`.
    ///
    /// # Safety
    /// `data` must point to `frames` stereo frames of `self.layout`, aligned for its sample.
    unsafe fn fill(&self, lease: &mut Lease, data: *mut u8, frames: usize) {
        unsafe fn samples<'a, S>(data: *mut u8, n: usize) -> &'a mut [S] {
            std::slice::from_raw_parts_mut(data.cast(), n)
        }
        let n = frames * usize::from(CHANNELS);
        match self.layout {
            Layout::I16 | Layout::I16Plain => lease.run(samples(data, n), frame_i16),
            Layout::I24 => lease.run(samples(data, n), frame_i24),
            Layout::I24In32 => lease.run(samples(data, n), frame_i24_in_32),
            Layout::I32 => lease.run(samples(data, n), frame_i32),
            Layout::F32 => lease.run(samples(data, n), frame_f32),
        }
    }
}

/// Closes the event with the stream.
struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle was made by `CreateEventW` and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A running exclusive stream; dropping it stops the device and waits for the thread.
pub(super) struct Stream {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_describe_their_layout() {
        let h = header(Layout::I24In32, 96_000);
        let (f, valid) = (h.Format, unsafe { h.Samples.wValidBitsPerSample });
        let (bits, align, bytes) = (f.wBitsPerSample, f.nBlockAlign, f.nAvgBytesPerSec);
        assert_eq!((bits, valid, align, bytes), (32, 24, 8, 768_000));
        let (tag, extra) = (f.wFormatTag, f.cbSize);
        assert_eq!((tag, extra), (0xFFFE, 22));
        let (tag, extra) = {
            let f = header(Layout::I16Plain, 48_000).Format;
            (f.wFormatTag, f.cbSize)
        };
        assert_eq!((tag, extra), (1, 0));
    }

    #[test]
    fn an_unknown_device_has_no_formats_and_a_named_error() {
        let name = Some("No Such Device 4711");
        assert!(formats(name).is_empty());
        assert!(!Plan::new(name, None, Bits::B24)
            .expect_err("error")
            .is_empty());
    }
}
