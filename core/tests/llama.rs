// A meeting said in French, recorded with no engine of the app, heard by whisper.cpp then written by llama.cpp in the
// core: what a phone in airplane mode does. Off by default: it needs both models, which never enter the repo, and French
// speech nobody recorded for it (tests/whisper.rs says what NOTITIA_SPEECH holds).
//     NOTITIA_WHISPER_MODEL=~/models/ggml-small-q8_0.bin NOTITIA_LLAMA_MODEL=~/models/notitia-proto-…-q8_0.gguf \
//     NOTITIA_SPEECH=~/speech cargo test --release --features llama,testing --test llama -- --ignored
#![expect(clippy::disallowed_methods, clippy::print_stdout, reason = "a test that measures reads the clock and says")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use notitia::meeting::{MeetingId, MinutesState};
use notitia::{Event, Key, Lender, Listener, Offer, Request, Session};
use serde_json::{Value, json};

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

// The app lends nothing: no engine of it, the gateway least of all, is there to be asked.
struct Nothing;

impl Lender for Nothing {
    fn run(&self, _: &str, _: &str, _: Vec<u8>) -> String {
        "{\"type\":\"failed\"}".into()
    }
}

fn given(name: &str) -> PathBuf {
    PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("{name} names what this test runs with")))
}

fn ask(session: &Session, text: &str) {
    session.apply(Request::read(text).unwrap());
}

// Ten sentences, each at the level of a voice near the phone and followed by a pause the windows cut at.
fn meeting(speech: &std::path::Path) -> Vec<u8> {
    let mut pcm = Vec::new();
    for rank in 0..10 {
        let bytes = std::fs::read(speech.join(format!("{rank:03}.pcm"))).unwrap();
        let samples: Vec<i16> = bytes.as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect();
        let peak = samples.iter().map(|sample| i32::from(*sample).abs()).max().unwrap_or(1).max(1);
        let gain = 16_384.0 / f64::from(peak);
        pcm.extend(samples.iter().flat_map(|sample| ((f64::from(*sample) * gain) as i16).to_le_bytes()));
        pcm.extend(std::iter::repeat_n(0, 32_000 * 3 / 2));
    }
    pcm
}

#[test]
#[ignore = "needs two models and French speech: NOTITIA_WHISPER_MODEL, NOTITIA_LLAMA_MODEL, NOTITIA_SPEECH"]
fn a_meeting_recorded_with_no_network_comes_out_heard_and_with_its_minutes() {
    let (whisper, llama) = (given("NOTITIA_WHISPER_MODEL"), given("NOTITIA_LLAMA_MODEL"));
    let speech = given("NOTITIA_SPEECH");
    let folder = tempfile::tempdir().unwrap();
    let told = Arc::new(Told(Mutex::new(Vec::new())));
    let session = Session::open(folder.path(), Some(Key::take(vec![7; 32]).unwrap()), told.clone()).unwrap();
    let offer = json!([
        {"kind": "speech", "name": "whisper", "runtime": "whisper", "model": whisper, "build": "test"},
        {"kind": "text", "name": "notitia", "runtime": "llama", "model": llama, "build": "test"},
    ]);
    session.offer(Offer::read(&offer.to_string()).unwrap(), Arc::new(Nothing));
    let engines = told.last("engines");
    assert_eq!((&engines["speech"][0]["name"], &engines["text"][0]["name"]), (&json!("whisper"), &json!("notitia")));
    ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
    for second in meeting(&speech).chunks(32_000) {
        session.hear(0, second.to_vec());
        session.settled();
    }
    let stopped = Instant::now();
    ask(&session, "{\"type\":\"stop\"}");
    session.settled();
    let id = MeetingId::new(told.last("changed")["meeting"]["id"].as_str().unwrap()).unwrap();
    let written = session.meeting(&id).unwrap();
    assert_eq!(written.transcribed_ms, None, "heard whole");
    let MinutesState::Written { minutes } = written.minutes else { panic!("no minutes written") };
    if std::env::var_os("NOTITIA_SHOW").is_some() {
        println!("{}\n{:?}", minutes.summary, minutes.decisions);
    }
    println!("written {:.1} s after the stop", stopped.elapsed().as_secs_f64());
    assert!(!minutes.summary.is_empty());
}
