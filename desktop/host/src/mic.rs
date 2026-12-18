use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, Error, ErrorKind, FromSample, Host, Sample, SampleFormat, SizedSample, Stream, StreamConfig};

use crate::resample::Resampler;

// Why a sound cannot be heard, in the words of the recorder (`cut`): what the user can do about each differs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cut {
    Denied,
    Busy,
    Unavailable,
}

impl Cut {
    pub fn code(self) -> &'static str {
        match self {
            Cut::Denied => "denied",
            Cut::Busy => "busy",
            Cut::Unavailable => "unavailable",
        }
    }

    fn of(error: &Error) -> Self {
        match error.kind() {
            ErrorKind::PermissionDenied => Cut::Denied,
            ErrorKind::DeviceBusy => Cut::Busy,
            _ => Cut::Unavailable,
        }
    }
}

// Where the sound goes, and who is told when it stops coming, or comes back. All are called from the threads of the
// system's sound: they return at once.
pub trait Sink: Send + Sync + 'static {
    fn sound(&self, pcm: Vec<u8>);
    fn lost(&self, cut: Cut);
    // Heard again after it was lost: only what the computer plays comes back by itself (computer.rs).
    fn found(&self) {}
}

// The names of the microphones the system shows, for a choice in the settings.
pub fn names() -> Vec<String> {
    let devices = host().input_devices();
    devices.map(|devices| devices.filter_map(|device| name(&device)).collect()).unwrap_or_default()
}

// On Linux the microphones are still looked for through ALSA. The PulseAudio host that the computer's sound brings would
// list the monitors of the outputs as microphones, and rename the one the settings chose.
fn host() -> Host {
    #[cfg(target_os = "linux")]
    if let Ok(alsa) = cpal::host_from_id(cpal::HostId::Alsa) {
        return alsa;
    }
    cpal::default_host()
}

fn name(device: &Device) -> Option<String> {
    device.description().ok().map(|description| description.name().to_owned())
}

fn find(wanted: Option<&str>) -> Result<Device, Cut> {
    let host = host();
    let found = match wanted {
        Some(wanted) => {
            host.input_devices().ok().and_then(|mut all| all.find(|device| name(device).as_deref() == Some(wanted)))
        }
        None => None,
    };
    // A microphone that was unplugged since the choice was made gives way to the default one.
    found.or_else(|| host.default_input_device()).ok_or(Cut::Unavailable)
}

// A sound of the system while it is heard: the microphone, or what the computer plays. Its stream lives on a thread of
// its own, as some systems do not let one move between threads, and it is closed, with the light of the system, as
// soon as this is dropped.
pub struct Capture {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    pub fn microphone(wanted: Option<&str>, sink: Arc<dyn Sink>) -> Result<Self, Cut> {
        let wanted = wanted.map(str::to_owned);
        let open = move || microphone(&find(wanted.as_deref())?, sink);
        Self::on_thread("notitia-mic", open, |stream, stopped| {
            // Until the Capture is dropped: the sender is gone then, and recv returns.
            let _ = stopped.recv();
            drop(stream);
        })
    }

    // Both run on the thread: `open` says whether the sound could be opened, and `hold` keeps what it gave until
    // `stopped` is told.
    pub(crate) fn on_thread<T>(
        name: &str,
        open: impl FnOnce() -> Result<T, Cut> + Send + 'static,
        hold: impl FnOnce(T, Receiver<()>) + Send + 'static,
    ) -> Result<Self, Cut> {
        let (stop, stopped) = mpsc::channel::<()>();
        let (ready, told) = mpsc::channel::<Result<(), Cut>>();
        let thread = thread::Builder::new()
            .name(name.into())
            .spawn(move || match open() {
                Ok(opened) => {
                    let _ = ready.send(Ok(()));
                    hold(opened, stopped);
                }
                Err(cut) => {
                    let _ = ready.send(Err(cut));
                }
            })
            .map_err(|_| Cut::Unavailable)?;
        match told.recv() {
            Ok(Ok(())) => Ok(Self { stop: Some(stop), thread: Some(thread) }),
            Ok(Err(cut)) => {
                let _ = thread.join();
                Err(cut)
            }
            Err(_) => Err(Cut::Unavailable),
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

// What the device gives when nothing else is asked of it.
pub(crate) fn native(device: &Device) -> Result<(StreamConfig, SampleFormat), Cut> {
    let supported = device.default_input_config().map_err(|error| Cut::of(&error))?;
    Ok((supported.into(), supported.sample_format()))
}

fn microphone(device: &Device, sink: Arc<dyn Sink>) -> Result<Stream, Cut> {
    let (config, format) = native(device)?;
    stream(device, &config, format, sink)
}

// The device's sound, as the core hears it: 16 kHz, one channel.
pub(crate) fn stream(
    device: &Device,
    config: &StreamConfig,
    format: SampleFormat,
    sink: Arc<dyn Sink>,
) -> Result<Stream, Cut> {
    let resampler = Resampler::new(config.channels, config.sample_rate);
    let stream = match format {
        SampleFormat::F32 => build::<f32>(device, config, resampler, sink),
        SampleFormat::I16 => build::<i16>(device, config, resampler, sink),
        SampleFormat::I32 => build::<i32>(device, config, resampler, sink),
        SampleFormat::U16 => build::<u16>(device, config, resampler, sink),
        SampleFormat::I8 => build::<i8>(device, config, resampler, sink),
        SampleFormat::U8 => build::<u8>(device, config, resampler, sink),
        _ => Err(Cut::Unavailable),
    }?;
    stream.play().map_err(|error| Cut::of(&error))?;
    Ok(stream)
}

fn build<T>(
    device: &Device,
    config: &StreamConfig,
    mut resampler: Resampler,
    sink: Arc<dyn Sink>,
) -> Result<Stream, Cut>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let told = sink.clone();
    let mut floats: Vec<f32> = Vec::new();
    let mut bytes: Vec<u8> = Vec::new();
    device
        .build_input_stream(
            *config,
            move |read: &[T], _: &_| {
                floats.clear();
                floats.extend(read.iter().map(|sample| f32::from_sample(*sample)));
                bytes.clear();
                resampler.push(&floats, &mut bytes);
                if !bytes.is_empty() {
                    sink.sound(std::mem::take(&mut bytes));
                }
            },
            move |error: Error| {
                // A glitch in the buffer is not the end of the recording; a device that is gone, or a stream the system
                // has to rebuild, is.
                if matches!(error.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated) {
                    told.lost(Cut::Unavailable);
                }
            },
            None,
        )
        .map_err(|error| Cut::of(&error))
}
