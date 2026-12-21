// What the connection asks of two or more devices, which every test of it shares: real sessions, each with its folder, its
// key and its hour, joined by a socket made of memory that the app side of each end reads and writes from one thread, as
// a phone or a computer does.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tempfile::TempDir;
use time::UtcDateTime;
use time::macros::utc_datetime;

use super::{Connection, MOST_BUFFERED, MOST_SENT, Over, Stage, Turn};
use crate::audio::opus::Packet;
use crate::library::Clock;
use crate::library::link::{Inventory, Name};
use crate::library::testing;
use crate::meeting::testing::{heard, id};
use crate::meeting::{Change, Meeting, MeetingId};
use crate::session::{Event, Listener, Request, Session};

pub(super) const START: UtcDateTime = utc_datetime!(2026-12-02 10:00);

// The events as the app reads them.
#[derive(Default)]
pub(super) struct Told(Mutex<Vec<String>>);

impl Listener for Told {
    fn on_event(&self, event: &Event) {
        self.0.lock().unwrap().extend(event.json());
    }
}

impl Told {
    // Every event of a kind, in order, as the app read them.
    pub fn all(&self, kind: &str) -> Vec<serde_json::Value> {
        let told = self.0.lock().unwrap();
        let events = told.iter().map(|text| serde_json::from_str::<serde_json::Value>(text).unwrap());
        events.filter(|event| event["type"] == kind).collect()
    }

    // The kinds of every event, in the order the app read them.
    pub fn kinds(&self) -> Vec<String> {
        let told = self.0.lock().unwrap();
        told.iter().map(|text| serde_json::from_str::<serde_json::Value>(text).unwrap()["type"].to_string()).collect()
    }

    pub fn last(&self, kind: &str) -> Option<serde_json::Value> {
        self.all(kind).pop()
    }

    pub fn count(&self, kind: &str) -> usize {
        self.all(kind).len()
    }
}

// A device of the user: a session on a folder of its own.
pub(super) struct Peer {
    pub folder: TempDir,
    pub session: Arc<Session>,
    pub hour: Arc<Mutex<UtcDateTime>>,
    pub told: Arc<Told>,
    key: u8,
}

