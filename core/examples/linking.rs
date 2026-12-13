// What linking two devices costs (T-124): the first synchronisation of a hundred meetings and two hours of audio, the
// one that follows with nothing to say, the audio's rate, and how long a thousand meetings take to be told, then to be
// told again. Both devices run in this process, one thread each: every figure holds the work of the two.
// Through the same calls as an app, and optimised as an app is:
// cargo run --release --example linking
#![expect(clippy::print_stdout, clippy::disallowed_methods, reason = "a measure reads the clock and prints")]

mod common;

use std::collections::VecDeque;
use std::error::Error;
use std::fs::OpenOptions;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notitia::audio::FRAMES_PER_SECOND;
use notitia::audio::opus::PACKET_BYTES;
use notitia::library::{Event, Library, Listener};
use notitia::meeting::{Change, Edit, MeetingId};
use notitia::secret::Key;
use notitia::{Connection, Over, Session};
use serde_json::Value;
use time::macros::utc_datetime;

const MEETINGS: u32 = 100;
const MANY: u32 = 1_000;
const AUDIO_HOURS: u32 = 2;

fn id(meeting: u32) -> Result<MeetingId, Box<dyn Error>> {
    Ok(MeetingId::new(format!("recorded-{meeting}"))?)
}

fn key(byte: u8) -> Result<Key, Box<dyn Error>> {
    Ok(Key::new(&[byte; 32])?)
}

// What the app of a device is told of the devices it is linked to, last.
#[derive(Default)]
struct App(Mutex<Option<String>>);

impl notitia::Listener for App {
    fn on_event(&self, event: &notitia::Event) {
        if let Some(text) = event.json().filter(|text| text.starts_with("{\"type\":\"devices\"")) {
            *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(text);
        }
    }
}

impl App {
    fn first_key(&self) -> Option<String> {
        let told = self.0.lock().ok()?.clone()?;
        let devices: Value = serde_json::from_str(&told).ok()?;
        devices["devices"][0]["key"].as_str().map(str::to_owned)
    }
}

struct Quiet;

impl Listener for Quiet {
    fn on_event(&self, _: &Event) {}
}

// A folder of `count` meetings the device recorded, a short one each: what is measured is the linking, not the hearing.
fn recorded(folder: &Path, byte: u8, count: u32) -> Result<(), Box<dyn Error>> {
    let library = Library::open(folder, Some(key(byte)?), Arc::new(Quiet))?;
    for meeting in 0..count {
        let started_at = utc_datetime!(2026-12-01 9:00) + Duration::from_secs(60) * meeting;
        library.apply(Change::Begin { id: id(meeting)?, started_at, offset_minutes: 60 });
        library.apply(Change::Lasted { meeting: id(meeting)?, duration_ms: 60_000 });
        library
            .apply(Change::Edit { meeting: id(meeting)?, edit: Edit::Rename { title: format!("Réunion {meeting}") } });
    }
    Ok(())
}

// Each end as an app drives it from one thread: it writes what it was handed, pulls what is left, reads otherwise.
// How many bytes each wrote, and how each ended.
fn between(mut opens: Connection, mut answers: Connection) -> ([usize; 2], [Over; 2]) {
    let (mut inbox, mut more, mut began): ([VecDeque<u8>; 2], [bool; 2], [bool; 2]) = Default::default();
    let (mut wrote, mut ended) = ([0; 2], [None, None]);
    while ended.iter().any(Option::is_none) {
        for end in 0..2 {
            let gone = ended[1 - end].is_some();
            if ended[end].is_some() {
                continue;
            }
            let connection = if end == 0 { &mut opens } else { &mut answers };
            let turn = if inbox[end].is_empty() && gone {
                connection.closed()
            } else if !began[end] || more[end] {
                began[end] = true;
                connection.receive(&[])
            } else if inbox[end].is_empty() {
                continue;
            } else {
                let bytes: Vec<u8> = inbox[end].drain(..).collect();
                connection.receive(&bytes)
            };
            more[end] = turn.more;
            wrote[end] += turn.send.len();
            if !gone {
                inbox[1 - end].extend(turn.send);
            }
            ended[end] = turn.end;
        }
    }
    (wrote, ended.map(|over| over.unwrap_or(Over::Cut { opened: false, pairing: false })))
}

fn synced(over: &Over) -> bool {
    matches!(over, Over::Synced(_))
}

