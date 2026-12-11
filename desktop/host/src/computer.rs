// What the computer plays, the voices of a call among it: the second track of a recording on a computer, beside the
// microphone (docs/adr/0021-son-de-l-ordinateur.md). No bot joins the call: the sound is read on its way to the
// speakers.

use std::sync::Arc;

use crate::mic::{Capture, Cut, Sink};

impl Capture {
    // Refused when no sound server answers, or when it plays to no output.
    #[cfg(target_os = "linux")]
    pub fn computer(sink: Arc<dyn Sink>) -> Result<Self, Cut> {
        Self::on_thread("notitia-computer", move || linux::Followed::open(sink), linux::Followed::hold)
    }

    // Windows reads its output in loopback, which US-72 (#160) brings: until then, a recording there has the
    // microphone alone.
    #[cfg(not(target_os = "linux"))]
    pub fn computer(_: Arc<dyn Sink>) -> Result<Self, Cut> {
        Err(Cut::Unavailable)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::time::Duration;

    use cpal::traits::{DeviceTrait, HostTrait};
    use cpal::{BufferSize, DeviceId, Host, HostId, SampleFormat, Stream};

    use crate::mic::{self, Cut, Sink};

    // The core keeps the call within 100 ms of the microphone as long as each read is 40 ms at most
    // (docs/adr/0006-enregistreur.md, point 11). A sound server left to choose sends two seconds at a time.
    const READ_MS: u32 = 20;
    // A headset plugged in mid-call becomes the output, and the call plays there: the output is looked at this often.
    const LOOKED_AT_EVERY: Duration = Duration::from_secs(1);

    // The monitor of the output the system plays to, followed when it plays elsewhere.
    pub struct Followed {
        host: Host,
        sink: Arc<Watched>,
        // The output whose monitor is read.
        output: Option<DeviceId>,
        stream: Option<Stream>,
        // What the recording was told last.
        heard: bool,
    }

    impl Followed {
        pub fn open(sink: Arc<dyn Sink>) -> Result<Self, Cut> {
            let host = cpal::host_from_id(HostId::PulseAudio).map_err(|_| Cut::Unavailable)?;
            let output = playing_to(&host).ok_or(Cut::Unavailable)?;
            let sink = Arc::new(Watched { sink, broken: AtomicBool::new(false) });
            let stream = listen(&host, &output, sink.clone())?;
            Ok(Self { host, sink, output: Some(output), stream: Some(stream), heard: true })
        }

        // Until the capture is dropped, which ends the wait.
        pub fn hold(mut self, stopped: Receiver<()>) {
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(LOOKED_AT_EVERY) {
                self.look();
            }
        }

        fn look(&mut self) {
            let broken = self.sink.broken.swap(false, Ordering::AcqRel);
            let output = playing_to(&self.host);
            if !broken && self.stream.is_some() && output == self.output {
                return;
            }
            // A server that loses an output moves the streams that read it elsewhere, the microphone included: the
            // stream before never outlives the look.
            self.stream = None;
            self.stream = output.as_ref().and_then(|output| listen(&self.host, output, self.sink.clone()).ok());
            self.output = output;
            // An output changed or a stream rebuilt within the second is not told: the recording only hears a gap.
            let heard = self.stream.is_some();
            if heard != self.heard {
                self.heard = heard;
                if heard { self.sink.sink.found() } else { self.sink.sink.lost(Cut::Unavailable) }
            }
        }
    }

    // Between a stream and the recording: a stream that fails is only marked, and the next look opens another.
    struct Watched {
        sink: Arc<dyn Sink>,
        broken: AtomicBool,
    }

    impl Sink for Watched {
        fn sound(&self, pcm: Vec<u8>) {
            self.sink.sound(pcm);
        }

        fn lost(&self, _: Cut) {
            self.broken.store(true, Ordering::Release);
        }
    }

    fn playing_to(host: &Host) -> Option<DeviceId> {
        host.default_output_device()?.id().ok()
    }

    // PulseAudio and PipeWire name the monitor of an output after it. Read as floats, which the server converts any
    // output to: some give 24-bit samples, which the microphone's formats leave out.
    fn listen(host: &Host, output: &DeviceId, sink: Arc<Watched>) -> Result<Stream, Cut> {
        let monitor = DeviceId::new(HostId::PulseAudio, format!("{}.monitor", output.id()));
        let device = host.device_by_id(&monitor).ok_or(Cut::Unavailable)?;
        let (mut config, _) = mic::native(&device)?;
        config.buffer_size = BufferSize::Fixed(config.sample_rate * READ_MS / 1_000);
        mic::stream(&device, &config, SampleFormat::F32, sink)
    }

    #[cfg(test)]
    mod tests {
        use std::sync::Mutex;
        use std::thread;

        use super::*;
        use crate::mic::Capture;

        #[derive(Default)]
        struct Reads(Mutex<Vec<usize>>);

        impl Sink for Reads {
            fn sound(&self, pcm: Vec<u8>) {
                self.0.lock().unwrap().push(pcm.len());
            }

            fn lost(&self, _: Cut) {}
        }

        // cargo test -p notitia-desktop-host -- --ignored computer, while the computer plays something: a video, music.
        #[test]
        #[ignore = "needs a sound server, and the computer playing"]
        fn what_the_computer_plays_is_read_in_reads_of_40_ms_at_most() {
            let reads = Arc::new(Reads::default());
            let capture = Capture::computer(reads.clone()).expect("no sound server answers, or it plays to no output");
            thread::sleep(Duration::from_secs(3));
            drop(capture);
            let reads = reads.0.lock().unwrap();
            assert!(!reads.is_empty(), "nothing was heard: is the computer playing?");
            // 40 ms at 16 kHz, two bytes a sample.
            assert!(reads.iter().all(|bytes| *bytes <= 1_280), "{reads:?}");
            assert!(reads.iter().sum::<usize>() >= 2 * 32_000, "{} bytes in 3 s", reads.iter().sum::<usize>());
        }
    }
}