impl Peer {
    // Its folder prepared before it opens: its meetings, and the audio sealed of those it recorded.
    pub fn new(key: u8, hour: UtcDateTime, meetings: &[Meeting], audio: &[(&MeetingId, u64, usize)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        testing::write(folder.path(), key, &Self::called(key), meetings);
        for (meeting, seconds, tracks) in audio {
            testing::record(folder.path(), key, meeting, *seconds, *tracks);
        }
        Self::open(folder, key, Arc::new(Mutex::new(hour)))
    }

    // As `new`, with files another app left in the folder, which this one cannot read.
    pub fn with_files(key: u8, meetings: &[Meeting], files: &[(&str, &[u8])]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        testing::write(folder.path(), key, &Self::called(key), meetings);
        for (name, bytes) in files {
            std::fs::write(folder.path().join(name), bytes).unwrap();
        }
        Self::open(folder, key, Arc::new(Mutex::new(START)))
    }

    pub fn called(key: u8) -> String {
        format!("device-{key}")
    }

    fn open(folder: TempDir, key: u8, hour: Arc<Mutex<UtcDateTime>>) -> Self {
        let told = Arc::new(Told::default());
        let read = hour.clone();
        let clock: Clock = Box::new(move || *read.lock().unwrap());
        let session = Session::open_at(folder.path(), crate::secret::testing::key(key), told.clone(), clock).unwrap();
        Self { folder, session: Arc::new(session), hour, told, key }
    }

    // Killed, then opened again on its folder: every connection it had is dropped by the caller first.
    pub fn relaunched(self) -> Self {
        let Self { folder, session, hour, key, .. } = self;
        let session = Arc::into_inner(session).expect("no connection holds the session");
        drop(session);
        Self::open(folder, key, hour)
    }

    // The audio past what the user keeps goes: asked, as an app would.
    pub fn tidy(&self) {
        self.session.apply(Request::Meetings(Change::Tidy));
    }

    // The device records on: its audio is there when the next connection reads the folder.
    pub fn record(&self, meeting: &MeetingId, seconds: u64, tracks: usize) {
        testing::record(self.folder.path(), self.key, meeting, seconds, tracks);
    }

    // The meetings this device holds, as it offers them.
    pub fn meetings(&self) -> Vec<MeetingId> {
        let names = self.session.library().inventory(None, usize::MAX).documents;
        names.into_keys().filter_map(|name| if let Name::Meeting(id) = name { Some(id) } else { None }).collect()
    }

    // Whether a part of an audio is left in its folder.
    pub fn folder_has_part(&self) -> bool {
        let files = std::fs::read_dir(self.folder.path()).unwrap();
        files.filter_map(Result::ok).any(|file| file.file_name().to_string_lossy().ends_with(".audio.part"))
    }

    // Whether this device, by its clock, keeps no audio of the meeting any longer.
    pub fn is_aged(&self, meeting: &Meeting) -> bool {
        crate::meeting::aged(meeting, *self.hour.lock().unwrap())
    }

    pub fn path(&self, file: &str) -> std::path::PathBuf {
        self.folder.path().join(file)
    }

    pub fn inventory(&self) -> Inventory {
        self.session.library().inventory(self.session.holding().as_ref(), usize::MAX)
    }

    // The microphone gives `ms` of sound to the recorder, a second at a time so that its queue never fills.
    pub fn hears(&self, ms: u64) {
        let sound = crate::recorder::testing::sound(ms, 5_000.0, 440.0);
        for second in sound.chunks(crate::audio::SAMPLE_RATE * 2) {
            self.session.hear(0, second.to_vec());
            self.session.settled();
        }
    }

    pub fn has_audio(&self, meeting: &str) -> bool {
        self.path(&format!("{meeting}.audio")).exists()
    }

    pub fn has_part(&self, meeting: &str) -> bool {
        self.path(&format!("{meeting}.audio.part")).exists()
    }

    // Every second of the audio of a meeting, as the file holds it.
    pub fn audio(&self, meeting: &str, tracks: u8) -> Vec<Vec<Packet>> {
        let seconds = self
            .session
            .library()
            .lend(&id(meeting), None)
            .map_or(0, |audio| audio.frames.div_ceil(crate::audio::FRAMES_PER_SECOND as u64));
        self.session.library().window(&id(meeting), tracks, 0, seconds).unwrap()
    }
}

// One end of a socket, driven as an app drives it from a single thread: it writes what it was handed, asks for what is
// left to send before it reads, and reads when there is nothing left.
pub(super) struct Side {
    pub connection: Connection,
    inbox: VecDeque<u8>,
    pub more: bool,
    began: bool,
    pub over: Option<Over>,
    pub calls: usize,
}

impl Side {
    fn new(connection: Connection) -> Self {
        Self { connection, inbox: VecDeque::new(), more: false, began: false, over: None, calls: 0 }
    }
}

// A socket between two ends, and the largest turn either handed back.
pub(super) struct Duo {
    pub sides: [Side; 2],
    pub largest: usize,
    // What each end handed to its socket, in all.
    pub sent: [usize; 2],
    // The most a connection kept in memory, waiting for its socket, after any of its calls.
    pub buffered: usize,
}

impl Duo {
    pub fn new(opens: Connection, answers: Connection) -> Self {
        Self { sides: [Side::new(opens), Side::new(answers)], largest: 0, sent: [0; 2], buffered: 0 }
    }

    // Whether an end has something to do: begin, send what is left, read what came, or find the socket closed.
    pub fn can_act(&self, end: usize) -> bool {
        let (side, other) = (&self.sides[end], &self.sides[1 - end]);
        side.over.is_none() && (!side.began || side.more || !side.inbox.is_empty() || other.over.is_some())
    }

    // One call of the connection of an end, handed at most `most` of the bytes that waited for it: what its app does
    // next, which is never to read a socket that has nothing and is not closed.
    pub fn act(&mut self, end: usize, most: usize) {
        assert!(self.can_act(end), "the app of end {end} waits on its socket");
        let gone = self.sides[1 - end].over.is_some();
        let side = &mut self.sides[end];
        // A socket whose other end is gone fails the next write, and reads what it still holds before it ends.
        let turn = if gone && side.inbox.is_empty() {
            side.connection.closed()
        } else if !side.began || side.more {
            side.began = true;
            side.connection.receive(&[])
        } else {
            let bytes: Vec<u8> = side.inbox.drain(..most.min(side.inbox.len())).collect();
            side.connection.receive(&bytes)
        };
        self.took(end, turn);
    }