// What a folder holds of the meetings and their audio, to read the figures against.
fn held(folder: &Path) -> Result<(usize, usize), Box<dyn Error>> {
    let (mut meetings, mut audios) = (0, 0);
    for file in std::fs::read_dir(folder)? {
        let name = file?.file_name().to_string_lossy().into_owned();
        meetings += usize::from(name.ends_with(".notitia"));
        audios += usize::from(name.ends_with(".audio"));
    }
    Ok((meetings, audios))
}

fn seconds(time: Duration) -> f64 {
    time.as_secs_f64()
}

fn link(computer: &Arc<Session>, phone: &Arc<Session>) -> Result<([usize; 2], Duration), Box<dyn Error>> {
    let qr = computer.invite("Ordinateur", "127.0.0.1:4242").ok_or("nothing to link")?;
    let asked = Instant::now();
    let joined = phone.join(&qr, "Téléphone").ok_or("not a QR")?;
    let (wrote, ends) = between(joined, computer.answer());
    let took = asked.elapsed();
    if !ends.iter().all(synced) {
        return Err("the devices were not linked".into());
    }
    Ok((wrote, took))
}

fn again(from: &Arc<Session>, app: &App, to: &Arc<Session>) -> Result<([usize; 2], Duration), Box<dyn Error>> {
    let key = app.first_key().ok_or("no device linked")?;
    let asked = Instant::now();
    let (wrote, ends) = between(from.dial(&key).ok_or("not a key")?, to.answer());
    let took = asked.elapsed();
    if !ends.iter().all(synced) {
        return Err("the synchronisation did not end".into());
    }
    Ok((wrote, took))
}

fn main() -> Result<(), Box<dyn Error>> {
    // A hundred meetings, and two of them with an hour of audio each.
    let (computer_folder, phone_folder) = (tempfile::tempdir()?, tempfile::tempdir()?);
    recorded(computer_folder.path(), 1, MEETINGS)?;
    for hour in 0..AUDIO_HOURS {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(computer_folder.path().join(format!("recorded-{hour}.audio")))?;
        common::seal_hour(file, &key(1)?)?;
    }
    recorded(phone_folder.path(), 2, 0)?;
    let (computer_app, phone_app) = (Arc::new(App::default()), Arc::new(App::default()));
    let computer = Arc::new(Session::open(computer_folder.path(), Some(key(1)?), computer_app.clone())?);
    let phone = Arc::new(Session::open(phone_folder.path(), Some(key(2)?), phone_app.clone())?);

    let (wrote, took) = link(&computer, &phone)?;
    let audio = f64::from(AUDIO_HOURS) * 3_600.0 * (FRAMES_PER_SECOND * PACKET_BYTES) as f64;
    println!(
        "first synchronisation: {MEETINGS} meetings and {AUDIO_HOURS} h of audio, {:.2} s, {:.1} MB written, {:.1} MB/s of audio",
        seconds(took),
        wrote.iter().sum::<usize>() as f64 / 1e6,
        audio / 1e6 / seconds(took).max(f64::EPSILON)
    );
    let (meetings, audios) = held(phone_folder.path())?;
    println!("the phone holds {meetings} meetings and {audios} audios");
    let (wrote, took) = again(&phone, &phone_app, &computer)?;
    println!(
        "next one, nothing to say: {:.1} ms, {} bytes written, peak memory {}",
        seconds(took) * 1_000.0,
        wrote.iter().sum::<usize>(),
        common::peak_memory()
    );

    // A thousand meetings: the inventory of each is read from its file at each connection.
    let (many_computer, many_phone) = (tempfile::tempdir()?, tempfile::tempdir()?);
    recorded(many_computer.path(), 3, MANY)?;
    recorded(many_phone.path(), 4, 0)?;
    let (many_computer_app, many_phone_app) = (Arc::new(App::default()), Arc::new(App::default()));
    let computer = Arc::new(Session::open(many_computer.path(), Some(key(3)?), many_computer_app)?);
    let phone = Arc::new(Session::open(many_phone.path(), Some(key(4)?), many_phone_app.clone())?);
    let (_, took) = link(&computer, &phone)?;
    println!(
        "first synchronisation: {MANY} meetings, {:.2} s, the phone holds {}",
        seconds(took),
        held(many_phone.path())?.0
    );
    let rounds = (0..5).map(|_| again(&phone, &many_phone_app, &computer)).collect::<Result<Vec<_>, _>>()?;
    let best = rounds.iter().map(|(_, took)| *took).min().unwrap_or_default();
    let bytes = rounds.first().map_or(0, |(wrote, _)| wrote.iter().sum::<usize>());
    println!(
        "next one, nothing to say, the best of five: {:.1} ms (both inventories), {} kB written",
        seconds(best) * 1_000.0,
        bytes / 1_000
    );
    Ok(())
}
