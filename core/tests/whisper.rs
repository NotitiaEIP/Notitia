// A meeting said in French, through the core as an app records it, heard by whisper.cpp in the core. Off by default:
// it needs a model, which never enters the repo, and French speech nobody recorded for it.
//     NOTITIA_WHISPER_MODEL=~/models/ggml-small-q5_1.bin NOTITIA_SPEECH=~/speech \
//     cargo test --release --features whisper,testing --test whisper -- --ignored
// NOTITIA_SPEECH holds NNN.pcm (16 kHz mono, 16-bit little-endian) and NNN.txt (what is said, in words).
#![expect(clippy::disallowed_methods, clippy::print_stdout, reason = "a test that measures reads the clock and says")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notitia::meeting::MeetingId;
use notitia::{Event, Key, Lender, Listener, Offer, Request, Session};
use serde_json::Value;
use words::{distance, words};

#[path = "../examples/common/words.rs"]
mod words;

struct Told(Mutex<Vec<Value>>);

impl Listener for Told {
    fn on_event(&self, event: &Event) {
        self.0.lock().unwrap().push(serde_json::from_str(&event.json().unwrap()).unwrap());
    }
}

impl Told {
    fn last(&self, kind: &str) -> Value {
        self.0.lock().unwrap().iter().rev().find(|event| event["type"] == kind).cloned().unwrap()
    }
}

// The app lends nothing: the core hears with its own model.
struct Nothing;

impl Lender for Nothing {
    fn run(&self, _: &str, _: &str, _: Vec<u8>) -> String {
        "{\"type\":\"failed\"}".into()
    }
}

fn given(name: &str) -> PathBuf {
    PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name} names what this test hears with")))
}

fn ask(session: &Session, text: &str) {
    session.apply(Request::read(text).unwrap());
}

fn offer(session: &Session, model: &std::path::Path) {
    let offer = serde_json::json!([{"kind": "speech", "name": "whisper", "runtime": "whisper", "model": model, "build": "test"}]);
    session.offer(Offer::read(&offer.to_string()).unwrap(), Arc::new(Nothing));
}

// Each sentence, then a pause long enough for the windows to cut there. Each is brought to the level of a voice near
// the phone, peaks at half of full scale: a corpus read into many microphones holds voices so quiet that the windows of
// the core take them for silence (RMS 300, ADR 0011), which this test does not measure.
fn meeting(speech: &std::path::Path, sentences: usize) -> (Vec<u8>, Vec<String>) {
    let (mut pcm, mut said) = (Vec::new(), Vec::new());
    for rank in 0..sentences {
        let bytes = std::fs::read(speech.join(format!("{rank:03}.pcm"))).unwrap();
        let samples: Vec<i16> = bytes.as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect();
        let peak = samples.iter().map(|sample| i32::from(*sample).abs()).max().unwrap_or(1).max(1);
        let gain = 16_384.0 / f64::from(peak);
        pcm.extend(samples.iter().flat_map(|sample| ((f64::from(*sample) * gain) as i16).to_le_bytes()));
        pcm.extend(std::iter::repeat_n(0, 32_000 * 3 / 2));
        said.extend(words(&std::fs::read_to_string(speech.join(format!("{rank:03}.txt"))).unwrap()));
    }
    (pcm, said)
}

#[test]
#[ignore = "needs a model and French speech: NOTITIA_WHISPER_MODEL, NOTITIA_SPEECH"]
fn a_meeting_said_in_french_is_heard_by_whisper_in_the_core_as_it_is_said() {
    let (model, speech) = (given("NOTITIA_WHISPER_MODEL"), given("NOTITIA_SPEECH"));
    let folder = tempfile::tempdir().unwrap();
    let told = Arc::new(Told(Mutex::new(Vec::new())));
    let session = Session::open(folder.path(), Some(Key::take(vec![7; 32]).unwrap()), told.clone()).unwrap();
    offer(&session, &model);
    assert_eq!(told.last("engines")["speech"][0]["name"], "whisper", "{}", told.last("engines"));
    let (pcm, said) = meeting(&speech, 10);
    let started = Instant::now();
    ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
    // A second at a time, as a microphone gives it, heard as it comes.
    for second in pcm.chunks(32_000) {
        session.hear(0, second.to_vec());
        session.settled();
    }
    ask(&session, "{\"type\":\"stop\"}");
    session.settled();
    let id = MeetingId::new(told.last("changed")["meeting"]["id"].as_str().unwrap()).unwrap();
    let heard = session.meeting(&id).unwrap();
    assert_eq!(heard.transcribed_ms, None, "heard whole");
    let text: Vec<String> = heard.transcript.iter().filter_map(|line| line.text.as_deref()).flat_map(words).collect();
    if std::env::var_os("NOTITIA_SHOW").is_some() {
        heard.transcript.iter().for_each(|line| println!("{:>6} {:?}", line.at_ms, line.text));
        println!("said: {}", said.join(" "));
    }
    let errors = distance(&said, &text) as f64 / said.len() as f64;
    println!("{} words said, {:.1} % wrong, {:.1} s", said.len(), errors * 100.0, started.elapsed().as_secs_f64());
    assert!(errors < 0.25, "{:.1} % of the words wrong", errors * 100.0);
}

#[test]
#[ignore = "needs a model and French speech: NOTITIA_WHISPER_MODEL, NOTITIA_SPEECH"]
fn a_meeting_deleted_while_whisper_hears_it_goes_at_once_and_whisper_lets_go_at_its_next_step() {
    let (model, speech) = (given("NOTITIA_WHISPER_MODEL"), given("NOTITIA_SPEECH"));
    let folder = tempfile::tempdir().unwrap();
    let told = Arc::new(Told(Mutex::new(Vec::new())));
    let session = Session::open(folder.path(), Some(Key::take(vec![7; 32]).unwrap()), told.clone()).unwrap();
    // Recorded with no engine to hear it, then a model offered: the pipeline takes it up at once.
    ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
    for second in meeting(&speech, 6).0.chunks(32_000) {
        session.hear(0, second.to_vec());
        session.settled();
    }
    ask(&session, "{\"type\":\"stop\"}");
    session.settled();
    let id = told.last("changed")["meeting"]["id"].as_str().unwrap().to_owned();
    offer(&session, &model);
    // In the middle of the loading or of the first window.
    std::thread::sleep(Duration::from_millis(400));
    let deleting = Instant::now();
    ask(&session, &format!("{{\"type\":\"delete\",\"meetings\":[\"{id}\"]}}"));
    let deleted = deleting.elapsed();
    let files = std::fs::read_dir(folder.path()).unwrap().filter_map(|entry| entry.ok());
    assert_eq!(files.filter(|entry| entry.file_name().to_string_lossy().starts_with(&id)).count(), 0);
    session.settled();
    // whisper.cpp reads its stop between two steps of its work only: up to an encoder's pass (docs/adr/0019-whisper.md).
    println!("deleted in {} ms, let go in {} ms", deleted.as_millis(), deleting.elapsed().as_millis());
    assert!(deleted < Duration::from_millis(200), "{deleted:?}");
}