    fn took(&mut self, end: usize, turn: Turn) {
        self.largest = self.largest.max(turn.send.len());
        self.sent[end] += turn.send.len();
        if let Stage::Exchange { wire, .. } = &self.sides[end].connection.stage {
            self.buffered = self.buffered.max(wire.outgoing.waiting());
        }
        let side = &mut self.sides[end];
        side.calls += 1;
        side.more = turn.more;
        assert!(turn.end.is_none() || !turn.more, "a connection over has nothing more to send");
        side.over = turn.end.or(side.over.take());
        // What an end that closed does not read is lost with its socket.
        if self.sides[1 - end].over.is_none() {
            self.sides[1 - end].inbox.extend(turn.send);
        }
    }

    // The socket of an end goes: the connection is told, and the other end reads what it was sent, then finds it closed.
    pub fn cut(&mut self, end: usize) {
        if self.sides[end].over.is_none() {
            let turn = self.sides[end].connection.closed();
            self.took(end, turn);
        }
    }

    pub fn is_over(&self) -> bool {
        self.sides.iter().all(|side| side.over.is_some())
    }

    // Each end that can act does so once. A connection that waits for the other with nothing on its way is a fault.
    pub fn step(&mut self) {
        let acting: Vec<usize> = (0..2).filter(|end| self.can_act(*end)).collect();
        assert!(!acting.is_empty(), "both ends wait with nothing on the way");
        acting.into_iter().for_each(|end| self.act(end, usize::MAX));
    }

    pub fn run(&mut self) {
        while !self.is_over() {
            self.step();
        }
    }

    pub fn ended(&self) -> [&Over; 2] {
        [self.sides[0].over.as_ref().unwrap(), self.sides[1].over.as_ref().unwrap()]
    }
}

// Two devices that never met: `opener` scans the QR `shower` shows, and both are linked, the connection going on to
// synchronise them.
pub(super) fn pair(opener: &Peer, shower: &Peer) -> Duo {
    let text = shower.session.invite("Ordinateur", "127.0.0.1:4242").unwrap();
    let mut duo = Duo::new(opener.session.join(&text, "Téléphone").unwrap(), shower.session.answer());
    duo.run();
    duo
}

// A connection from a linked device to another it knows by its key.
pub(super) fn connect(opener: &Peer, answerer: &Peer) -> Duo {
    let key = linked_key(opener, answerer);
    let mut duo = Duo::new(opener.session.dial(&key).unwrap(), answerer.session.answer());
    duo.run();
    duo
}

// The key of `other` as `of` knows it, from the event that lists the devices.
pub(super) fn linked_key(of: &Peer, other: &Peer) -> String {
    known_key(of, other).expect("the devices are linked")
}

// None while `of` has not heard of `other` yet.
pub(super) fn known_key(of: &Peer, other: &Peer) -> Option<String> {
    let told = of.told.last("devices")?;
    let device = Peer::called(other.key);
    let linked = told["devices"].as_array()?.iter().find(|linked| linked["device"] == device)?;
    linked["key"].as_str().map(str::to_owned)
}

// A meeting a device recorded, heard whole and written up: the pipeline of its device has nothing to do with it.
pub(super) fn recorded(meeting: &str, by: u8) -> Meeting {
    Meeting { recorded_on: Some(Peer::called(by)), ..heard(meeting) }
}

// Two to five devices, each with its folder, its key and its hour, that the user changes and that connect at random,
// their sockets cut and delivered at random, until they are left alone: what is then the same everywhere is what the
// protocol promises (ADR 0020, rule 35). A seed gives the same run, so that a failure comes back as it was.
mod simulation {
    use serde_json::json;
    use time::Duration;

    use super::*;
    use crate::library::Choice;
    use crate::library::link::Audio;
    use crate::meeting::{Edit, KeepAudio};
    use crate::testing::{Draw, cases};

    const STEPS: usize = 80;
    // More calls than any connection of these meetings needs: one that takes more is stuck, or runs without end.
    const MOST_CALLS: usize = 5_000;
    const HOURS: [UtcDateTime; 3] = [START, utc_datetime!(2026-12-05 10:00), utc_datetime!(1970-01-01 0:00)];

