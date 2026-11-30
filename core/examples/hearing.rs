// What Whisper costs heard by whisper.cpp in the core (T-83). On a folder of sentences, NNN.pcm (16 kHz on one channel,
// 16-bit little-endian) and NNN.txt (what is said, in words): the words it gets wrong, and how long it takes. With
// --hour, an hour of them heard by the session as an app's recording, then taken up at its middle after a close.
// No model nor speech is in the repo (docs/adr/0019-whisper.md says where they come from). Optimised as an app is:
//     cargo run --release --features whisper --example hearing -- <model> <folder> [--hour]
#![expect(clippy::print_stdout, clippy::disallowed_methods, reason = "a measure reads the clock and prints")]

mod common;

use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::words::{distance, words};
use notitia::audio::{FRAME_SAMPLES, Frame, SAMPLE_RATE};
use notitia::engine::compiled::SpeechRuntime;
use notitia::engine::whisper::Whisper;
use notitia::engine::{Hint, Stop};
use notitia::library::{self, Library};
use notitia::meeting::{Change, MeetingId};
use notitia::secret::Key;
use notitia::{Event, Lender, Listener, Offer, Session};
use time::macros::utc_datetime;

// A sentence said near the phone: the corpus is brought to it, as its voices were read into many microphones.
const PEAK: f64 = 16_384.0;
const PAUSE_MS: usize = 1_500;
const HOUR_SAMPLES: usize = 3_600 * SAMPLE_RATE;

struct Sentence {
    sound: Vec<i16>,
    said: Vec<String>,
}

fn sentences(folder: &Path) -> Result<Vec<Sentence>, Box<dyn Error>> {
    let mut names: Vec<PathBuf> = std::fs::read_dir(folder)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pcm"))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path)?;
            let sound: Vec<i16> = bytes.as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect();
            let said = words(&std::fs::read_to_string(path.with_extension("txt"))?);
            Ok(Sentence { sound, said })
        })
        .collect()
}

fn levelled(sound: &[i16]) -> Vec<i16> {
    let peak = sound.iter().map(|sample| i32::from(*sample).abs()).max().unwrap_or(1).max(1);
    sound.iter().map(|sample| (f64::from(*sample) * PEAK / f64::from(peak)) as i16).collect()
}

// Each sentence alone, as a window of the core is sent: the rate of the model, and its pace.
fn each(model: &Path, sentences: &[Sentence]) -> Result<(), Box<dyn Error>> {
    let stop = Stop::default();
    let loading = Instant::now();
    let mut whisper = Whisper.load(model, &stop).map_err(|load| format!("the model does not load: {load:?}"))?;
    let loaded = loading.elapsed();
    let (mut errors, mut said, mut heard_ms, mut taken) = (0, 0, 0, Duration::ZERO);
    for sentence in sentences {
        let hearing = Instant::now();
        let hint = Hint { language: "fr", previous: "" };
        let heard = whisper.transcribe(&sentence.sound, &hint, &stop).map_err(|error| format!("{error:?}"))?;
        taken += hearing.elapsed();
        let text: Vec<String> = heard.iter().flat_map(|segment| words(&segment.text)).collect();
        errors += distance(&sentence.said, &text);
        said += sentence.said.len();
        heard_ms += sentence.sound.len() * 1_000 / SAMPLE_RATE;
    }
    println!(
        "{} sentences, {:.1} min: {:.1} % of {said} words wrong, {:.3} s of work a second said",
        sentences.len(),
        heard_ms as f64 / 60_000.0,
        errors as f64 * 100.0 / said as f64,
        taken.as_secs_f64() * 1_000.0 / heard_ms as f64
    );
    println!("loaded in {} ms, peak memory {}", loaded.as_millis(), common::peak_memory());
    Ok(())
}

struct Silent;

impl library::Listener for Silent {
    fn on_event(&self, _: &library::Event) {}
}

// How far the meeting is heard, each time it changes: None once it is whole.
struct Heard(Mutex<Sender<Option<u64>>>);

impl Listener for Heard {
    fn on_event(&self, event: &Event) {
        if let Event::Library(library::Event::Changed { meeting, .. }) = event {
            let _ = self.0.lock().map(|sent| sent.send(meeting.transcribed_ms));
        }
    }
}

// The app lends nothing: the core hears with its own model.
struct Nothing;

impl Lender for Nothing {
    fn run(&self, _: &str, _: &str, _: Vec<u8>) -> String {
        "{\"type\":\"failed\"}".into()
    }
}

fn key() -> Result<Key, Box<dyn Error>> {
    Ok(Key::new(&[7; 32])?)
}

