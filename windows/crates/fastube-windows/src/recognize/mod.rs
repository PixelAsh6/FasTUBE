//! Audio capture for song recognition, Windows-native through cpal's
//! WASAPI backend: a loopback stream off the selected playback device
//! (building an input stream on a render endpoint makes WASAPI hand out
//! the device's own output mix), or the selected microphone. The chosen
//! device names come from the settings store; a blank or vanished name
//! falls back to the system default. Samples land mono in a shared
//! buffer the UI meters live; a one-shot channel reports the capture's
//! end. The window length and the early-stop flag belong to the run
//! (`Capture::stop`), the chip click sets them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fastube_core::recognize::pcm;

pub mod meter;

/// How often the capture thread looks at the stop flag.
const TICK: Duration = Duration::from_millis(50);

/// Which side of the system to listen to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// What the chosen output device plays: WASAPI loopback. The value
    /// is the settings-stored device name (blank = default).
    Loopback { device: String },
    /// The chosen input device.
    Mic { device: String },
}

impl Source {
    /// True for the loopback side (the app pauses its own playback for
    /// loopback windows only).
    pub fn is_loopback(&self) -> bool {
        matches!(self, Self::Loopback { .. })
    }

    /// The icon the listening strip shows: headphones or microphone.
    pub fn icon(&self) -> crate::icons::Icon {
        match self {
            Self::Loopback { .. } => crate::icons::Icon::Headphones,
            Self::Mic { .. } => crate::icons::Icon::Mic,
        }
    }
}

/// Everything one run shares between the capture thread and the UI:
/// the early-stop flag, and the live mono audio behind a mutex.
#[derive(Clone, Debug, Default)]
pub struct Capture {
    pub stop: Arc<AtomicBool>,
    audio: Arc<Mutex<Captured>>,
}

#[derive(Debug, Default)]
struct Captured {
    rate: u32,
    samples: Vec<f32>,
}

impl Capture {
    pub fn new() -> Self {
        Self::default()
    }

    /// The samples heard since `from` (an owned copy; the UI keeps its
    /// own read position), with the device rate. `None` until the
    /// device reported a rate.
    pub fn since(&self, from: usize) -> Option<Snapshot> {
        let audio = self.audio.lock().ok()?;
        let rate = audio.rate;
        if rate == 0 {
            return None;
        }
        Some(Snapshot {
            rate,
            samples: audio.samples[from.min(audio.samples.len())..].to_vec(),
        })
    }

    /// Whether the device gave us anything at all. WASAPI hands out no
    /// frames at all while a loopback device is silent, so an empty
    /// buffer on the loopback side means nothing played.
    pub fn silent(&self) -> bool {
        self.audio.lock().map(|a| a.samples.is_empty()).unwrap_or(true)
    }
}

/// A slice of the capture, as owned data.
pub struct Snapshot {
    pub rate: u32,
    pub samples: Vec<f32>,
}

/// Device names for the settings page pickers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Devices {
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
    pub default_output: Option<String>,
    pub default_input: Option<String>,
}

/// Enumerates WASAPI devices (a few milliseconds; the settings page
/// caches the answer).
pub fn list_devices() -> Devices {
    use cpal::traits::HostTrait;
    let host = cpal::default_host();
    let names = |iter: Result<impl Iterator<Item = cpal::Device>, _>| -> Vec<String> {
        iter.into_iter().flatten().filter_map(|d| d.name().ok()).collect()
    };
    Devices {
        outputs: names(host.output_devices()),
        inputs: names(host.input_devices()),
        default_output: host.default_output_device().and_then(|d| d.name().ok()),
        default_input: host.default_input_device().and_then(|d| d.name().ok()),
    }
}

/// Records until the window elapsed or `stop` was set, on the caller's
/// thread (usually via [`spawn`]). Returns the device error text when
/// the device could not be opened; a device dying mid-window logs and
/// ends the wait like a stop, leaving whatever it captured.
pub fn record(source: &Source, window: Duration, capture: &Capture) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    let host = cpal::default_host();
    let (device, loopback) = match source {
        Source::Loopback { device } => (open_output(&host, device), true),
        Source::Mic { device } => (open_input(&host, device), false),
    };
    let device = device?;
    // A loopback stream feeds off the render side's mix format; a mic
    // stream feeds off the input side's own.
    let config = if loopback {
        device.default_output_config()
    } else {
        device.default_input_config()
    }
    .map_err(|e| format!("device format: {e}"))?;
    let rate = config.sample_rate().0;
    let channels = usize::from(config.channels());
    if let Ok(mut audio) = capture.audio.lock() {
        audio.rate = rate;
    }

    let cfg = config.config();
    // The audio callback funnels chunks into the shared buffer with a
    // generous ceiling (two minutes at the device rate, far past any
    // window the app records).
    let audio = capture.audio.clone();
    let push = move |samples: Vec<f32>| {
        if let Ok(mut held) = audio.lock()
            && held.samples.len() < rate as usize * 120
        {
            held.samples.extend(samples);
        }
    };
    // A stream error is a log line, not a panic path: the window still
    // ends, and whatever got captured before the error is identifiable.
    let on_error = |e: cpal::StreamError| tracing::warn!("recognize capture: {e}");
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            &cfg,
            move |data: &[f32], _| push(pcm::mixdown_f32(data, channels)),
            on_error,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            &cfg,
            move |data: &[i16], _| push(pcm::mixdown_i16(data, channels)),
            on_error,
            None,
        ),
        cpal::SampleFormat::I32 => device.build_input_stream(
            &cfg,
            move |data: &[i32], _| push(pcm::mixdown_i32(data, channels)),
            on_error,
            None,
        ),
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|e| format!("capture stream: {e}"))?;
    stream.play().map_err(|e| format!("capture start: {e}"))?;

    let deadline = Instant::now() + window;
    while !capture.stop.load(Ordering::Relaxed) && Instant::now() < deadline {
        std::thread::sleep(TICK);
    }
    // Releasing the device before the fingerprint runs keeps the driver
    // happy; the captured audio survives in the shared buffer.
    drop(stream);
    Ok(())
}

/// Spawns `record` on its own thread and hands back the one-shot
/// receiver for its outcome.
pub fn spawn(source: Source, window: Duration, capture: &Capture) -> Receiver<Result<(), String>> {
    let (tx, rx) = channel();
    let capture = capture.clone();
    std::thread::Builder::new()
        .name("recognize".into())
        .spawn(move || {
            let _ = tx.send(record(&source, window, &capture));
        })
        .expect("spawn the recognition capture thread");
    rx
}

fn open_output(host: &cpal::Host, wanted: &str) -> Result<cpal::Device, String> {
    use cpal::traits::HostTrait;
    let mut default = host.default_output_device();
    if !wanted.is_empty() {
        if let Ok(devices) = host.output_devices() {
            for d in devices {
                if d.name().ok().as_deref() == Some(wanted) {
                    return Ok(d);
                }
            }
        }
        tracing::warn!("recognize: output device {wanted:?} vanished, using the default");
    }
    default.take().ok_or_else(|| "no output device".to_owned())
}

fn open_input(host: &cpal::Host, wanted: &str) -> Result<cpal::Device, String> {
    use cpal::traits::HostTrait;
    let mut default = host.default_input_device();
    if !wanted.is_empty() {
        if let Ok(devices) = host.input_devices() {
            for d in devices {
                if d.name().ok().as_deref() == Some(wanted) {
                    return Ok(d);
                }
            }
        }
        tracing::warn!("recognize: input device {wanted:?} vanished, using the default");
    }
    default.take().ok_or_else(|| "no input device".to_owned())
}