    struct Live {
        opener: usize,
        answerer: usize,
        duo: Duo,
    }

    struct World {
        peers: Vec<Peer>,
        live: Vec<Live>,
        draw: Draw,
    }

    impl World {
        // Each device recorded one or two meetings and kept their audio; the devices are linked along a chain.
        fn new(mut draw: Draw) -> Self {
            let devices = 2 + draw.below(4);
            Self::of(devices, draw)
        }

        fn of(devices: usize, mut draw: Draw) -> Self {
            let peers: Vec<Peer> = (0..devices)
                .map(|at| {
                    let key = at as u8 + 1;
                    let names: Vec<String> =
                        (0..1 + draw.below(2)).map(|rank| format!("recorded-{key}{rank}")).collect();
                    let meetings: Vec<Meeting> = names.iter().map(|name| recorded(name, key)).collect();
                    let ids: Vec<MeetingId> = names.iter().map(|name| id(name)).collect();
                    let audio: Vec<(&MeetingId, u64, usize)> =
                        ids.iter().map(|id| (id, 1 + draw.below(3) as u64, 1 + draw.below(2))).collect();
                    Peer::new(key, HOURS[draw.below(HOURS.len())], &meetings, &audio)
                })
                .collect();
            let world = Self { peers, live: Vec::new(), draw };
            for at in 1..world.peers.len() {
                pair(&world.peers[at], &world.peers[at - 1]);
            }
            world
        }

        fn some(&mut self, bound: usize) -> usize {
            self.draw.below(bound)
        }

        fn meeting_of(&mut self, device: usize) -> Option<MeetingId> {
            let ids = self.peers[device].meetings();
            (!ids.is_empty()).then(|| ids[self.draw.below(ids.len())].clone())
        }

        fn rename(&mut self, device: usize) {
            if let Some(meeting) = self.meeting_of(device) {
                let edit = Edit::Rename { title: format!("Titre {}", self.draw.next() % 1_000) };
                self.peers[device].session.apply(Request::Meetings(Change::Edit { meeting, edit }));
            }
        }

        fn delete(&mut self, device: usize) {
            if let Some(meeting) = self.meeting_of(device) {
                self.peers[device].session.apply(Request::Meetings(Change::Delete { meetings: vec![meeting] }));
            }
        }

        // Filed, trashed or retyped as a user does: a folder that is gone or a trash a device never empties included.
        fn organise(&mut self, device: usize) {
            let Some(meeting) = self.meeting_of(device) else { return };
            let folder = ["Clients", "RH"][self.some(2)];
            let organise = |change: serde_json::Value| Request::Organise(serde_json::from_value(change).unwrap());
            let request = match self.some(7) {
                0 => organise(json!({"type": "pin", "meeting": meeting, "on": self.some(2) == 0})),
                1 => {
                    let tag = ["RH", "Budget"][self.some(2)];
                    organise(json!({"type": "tags", "meeting": meeting, "tags": [tag]}))
                }
                2 => organise(json!({"type": "trash", "meetings": [meeting]})),
                3 => organise(json!({"type": "restore", "meetings": [meeting]})),
                4 => organise(json!({"type": "createFolder", "name": folder})),
                5 => {
                    let filing = self.peers[device].told.last("organisation").unwrap();
                    let Some(folder) = filing["folders"].as_array().unwrap().first().map(|shelf| shelf["id"].clone())
                    else {
                        return;
                    };
                    match self.some(3) {
                        0 => organise(json!({"type": "deleteFolder", "folder": folder})),
                        _ => organise(json!({"type": "moveToFolder", "meeting": meeting, "folder": folder})),
                    }
                }
                _ => {
                    let text = [None, Some("Bonjour")][self.some(2)].map(str::to_owned);
                    let edit = Edit::RetypeLine { at_ms: 0, text };
                    Request::Meetings(Change::Edit { meeting, edit })
                }
            };
            self.peers[device].session.apply(request);
        }

