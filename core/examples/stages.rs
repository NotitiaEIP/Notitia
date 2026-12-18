// What the stages of the meetings cost (T-164): the table the list carries, made as meetings are lent to a session;
// an offer that moves every stage, and the table it tells; a change of one meeting, which tells its own stage alone.
// At the scale of a user of a year, then ten times that, every meeting still owed: the most the table ever holds.
// Optimised as an app is: cargo run --release --example stages
#![expect(clippy::print_stdout, clippy::disallowed_methods, reason = "a measure reads the clock and prints")]

use std::error::Error;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notitia::meeting::{Change, Edit, Edited, Extra, Marks, Meeting, MeetingId, MinutesState};
use notitia::{Event, Lender, Listener, Offer, Request, Session, library};
use time::macros::utc_datetime;

const TIMES: usize = 30;

// The size of the last list and of the last table told, and how many tables were.
#[derive(Default)]
struct Screen {
    listed: AtomicUsize,
    table: AtomicUsize,
    tables: AtomicUsize,
    changed: Mutex<Option<usize>>,
}

impl Listener for Screen {
    fn on_event(&self, event: &Event) {
        let size = || event.json().map_or(0, |text| text.len());
        match event {
            Event::Library(library::Event::Listed { stages, .. }) => {
                let table = serde_json::to_string(stages).map_or(0, |text| text.len());
                self.listed.store(table, Ordering::Relaxed);
            }
            Event::Library(library::Event::Stages { .. }) => {
                self.table.store(size(), Ordering::Relaxed);
                self.tables.fetch_add(1, Ordering::Relaxed);
            }
            Event::Library(library::Event::Changed { .. }) => {
                *self.changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(size());
            }
            _ => {}
        }
    }
}

// Lends nothing: no sample is heard nor written, so an offer only moves the stages.
struct Silent;

impl Lender for Silent {
    fn run(&self, _: &str, _: &str, _: Vec<u8>) -> String {
        String::new()
    }
}

// Made up: half heard a third of the way, half heard whole and their minutes owed.
fn meetings(count: usize) -> Result<Vec<Meeting>, Box<dyn Error>> {
    (0..count)
        .map(|index| {
            let started_at = utc_datetime!(2026-12-18 9:00) - Duration::from_secs(index as u64 * 3 * 3_600);
            Ok(Meeting {
                id: MeetingId::new(format!("recorded-{index}"))?,
                started_at,
                offset_minutes: None,
                duration_ms: 1_800_000,
                transcribed_ms: (index % 2 == 0).then_some(600_000),
                audio_erased_at: None,
                modified_at: started_at,
                device: "phone-1".into(),
                recorded_on: None,
                marks: Marks::default(),
                title: None,
                speakers: Vec::new(),
                edited: Edited::default(),
                minutes: MinutesState::Writing,
                transcript: Vec::new(),
                extra: Extra::new(),
            })
        })
        .collect()
}

fn millis(time: Duration) -> f64 {
    time.as_secs_f64() * 1_000.0
}

fn spread(mut taken: Vec<Duration>) -> String {
    taken.sort();
    let (best, median, worst) = (taken[0], taken[taken.len() / 2], taken[taken.len() - 1]);
    format!("{:.2} ms at best, {:.2} ms at the median, {:.2} ms at worst", millis(best), millis(median), millis(worst))
}

fn measure(count: usize) -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let screen = Arc::new(Screen::default());
    let session = Session::open(folder.path(), None, screen.clone())?;
    let lent = meetings(count)?;
    let started = Instant::now();
    session.apply(Request::Meetings(Change::Lend { meetings: lent }));
    let listed = started.elapsed();
    println!(
        "{count} meetings owed: lent and listed in {:.2} ms, the table in the list {} KB",
        millis(listed),
        screen.listed.load(Ordering::Relaxed) / 1_000
    );
    let hearing = r#"[{"kind":"speech","name":"ear","remote":false,"longestMs":30000}]"#;
    let mut offers = Vec::new();
    for time in 0..TIMES {
        let offer = Offer::read(if time % 2 == 0 { hearing } else { "[]" }).ok_or("the offer is refused")?;
        let started = Instant::now();
        session.offer(offer, Arc::new(Silent));
        offers.push(started.elapsed());
    }
    println!(
        "{count} meetings owed: an offer that moves every stage told in {}; {} KB of table, {} tables told",
        spread(offers),
        screen.table.load(Ordering::Relaxed) / 1_000,
        screen.tables.load(Ordering::Relaxed)
    );
    let tables = screen.tables.load(Ordering::Relaxed);
    let mut changes = Vec::new();
    for time in 0..TIMES {
        let rename = Edit::Rename { title: format!("Point {time}") };
        let change = Change::Edit { meeting: MeetingId::new("recorded-0")?, edit: rename };
        let started = Instant::now();
        session.apply(Request::Meetings(change));
        changes.push(started.elapsed());
    }
    let changed = screen.changed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or(0);
    println!(
        "{count} meetings owed: a change told in {}, {changed} bytes with its stage; {} tables told by the changes",
        spread(changes),
        screen.tables.load(Ordering::Relaxed) - tables
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    measure(300)?;
    measure(3_000)?;
    Ok(())
}
