// The made-up meetings the measures of the search read, examples/asking.rs and examples/suggesting.rs, and how they
// time the core: the same meetings at every run.

use std::error::Error;
use std::time::{Duration, Instant};

use notitia::meeting::{Change, Extra, InvalidId, MeetingId, MinutesDraft, TranscriptLine};
use time::macros::utc_datetime;

pub const MEETINGS: u32 = 300;
// An hour of speech, a line every six seconds: some 8,000 words, a hundred passages.
pub const LINES: u64 = 600;
const TRIES: usize = 5;
pub const WORDS: [&str; 24] = [
    "on",
    "garde",
    "le",
    "budget",
    "pour",
    "la",
    "démo",
    "client",
    "serveur",
    "jeudi",
    "chiffres",
    "équipe",
    "prochain",
    "point",
    "contrat",
    "planning",
    "réunion",
    "maquette",
    "test",
    "retard",
    "livraison",
    "à",
    "jour",
    "prestataire",
];

// A sequence the same at every run, so that each measure reads the same meetings.
pub struct Draw(pub u64);

impl Draw {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    pub fn line(&mut self) -> String {
        let words = 10 + self.next() % 8;
        let mut line: Vec<&str> = (0..words).map(|_| WORDS[self.next() as usize % WORDS.len()]).collect();
        line.push("fin.");
        line.join(" ")
    }
}

pub fn id(meeting: u32) -> Result<MeetingId, InvalidId> {
    MeetingId::new(format!("recorded-{meeting}"))
}

// Heard whole and summed up, as a recording leaves it, one hour after the meeting before, each line drawn by `line`.
pub fn hour(meeting: u32, mut line: impl FnMut() -> String) -> Result<[Change; 4], InvalidId> {
    let line = |at_ms| TranscriptLine { at_ms, text: Some(line()), speaker: None, extra: Extra::new() };
    let lines = (0..LINES).map(|line_at| line_at * 6_000).map(line).collect();
    let started_at = utc_datetime!(2026-01-05 9:00) + Duration::from_secs(3_600) * meeting;
    Ok([
        Change::Begin { id: id(meeting)?, started_at, offset_minutes: 60 },
        Change::Lasted { meeting: id(meeting)?, duration_ms: 3_600_000 },
        Change::Heard { meeting: id(meeting)?, lines, from_ms: 0, until_ms: None },
        Change::Drafted {
            meeting: id(meeting)?,
            minutes: MinutesDraft::Written { summary: String::new(), decisions: Vec::new(), actions: Vec::new() },
        },
    ])
}

fn millis(time: Duration) -> f64 {
    time.as_secs_f64() * 1_000.0
}

// The best and the worst of a few tries: what the core costs, and what the system may add to it.
pub fn timed(what: &str, mut run: impl FnMut() -> Result<(), Box<dyn Error>>) -> Result<(), Box<dyn Error>> {
    let (mut best, mut worst) = (Duration::MAX, Duration::ZERO);
    for _ in 0..TRIES {
        let asked = Instant::now();
        run()?;
        let took = asked.elapsed();
        (best, worst) = (best.min(took), worst.max(took));
    }
    println!("{what:<46} {:>8.1} ms at best, {:>8.1} ms at worst of {TRIES}", millis(best), millis(worst));
    Ok(())
}