        fn step(&mut self) {
            let device = self.some(self.peers.len());
            match self.some(13) {
                0 => self.rename(device),
                1 => self.delete(device),
                12 => self.organise(device),
                2 => {
                    let keep = [KeepAudio::UntilHeard, KeepAudio::Day, KeepAudio::Week, KeepAudio::Month];
                    let choice = Choice { keep_audio: Some(keep[self.some(keep.len())]) };
                    self.peers[device].session.apply(Request::Settings(choice));
                }
                3 => self.peers[device].tidy(),
                4 => *self.peers[device].hour.lock().unwrap() += Duration::days(31),
                5 => self.relaunch(device),
                6 | 7 => self.connect(device),
                8..=10 => self.deliver(),
                _ => self.cut(),
            }
            self.check_alive();
        }

        // Its connections are dropped first: the other end reads what was sent, then finds its socket closed.
        fn relaunch(&mut self, device: usize) {
            let (mine, others): (Vec<Live>, Vec<Live>) =
                self.live.drain(..).partition(|live| live.opener == device || live.answerer == device);
            self.live = others;
            for mut live in mine {
                live.duo.cut(0);
                live.duo.cut(1);
            }
            let peer = self.peers.remove(device);
            self.peers.insert(device, peer.relaunched());
        }

        fn connect(&mut self, opener: usize) {
            let answerer = self.some(self.peers.len());
            let between = self.live.iter().filter(|live| (live.opener, live.answerer) == (opener, answerer)).count();
            let key = known_key(&self.peers[opener], &self.peers[answerer]);
            if opener == answerer || self.live.len() >= 3 || between >= 2 {
                return;
            }
            let Some(connection) = key.and_then(|key| self.peers[opener].session.dial(&key)) else { return };
            let duo = Duo::new(connection, self.peers[answerer].session.answer());
            self.live.push(Live { opener, answerer, duo });
        }

        fn deliver(&mut self) {
            if self.live.is_empty() {
                return;
            }
            let (at, end) = (self.some(self.live.len()), self.some(2));
            let most = if self.some(4) == 0 { usize::MAX } else { 1 + self.some(4_096) };
            let duo = &mut self.live[at].duo;
            if duo.can_act(end) {
                duo.act(end, most);
            }
        }

        fn cut(&mut self) {
            if self.live.is_empty() {
                return;
            }
            let (at, end) = (self.some(self.live.len()), self.some(2));
            self.live[at].duo.cut(end);
        }

        // A connection over is let go; one that cannot move is a fault, and so is one that never ends.
        fn check_alive(&mut self) {
            for live in &self.live {
                let duo = &live.duo;
                assert!(duo.largest <= MOST_SENT, "a turn of {} bytes", duo.largest);
                assert!(duo.buffered <= MOST_BUFFERED, "{} bytes kept in memory", duo.buffered);
                assert!(duo.sides.iter().all(|side| side.calls < MOST_CALLS), "a connection that never ends");
                assert!(duo.is_over() || (0..2).any(|end| duo.can_act(end)), "both ends wait with nothing on the way");
            }
            self.live.retain(|live| !live.duo.is_over());
        }

        // Left alone: what is on its way is delivered, or cut, and each device does what it owes.
        fn settle(&mut self) {
            for live in &mut self.live {
                live.duo.cut(0);
                live.duo.cut(1);
            }
            self.live.clear();
            self.peers.iter().for_each(|peer| peer.session.settled());
        }

        // A connection from one device to the other, run to its end, if the first knows the other: both ends are synced.
        fn sync(&self, opener: usize, answerer: usize) -> bool {
            let Some(key) = known_key(&self.peers[opener], &self.peers[answerer]) else { return false };
            let connection = self.peers[opener].session.dial(&key).unwrap();
            let mut duo = Duo::new(connection, self.peers[answerer].session.answer());
            duo.run();
            assert!(duo.ended().iter().all(|over| matches!(over, Over::Synced(_))), "{opener} to {answerer}");
            true
        }

        // Every pair that knows each other connects, round after round.
        fn rounds(&mut self, count: usize) {
            for _ in 0..count {
                for opener in 0..self.peers.len() {
                    for answerer in 0..self.peers.len() {
                        self.sync(opener, answerer);
                    }
                }
            }
        }

