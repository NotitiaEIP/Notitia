// How long the core takes to find the words to offer above the search field, over 300 meetings of an hour (T-160):
// each meeting read and counted, as after a line retyped, then nothing changed since the count before.
// Through the same calls as an app, and optimised as an app is:
// cargo run --release --example suggesting
// On an Android phone, its folder made where the system lets a program of adb write:
// cargo ndk -t arm64-v8a build --release --example suggesting
// adb push target/aarch64-linux-android/release/examples/suggesting /data/local/tmp/suggesting
// adb shell 'cd /data/local/tmp && TMPDIR=/data/local/tmp ./suggesting'
#![expect(clippy::print_stdout, clippy::disallowed_methods, reason = "a measure reads the clock and prints")]

mod common;

use std::error::Error;
use std::sync::{Arc, Mutex};

use common::meetings::{Draw, MEETINGS, hour, id, timed};
use notitia::secret::Key;
use notitia::{Event, Listener, Request, Session};
use serde_json::{Value, json};

// Words of three syllables, 2,197 of them and none a common word: with the 24 words of asking.rs alone, the table of
// the words would be too small to measure.
const SYLLABLES: [&str; 13] = ["ba", "co", "di", "fu", "ga", "lo", "mi", "no", "pa", "ri", "so", "tu", "ve"];
// Each line says two words of its meeting's topics before those of asking.rs.
const TOPIC_WORDS: usize = 2;
// The topics of a meeting, a thousand words, move on by seven from one meeting to the next: a word comes back in some
// 140 meetings, under the three quarters past which it sorts nothing out, and an hour says some 700 words of its own.
const TOPICS: usize = 1_000;
const TOPICS_MOVE: usize = 7;

// The number of words offered last.
struct Screen(Mutex<usize>);

impl Listener for Screen {
    fn on_event(&self, event: &Event) {
        if let Event::Suggestions(_) = event {
            let told: Value = event.json().and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
            let words = told["words"].as_array().map_or(0, Vec::len);
            if let Ok(mut offered) = self.0.lock() {
                *offered = words;
            }
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let screen = Arc::new(Screen(Mutex::new(0)));
    let session = Session::open(folder.path(), Some(Key::new(&[7; 32])?), screen.clone())?;
    let syllable = |at: usize| SYLLABLES[at % SYLLABLES.len()];
    let vocabulary: Vec<String> = (0..SYLLABLES.len().pow(3))
        .map(|at| [syllable(at), syllable(at / SYLLABLES.len()), syllable(at / SYLLABLES.len().pow(2))].concat())
        .collect();
    let mut draw = Draw(7);
    for meeting in 0..MEETINGS {
        let topics = meeting as usize * TOPICS_MOVE;
        let line = || {
            let mut words: Vec<&str> = Vec::with_capacity(TOPIC_WORDS);
            for _ in 0..TOPIC_WORDS {
                words.push(&vocabulary[(topics + draw.next() as usize % TOPICS) % vocabulary.len()]);
            }
            format!("{} {}", words.join(" "), draw.line())
        };
        hour(meeting, line)?.into_iter().for_each(|change| session.apply(Request::Meetings(change)));
    }

    // What a count cannot spare: each meeting read from its file.
    timed("every meeting read, no word counted", || {
        for meeting in 0..MEETINGS {
            session.meeting(&id(meeting)?)?;
        }
        Ok(())
    })?;
    // Each time another text, so that every meeting is counted again: the first count after a launch costs as much.
    let mut retyped = 0;
    timed("suggestions after a line retyped", || {
        retyped += 1;
        let edit = json!({"type": "edit", "meeting": "recorded-0", "edit": {"type": "retypeLine", "atMs": 0, "text": format!("Ligne {retyped}.")}});
        session.apply(Request::read(&edit.to_string()).ok_or("not a request")?);
        session.apply(Request::Suggest);
        Ok(())
    })?;
    timed("suggestions, nothing changed", || {
        session.apply(Request::Suggest);
        Ok(())
    })?;
    let offered = screen.0.lock().map(|offered| *offered).map_err(|_| "the screen was poisoned")?;
    if offered == 0 {
        return Err("no word was offered".into());
    }
    println!("{offered} words offered");
    Ok(())
}
