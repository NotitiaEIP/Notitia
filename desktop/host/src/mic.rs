use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, Error, ErrorKind, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};

use crate::resample::Resampler;

// Why a microphone cannot be heard, in the words of the recorder (`cut`): what the user can do about each differs.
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

// Where the sound goes, and who is told when the microphone stops giving it. Both are called from the audio thread:
// they return at once.
pub trait Sink: Send + Sync + 'static {
    fn sound(&self, pcm: Vec<u8>);
    fn lost(&self, cut: Cut);
}

// The names of the microphones the system shows, for a choice in the settings.
pub fn names() -> Vec<String> {
    let devices = cpal::default_host().input_devices();
    devices.map(|devices| devices.filter_map(|device| name(&device)).collect()).unwrap_or_default()
}

fn name(device: &Device) -> Option<String> {
    device.description().ok().map(|description| description.name().to_owned())
}

fn find(wanted: Option<&str>) -> Result<Device, Cut> {
    let host = cpal::default_host();
    let found = match wanted {
        Some(wanted) => {
            host.input_devices().ok().and_then(|mut all| all.find(|device| name(device).as_deref() == Some(wanted)))
        }
        None => None,
    };
    // A microphone that was unplugged since the choice was made gives way to the default one.
    found.or_else(|| host.default_input_device()).ok_or(Cut::Unavailable)
}

// The microphone while it is heard. The stream lives on a thread of its own, as some systems do not let one move
// between threads, and it is closed, with the light of the system, as soon as this is dropped.
pub struct Mic {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Mic {
    pub fn open(wanted: Option<&str>, sink: Arc<dyn Sink>) -> Result<Self, Cut> {
        let wanted = wanted.map(str::to_owned);
        let (stop, stopped) = mpsc::channel::<()>();
        let (ready, told) = mpsc::channel::<Result<(), Cut>>();
        let thread = thread::Builder::new()
            .name("notitia-mic".into())
            .spawn(move || match stream(wanted.as_deref(), sink) {
                Ok(stream) => {
                    let _ = ready.send(Ok(()));
                    // Until the Mic is dropped: the sender is gone then, and recv returns.
                    let _ = stopped.recv();
                    drop(stream);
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

impl Drop for Mic {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn stream(wanted: Option<&str>, sink: Arc<dyn Sink>) -> Result<Stream, Cut> {
    let device = find(wanted)?;
    let supported = device.default_input_config().map_err(|error| Cut::of(&error))?;
    let config: StreamConfig = supported.into();
    let resampler = Resampler::new(config.channels, config.sample_rate);
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &config, resampler, sink),
        SampleFormat::I16 => build::<i16>(&device, &config, resampler, sink),
        SampleFormat::I32 => build::<i32>(&device, &config, resampler, sink),
        SampleFormat::U16 => build::<u16>(&device, &config, resampler, sink),
        SampleFormat::I8 => build::<i8>(&device, &config, resampler, sink),
        SampleFormat::U8 => build::<u8>(&device, &config, resampler, sink),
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