        // Two devices that know each other hold the same meetings and traces after one connection, and the same documents
        // after a second: what a receipt causes, the mark of an audio gone or the lines a shorter choice closes, is
        // learned by the other at the next (ADR 0020, rule 28).
        fn one_pass(&mut self) {
            let (opener, answerer) = (self.some(self.peers.len()), self.some(self.peers.len()));
            // Only devices that each know the other: one that does not says `unknown`, and learns it at the next round.
            if known_key(&self.peers[answerer], &self.peers[opener]).is_none() {
                return;
            }
            for pass in 1..=2 {
                if !self.sync(opener, answerer) {
                    return;
                }
                let (mine, theirs) =
                    (self.peers[opener].inventory().documents, self.peers[answerer].inventory().documents);
                assert_eq!(
                    mine.keys().collect::<Vec<_>>(),
                    theirs.keys().collect::<Vec<_>>(),
                    "pass {pass}, the same names"
                );
                if pass == 2 {
                    assert_eq!(mine, theirs, "two passes, the same documents");
                }
            }
        }

        // The recorder marks its audio erased when the user's choice says, which the others learn in a round more.
        fn converge(&mut self) {
            self.rounds(3);
            self.peers.iter().for_each(Peer::tidy);
            self.rounds(2);
        }

        // What the protocol promises once the devices are left alone.
        fn check(&self) {
            let first = &self.peers[0];
            for peer in &self.peers {
                assert_eq!(peer.inventory().documents, first.inventory().documents, "the same documents everywhere");
                assert!(!peer.folder_has_part(), "no part is left");
            }
            for meeting in first.meetings() {
                self.check_audio(&meeting);
            }
        }

        fn check_audio(&self, meeting: &MeetingId) {
            let docs: Vec<Meeting> = self.peers.iter().map(|peer| peer.session.meeting(meeting).unwrap()).collect();
            let erased = docs[0].audio_erased_at.is_some();
            let name = meeting.as_str();
            if erased {
                assert!(self.peers.iter().all(|peer| !peer.has_audio(name)), "an erased audio is back: {name}");
            }
            // Whole wherever it is, and then the same packets: a copy is as old as the clock of its device says.
            let held: Vec<(&Peer, Audio)> = self
                .peers
                .iter()
                .filter_map(|peer| Some((peer, peer.inventory().audio.get(meeting).copied()?)))
                .collect();
            for (peer, audio) in &held {
                let (reference, _) = &held[0];
                assert_eq!(
                    peer.audio(name, audio.tracks),
                    reference.audio(name, audio.tracks),
                    "the audio of {name} is not the same everywhere"
                );
            }
            let aged = self.peers.iter().any(|peer| peer.is_aged(&docs[0]));
            if !erased && !aged {
                assert_eq!(held.len(), self.peers.len(), "an audio of less than 30 days is on every device: {name}");
            }
        }
    }

    // Two devices that were equal, then renamed, filed and deleted meetings each on its own, hold the same documents after one
    // connection, whichever opens: a deletion met by a copy included (ADR 0020, rule 28).
    fn edited_apart(seed: u64) {
        let mut world = World::of(2, Draw(seed));
        for _ in 0..1 + world.some(8) {
            let device = world.some(2);
            match world.some(4) {
                0 => world.delete(device),
                1 => world.organise(device),
                _ => world.rename(device),
            }
        }
        let opener = world.some(2);
        assert!(world.sync(opener, 1 - opener));
        world.settle();
        assert_eq!(world.peers[0].inventory(), world.peers[1].inventory());
    }

    #[test]
    fn after_edits_on_both_sides_one_connection_makes_two_devices_equal() {
        for case in 0..cases(100) {
            let seed = case as u64;
            if std::panic::catch_unwind(|| edited_apart(seed)).is_err() {
                panic!("seed {seed}: the same edits come back with it");
            }
        }
    }

    fn run(seed: u64) {
        let mut world = World::new(Draw(seed));
        for _ in 0..STEPS {
            world.step();
        }
        world.settle();
        world.one_pass();
        world.converge();
        world.check();
        // The same after every device is launched again.
        let before: Vec<_> = world.peers.iter().map(Peer::inventory).collect();
        for device in 0..world.peers.len() {
            world.relaunch(device);
        }
        let after: Vec<_> = world.peers.iter().map(Peer::inventory).collect();
        assert_eq!(before, after, "the same after a relaunch");
    }

    #[test]
    fn two_to_five_devices_left_alone_after_any_history_hold_the_same() {
        for case in 0..cases(100) {
            let seed = case as u64;
            if std::panic::catch_unwind(|| run(seed)).is_err() {
                panic!("seed {seed}: the same history comes back with it");
            }
        }
    }
}