// The sentences one after the other, a pause after each, until an hour: recorded whole, as a killed app leaves it.
fn recorded(folder: &Path, meeting: &MeetingId, sentences: &[Sentence]) -> Result<Vec<String>, Box<dyn Error>> {
    let library = Library::open(folder, Some(key()?), Arc::new(Silent))?;
    library.apply(Change::Begin {
        id: meeting.clone(),
        started_at: utc_datetime!(2026-11-28 9:00),
        offset_minutes: 60,
    });
    let (mut sound, mut said) = (Vec::with_capacity(HOUR_SAMPLES), Vec::new());
    for sentence in sentences.iter().cycle() {
        if sound.len() >= HOUR_SAMPLES {
            break;
        }
        sound.extend(levelled(&sentence.sound));
        sound.extend(std::iter::repeat_n(0, PAUSE_MS * SAMPLE_RATE / 1_000));
        said.extend(sentence.said.iter().cloned());
    }
    let mut writer = library.record(meeting, 1)?;
    for frame in sound.as_chunks::<FRAME_SAMPLES>().0 {
        let frame: Frame = *frame;
        writer.write(&[frame])?;
    }
    writer.finish()?;
    Ok(said)
}

// The session, and how far the meeting is heard each time it changes.
type Opened = (Session, Receiver<Option<u64>>);

fn open(folder: &Path, model: &Path) -> Result<Opened, Box<dyn Error>> {
    let (sent, heard) = mpsc::channel();
    let session = Session::open(folder, Some(key()?), Arc::new(Heard(Mutex::new(sent))))?;
    let offer = serde_json::json!([{"kind": "speech", "name": "whisper", "runtime": "whisper", "model": model, "build": "test"}]);
    session.offer(Offer::read(&offer.to_string()).ok_or("the offer is refused")?, Arc::new(Nothing));
    Ok((session, heard))
}

// The time each window took, until the meeting is whole or `windows` were heard.
fn hear(heard: &Receiver<Option<u64>>, windows: usize) -> Vec<Duration> {
    let (mut taken, mut last) = (Vec::new(), Instant::now());
    while taken.len() < windows {
        match heard.recv() {
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
        taken.push(last.elapsed());
        last = Instant::now();
    }
    taken
}

fn hour(model: &Path, sentences: &[Sentence]) -> Result<(), Box<dyn Error>> {
    let meeting = MeetingId::new("recorded-1")?;
    let folder = tempfile::tempdir()?;
    let said = recorded(folder.path(), &meeting, sentences)?;
    let started = Instant::now();
    let (session, heard) = open(folder.path(), model)?;
    let taken = hear(&heard, usize::MAX);
    let whole = started.elapsed();
    let transcript = session.meeting(&meeting)?.transcript;
    let text: Vec<String> = transcript.iter().filter_map(|line| line.text.as_deref()).flat_map(words).collect();
    drop(session);
    let windows = taken.len();
    let slowest = taken.iter().max().copied().unwrap_or_default();
    println!(
        "an hour heard in {:.1} min: {windows} windows, {:.2} s each on average, the slowest {:.2} s",
        whole.as_secs_f64() / 60.0,
        whole.as_secs_f64() / windows as f64,
        slowest.as_secs_f64()
    );
    println!(
        "{:.1} % of {} words wrong, peak memory {}",
        distance(&said, &text) as f64 * 100.0 / said.len() as f64,
        said.len(),
        common::peak_memory()
    );

    let folder = tempfile::tempdir()?;
    recorded(folder.path(), &meeting, sentences)?;
    let (session, heard) = open(folder.path(), model)?;
    hear(&heard, windows / 2);
    let closing = Instant::now();
    drop(session);
    let closed = closing.elapsed();
    let launched = Instant::now();
    let (_session, heard) = open(folder.path(), model)?;
    hear(&heard, 1);
    println!(
        "closed in {:.2} s at window {}, the next window heard {:.2} s after the launch, the model read again",
        closed.as_secs_f64(),
        windows / 2,
        launched.elapsed().as_secs_f64()
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1);
    let usage = "hearing <model> <folder of sentences> [--hour]";
    let model = std::fs::canonicalize(arguments.next().ok_or(usage)?)?;
    let sentences = sentences(Path::new(&arguments.next().ok_or(usage)?))?;
    if Whisper::supported().is_none() {
        return Err("this processor lacks the instructions whisper.cpp is compiled with".into());
    }
    match arguments.next().as_deref() {
        Some("--hour") => hour(&model, &sentences),
        _ => each(&model, &sentences),
    }
}
