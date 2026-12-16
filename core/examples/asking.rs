// How long a search of words takes over 300 meetings of an hour, with many lines found then none, and how long a
// question takes to be answered from their search files once its vector is made (T-158), the engines answering at
// once: what the core costs, not what the models do.
// Through the same calls as an app, and optimised as an app is:
// cargo run --release --example asking
// On an Android phone, its folder made where the system lets a program of adb write:
// cargo ndk -t arm64-v8a build --release --example asking
// adb push target/aarch64-linux-android/release/examples/asking /data/local/tmp/asking
// adb shell 'cd /data/local/tmp && TMPDIR=/data/local/tmp ./asking'
#![expect(clippy::print_stdout, clippy::disallowed_methods, reason = "a measure reads the clock and prints")]

mod common;

use std::error::Error;
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use std::{fs, thread};

use common::meetings::{Draw, MEETINGS, hour, id, timed};
use notitia::secret::Key;
use notitia::{Event, Lender, Listener, Offer, Request, Session};
use serde_json::{Value, json};

const DIMENSIONS: usize = 384;
const ENGINES: &str = r#"[{"kind":"embedding","name":"gateway-embed","remote":true},
    {"kind":"text","name":"gateway-answer","remote":true,"contextTokens":8192,"replyTokens":1024}]"#;

// The app's engines, which answer at once: a vector drawn from each text, and an answer citing the first passage.
struct Gateway;

impl Lender for Gateway {
    fn run(&self, _: &str, request: &str, _: Vec<u8>) -> String {
        let request: Value = serde_json::from_str(request).unwrap_or_default();
        let reply = match &request["texts"] {
            Value::Array(texts) => json!({"type": "embedded", "vectors": texts.iter().map(vector).collect::<Vec<_>>()}),
            _ => json!({"type": "written", "text": "Le budget est gardé [1].\nFOLLOW-UP: Et la démo ?"}),
        };
        reply.to_string()
    }
}

fn vector(text: &Value) -> Vec<f32> {
    let seed = text
        .as_str()
        .unwrap_or_default()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
    let mut draw = Draw(seed);
    (0..DIMENSIONS).map(|_| (draw.next() % 2_001) as f32 / 1_000.0 - 1.0).collect()
}

// Tells when a question is answered, or fails.
struct Screen {
    answered: Mutex<mpsc::Sender<String>>,
}

impl Listener for Screen {
    fn on_event(&self, event: &Event) {
        if let Event::Answer(_) = event {
            let answer: Value = event.json().and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
            if let Some(state @ ("answered" | "nothing" | "failed" | "unavailable")) = answer["state"].as_str() {
                let _ = self.answered.lock().map(|answered| answered.send(state.into()));
            }
        }
    }
}

fn searches(folder: &Path) -> Result<usize, Box<dyn Error>> {
    let mut count = 0;
    for file in fs::read_dir(folder)? {
        count += usize::from(file?.file_name().to_string_lossy().ends_with(".search"));
    }
    Ok(count)
}

fn search(text: &str) -> Result<Request, Box<dyn Error>> {
    let request = json!({"type": "search", "search": "s-1", "text": text});
    Ok(Request::read(&request.to_string()).ok_or("not a request")?)
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let (answered, answers) = mpsc::channel();
    let screen = Arc::new(Screen { answered: Mutex::new(answered) });
    let session = Session::open(folder.path(), Some(Key::new(&[7; 32])?), screen)?;
    let mut draw = Draw(7);
    for meeting in 0..MEETINGS {
        hour(meeting, || draw.line())?.into_iter().for_each(|change| session.apply(Request::Meetings(change)));
    }
    let asked = Instant::now();
    session.offer(Offer::read(ENGINES).ok_or("not an offer")?, Arc::new(Gateway));
    while searches(folder.path())? < MEETINGS as usize {
        thread::sleep(Duration::from_millis(50));
    }
    println!("{MEETINGS} meetings of one hour indexed after {:.1} s", asked.elapsed().as_secs_f64());

    let words = |text| -> Result<(), Box<dyn Error>> {
        session.apply(search(text)?);
        Ok(())
    };
    // What a search cannot spare without keeping the lines in memory: each meeting read from its file.
    timed("every meeting read, no word looked for", || {
        for meeting in 0..MEETINGS {
            session.meeting(&id(meeting)?)?;
        }
        Ok(())
    })?;
    timed("a search of a word found in many lines", || words("budget"))?;
    timed("a search of two words found in no line", || words("budget zèbre"))?;
    // From the question asked to its answer read: the scan of every search file, the prompt, the reading.
    timed("a question, the engines answering at once", || {
        session.apply(search("Où en est le budget ?")?);
        match answers.recv_timeout(Duration::from_secs(60))?.as_str() {
            "answered" => Ok(()),
            other => Err(format!("the question ended {other}").into()),
        }
    })?;
    Ok(())
}
