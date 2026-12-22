use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::Connection;
use crate::actions::{Ask, Board};
use crate::audio::{self, AudioError};
use crate::engine::compiled::Runtimes;
use crate::engine::lent::{Lender, Offer};
use crate::engine::{Catalogue, Engines};
use crate::library::link::{Document, Received};
use crate::library::{self, Address, Choice, Library, LibraryError, Organise, OrganiseError, Origin, Shown};
use crate::meeting::{Change, Meeting, MeetingId};
use crate::opening::{Opening, Scanned};
use crate::pipeline::Pipeline;
use crate::pipeline::guard::Cause;
use crate::recorder::{Command, Recorder, State};
use crate::search::{Answer, Answering, Found, Kind, Question, SearchId, Searched, Suggestions};
use crate::secret::Key;
use crate::secret::code::{Code, Cost};
use crate::secret::noise::PublicKey;
use crate::stage::Able;

// The core as a whole: what the bridge of the phones and the computer's app call, the same functions for both.

// A player asks for passages: a minute at most per call, so no call holds an hour of sound in memory.
pub const SOUND_MS: u64 = 60_000;

// What an app asks, of the recorder, of the meetings, or of the choices of the user.
#[cfg_attr(test, derive(Debug, PartialEq))]
pub enum Request {
    Recorder(Command),
    Meetings(Change),
    Settings(Choice),
    // The actions as a day makes them: answered by an event, and nothing else changes.
    Board(Ask),
    // How the app's previous process ended, said once at launch, before the engines are offered.
    Exited(Cause),
    // The user forgets a linked device: for good, on every device after the next synchronisation.
    ForgetDevice(PublicKey),
    // The user read the conflicts of a meeting, on this device only: the ones the app showed, so that one noted since
    // stays unread, or all of them when it names none.
    DismissConflicts(MeetingId, Option<Vec<Shown>>),
    // The user opened a meeting that came from elsewhere: it is no longer told as unopened, on this device only.
    Opened(MeetingId),
    // The app reached a linked device at this address, by a connection that ended synced: kept on this device only,
    // for the next time it dials (docs/adr/0020-lien-entre-appareils.md, rule 37).
    Reached(PublicKey, Address),
    // How the user files the meetings (rule 39). An app that needs to know a refusal calls Session::organise.
    Organise(Organise),
    // The user turns the automatic sync with a linked device off, or on again: on this device only (rule 41).
    SyncByHand(PublicKey, bool),
    // The user erases the audio of a meeting now, whatever the days they keep it: its lines and minutes stay.
    EraseAudio(MeetingId),
    // What the user typed in the search, in place of the search before: words are found at once, a question answered
    // step by step (docs/adr/0023-recherche.md). Told as events that name the search.
    Search(SearchId, Searched),
    // The search shown is left: nothing more is told of its question.
    StopSearch,
    // The words to offer above the search field, told as an event: the user's own, those that come back the most.
    Suggest,
}

// The settings, the board and how the app last ended, read apart from the commands and the changes:
// {"type":"settings"} and the choices beside it, {"type":"board"} and the day, {"type":"exited"} and its cause.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Asked {
    Settings(Choice),
    Board(Ask),
    Exited { cause: Cause },
    ForgetDevice { key: PublicKey },
    // Without the conflicts shown, all of them.
    DismissConflicts { meeting: MeetingId, conflicts: Option<Vec<Shown>> },
    Opened { meeting: MeetingId },
    Reached { key: PublicKey, address: Address },
    Organise { change: Organise },
    SyncByHand { key: PublicKey, on: bool },
    EraseAudio { meeting: MeetingId },
    Search { search: SearchId, text: Searched },
    StopSearch,
    Suggest,
}

impl Request {
    // A command, a change, then the settings and the board: no kind of one has the name of a kind of another. None
    // for a text that is none of them, a fault of the app and never of its user.
    pub fn read(text: &str) -> Option<Self> {
        let command = serde_json::from_str(text).map(Request::Recorder);
        let change = || serde_json::from_str(text).map(Request::Meetings);
        let asked = || {
            serde_json::from_str(text).map(|asked| match asked {
                Asked::Settings(choice) => Request::Settings(choice),
                Asked::Board(ask) => Request::Board(ask),
                Asked::Exited { cause } => Request::Exited(cause),
                Asked::ForgetDevice { key } => Request::ForgetDevice(key),
                Asked::DismissConflicts { meeting, conflicts } => Request::DismissConflicts(meeting, conflicts),
                Asked::Opened { meeting } => Request::Opened(meeting),
                Asked::Reached { key, address } => Request::Reached(key, address),
                Asked::Organise { change } => Request::Organise(change),
                Asked::SyncByHand { key, on } => Request::SyncByHand(key, on),
                Asked::EraseAudio { meeting } => Request::EraseAudio(meeting),
                Asked::Search { search, text } => Request::Search(search, text),
                Asked::StopSearch => Request::StopSearch,
                Asked::Suggest => Request::Suggest,
            })
        };
        command.or_else(|_| change()).or_else(|_| asked()).ok()
    }
}

// Crosses the bridge as text, written here as it stands: tests/fixtures/bridge/events.json, recorder.json, board.json,
// devices.json and search.json hold one of each kind, which every app reads in its own tests.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event<'a> {
    Recorder(&'a State),
    // Each kind, the chosen engine first: once the meetings are listed, and again at each offer.
    Engines(&'a Catalogue),
    // The board of the day an app asked for, told to the one who asked.
    Board(&'a Board),
    // The lines a search of words found.
    Found(&'a Found),
    // Where a question is, at each step.
    Answer(&'a Answer),
    // The words to offer, told to the one who asked.
    Suggestions(&'a Suggestions),
    // Already tagged with its own kind.
    #[serde(untagged)]
    Library(&'a library::Event),
}

impl Event<'_> {
    // The text an app receives, written here so that no app writes it on its own. None as for Meeting::json: an
    // event may carry a meeting.
    pub fn json(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }
}

// Called on the thread that asked for a change, on the recorder's or on the pipeline's. It may read a meeting back,
// it must not ask for anything, which would wait for itself.
pub trait Listener: Send + Sync {
    fn on_event(&self, event: &Event);
}

struct Relay(Arc<dyn Listener>);

impl library::Listener for Relay {
    fn on_event(&self, event: &library::Event) {
        self.0.on_event(&Event::Library(event));
    }
}

pub struct Session {
    // First, so dropped first: its thread ends, its engine call stopped, before anything it uses goes.
    pipeline: Pipeline,
    recorder: Recorder,
    library: Arc<Library>,
    // A call already under way keeps the engines it started with, and anyone may read them from any thread.
    engines: Arc<Engines>,
    // Set by the app's first offer. Before it, the catalogue is the core's alone and says nothing yet of what this
    // device can do: the stages it would move are left under way (src/stage.rs).
    offered: Arc<AtomicBool>,
    listener: Arc<dyn Listener>,
}

impl Session {
    // Without a key no audio is written: a recording then fails at once.
    pub fn open(
        directory: impl Into<PathBuf>,
        key: Option<Key>,
        listener: Arc<dyn Listener>,
    ) -> Result<Self, LibraryError> {
        let library = Library::open(directory, key, Arc::new(Relay(listener.clone())))?;
        Self::around(library, listener, Runtimes::built_in())
    }

    // The days a test lives through, in a few lines.
    #[cfg(test)]
    pub(crate) fn open_at(
        directory: &std::path::Path,
        key: Key,
        listener: Arc<dyn Listener>,
        clock: library::Clock,
    ) -> Result<Self, LibraryError> {
        Self::open_with(directory, key, listener, clock, Runtimes::default())
    }

    // With the models of the core a test runs.
    #[cfg(test)]
    fn open_with(
        directory: &std::path::Path,
        key: Key,
        listener: Arc<dyn Listener>,
        clock: library::Clock,
        runtimes: Runtimes,
    ) -> Result<Self, LibraryError> {
        let library = Library::open_at(directory.into(), Some(key), Arc::new(Relay(listener.clone())), clock)?;
        Self::around(library, listener, runtimes)
    }

    fn around(library: Library, listener: Arc<dyn Listener>, runtimes: Runtimes) -> Result<Self, LibraryError> {
        let library = Arc::new(library);
        let offered = Arc::new(AtomicBool::new(false));
        let (told, staged, known) = (listener.clone(), library.clone(), offered.clone());
        // The stages first: a listener that panics on the engines leaves them true.
        let engines = Arc::new(Engines::new(runtimes, move |catalogue| {
            if known.load(Ordering::Acquire) {
                staged.able(Able::of(catalogue));
            }
            told.on_event(&Event::Engines(catalogue));
        }));
        // A system that cannot give a thread cannot keep a meeting either.
        let answers = listener.clone();
        let tell = move |answer: &Answer| answers.on_event(&Event::Answer(answer));
        let pipeline = Pipeline::spawn(library.clone(), engines.clone(), tell).map_err(|_| LibraryError::Unreadable)?;
        let (waker, told) = (pipeline.waker(), listener.clone());
        let tell = move |state: &State| {
            waker.recorded(state);
            told.on_event(&Event::Recorder(state));
        };
        let recorder = Recorder::spawn(library.clone(), tell).map_err(|_| LibraryError::Unreadable)?;
        engines.retell();
        Ok(Self { pipeline, recorder, library, engines, offered, listener })
    }

    // The QR to show for a device to link to this one, as `name`, which will connect to `address`: where this device
    // listens, which the app says and uses. None when nothing can be linked now.
    pub fn invite(&self, name: &str, address: &str) -> Option<String> {
        Opening::invite(&self.library, name, address)
    }

    // Where to connect, from the text of a QR: None for a text that is none.
    pub fn scanned(text: &str) -> Option<String> {
        Scanned::read(text).map(|scanned| scanned.address().to_owned())
    }

    // To a device that is linked, by its key: None for a text that is no key. A key that is not known, or forgotten, is
    // told by the first turn of the connection.
    pub fn dial(self: &Arc<Self>, key: &str) -> Option<Connection> {
        Some(Connection::dial(self, PublicKey::parse(key)?))
    }

    // To the device of the QR just scanned, as `name`: None for a text that is no QR.
    pub fn join(self: &Arc<Self>, text: &str, name: &str) -> Option<Connection> {
        Some(Connection::join(self, &Scanned::read(text)?, name))
    }

    // For a device that connects: the connection that listens, which says nothing until it is spoken to.
    pub fn answer(self: &Arc<Self>) -> Connection {
        Connection::answer(self)
    }

    // A code to seal a file of meetings with, as the app shows it, for the user to give the reader another way
    // (docs/adr/0020-lien-entre-appareils.md, rule 40). None when the system gives no randomness.
    pub fn draw_code() -> Option<String> {
        Code::draw().ok().map(|code| code.shown())
    }

    // The file of a meeting, sealed under `code`: a connection whose bytes the app writes to a file, as it would to a
    // socket. None for a text that is no code, or no identifier of a meeting.
    pub fn export_file(self: &Arc<Self>, meeting: &str, code: &str) -> Option<Connection> {
        let meeting = MeetingId::new(meeting).ok()?;
        Some(Connection::export(self, vec![meeting], Code::read(code)?, Cost::DRAWN))
    }

    // A file to read, which `code` opens: the app hands the connection its bytes, as a socket's. None for a text that is
    // no code.
    pub fn import_file(self: &Arc<Self>, code: &str) -> Option<Connection> {
        Some(Connection::import(self, Code::read(code)?))
    }

    // The meetings, for what the link reads of them and writes to them.
    pub(crate) fn library(&self) -> &Arc<Library> {
        &self.library
    }

    // The meeting being recorded, whose audio and document are not the link's until it stops.
    pub(crate) fn holding(&self) -> Option<MeetingId> {
        self.recorder.holding()
    }

    // The engines of the app and the models it hands the core, in place of those it offered before.
    pub fn offer(&self, offer: Offer, lender: Arc<dyn Lender>) {
        self.offered.store(true, Ordering::Release);
        // Before the app is told: a listener that panics does not keep the pipeline from the engines.
        self.engines.offer(offer, &lender, || self.pipeline.offered());
    }

    // The engines as they are now: they stay as they are for whoever holds them.
    pub fn engines(&self) -> Arc<Catalogue> {
        self.engines.current()
    }

    // Says nothing back: what changed comes as events.
    pub fn apply(&self, request: Request) {
        match request {
            Request::Recorder(command) => self.recorder.apply(command),
            Request::Meetings(Change::Delete { meetings }) => self.delete(meetings),
            // What has been thirty days in the trash of this device goes first: its audio is not erased for nothing.
            Request::Meetings(Change::Tidy) => {
                self.library.keep_settings();
                self.library.keep_devices();
                self.library.keep_organisation();
                self.delete(self.library.due_in_trash());
                self.tidy();
            }
            Request::Meetings(change) => {
                // Minutes asked again, say: the pipeline looks at once, not at the next offer.
                if self.library.change(change) {
                    self.pipeline.changed();
                }
            }
            // Kept less long: what passes the new choice goes at once. Kept longer: nothing goes.
            Request::Settings(choice) => {
                if self.library.choose(choice) {
                    self.tidy();
                }
            }
            Request::Exited(cause) => self.pipeline.exited(cause),
            // Told as an event, to the app that asked and to the others.
            Request::ForgetDevice(key) => {
                self.library.forget_linked(key);
            }
            Request::DismissConflicts(meeting, shown) => self.library.dismiss_conflicts(&meeting, shown.as_deref()),
            Request::Opened(meeting) => self.library.opened(&meeting),
            Request::Reached(key, address) => self.library.note_reached(key, address),
            Request::SyncByHand(key, on) => self.library.choose_sync_by_hand(key, on),
            // Never that of the meeting being recorded, as for the tidy-up.
            Request::EraseAudio(meeting) => {
                if self.recorder.holding().as_ref() != Some(&meeting)
                    && self.library.erase_audio_of(&meeting, || self.pipeline.let_go())
                {
                    self.pipeline.changed();
                }
            }
            Request::Organise(change) => {
                let _told_as_events = self.organise(change);
            }
            Request::Search(search, text) => self.search(search, text.text()),
            Request::StopSearch => self.pipeline.stop_search(),
            // Read from every meeting on the caller's thread, as a search of words is.
            Request::Suggest => self.listener.on_event(&Event::Suggestions(&self.library.suggest())),
            // Read from the meetings as they are, told once they are let go: it changes nothing and wakes nothing.
            // Without the meetings in the trash, as the computer shows them: their actions remind no one.
            Request::Board(ask) => {
                let trashed = self.library.trashed();
                let board = self.library.view(|meetings| {
                    let kept: Vec<&Meeting> =
                        meetings.iter().copied().filter(|held| !trashed.contains(&held.id)).collect();
                    Board::of(&kept, &ask)
                });
                self.listener.on_event(&Event::Board(&board));
            }
        }
    }

    // The question before is no longer awaited, whatever this one is. Words are found on the caller's thread, from the
    // lines of every meeting. A question is answered by the pipeline, unless this device has nothing to answer it with.
    fn search(&self, search: SearchId, text: &str) {
        let question = match Kind::of(text) {
            Kind::Words => {
                self.pipeline.stop_search();
                let found = self.library.find(search, text);
                return self.listener.on_event(&Event::Found(&found));
            }
            Kind::Question => Question { search, text: text.trim().to_owned() },
        };
        let catalogue = self.engines.current();
        if self.library.has_key() && catalogue.embedding().is_some() && catalogue.text().is_some() {
            self.listener.on_event(&Event::Answer(&Answer::of(&question, Answering::Looking)));
            self.pipeline.ask(question);
        } else {
            self.pipeline.stop_search();
            self.listener.on_event(&Event::Answer(&Answer::of(&question, Answering::Unavailable)));
        }
    }

    /// A change to how the user files the meetings: a refusal says what to tell the user, and what changed comes as the
    /// `organisation` event. Deleting from the trash deletes as any deletion.
    pub fn organise(&self, change: Organise) -> Result<(), OrganiseError> {
        let purged = self.library.organise(change)?;
        self.delete(purged);
        Ok(())
    }

    /// The file the computer kept of the organisation before the core held it, opened by its host (rule 39).
    pub fn take_organisation(&self, json: &[u8]) -> Result<(), OrganiseError> {
        self.library.take_organisation(json)
    }

    // The recorder and the pipeline let go of the audio first: Windows refuses to delete an open file. The engine call
    // under way on one of them is stopped, and what it heard is not kept. Empty, it still waits for the recorder to
    // tell what it was asked before, which the computer counts on before it reads the recorder's state.
    fn delete(&self, meetings: Vec<MeetingId>) {
        self.recorder.forget(&meetings);
        self.pipeline.forget(&meetings);
        self.library.apply(Change::Delete { meetings });
    }

    // What a linked device sent, once the link has read it: merged with what this device holds, then written, the app
    // told as for a change made here. What was lost for it is said back, for the link to tell (US-103). Only the
    // device that recorded a meeting hears it: a meeting recorded elsewhere wakes no pipeline (T-133).
    pub(crate) fn receive(&self, document: Document, origin: &Origin) -> Result<Received, LibraryError> {
        if let Document::Deleted { meeting, .. } = &document
            && self.library.keeps(meeting)
        {
            // As for a deletion made here: Session::apply says why.
            let meetings = [meeting.clone()];
            self.recorder.forget(&meetings);
            self.pipeline.forget(&meetings);
        }
        let received = self.library.receive(document, origin)?;
        if received.shorter || received.erased {
            self.tidy();
        }
        // Minutes asked again elsewhere, or a transcript closed by an audio erased there: owed here, where it was heard.
        if received.ours {
            self.pipeline.changed();
        }
        Ok(received)
    }

    // The audio past what the user keeps, never that of the meeting being recorded. An audio the pipeline reads is
    // closed before its file goes.
    fn tidy(&self) {
        let spared = self.recorder.holding();
        if self.library.erase_audio(spared.as_ref(), || self.pipeline.let_go()) {
            // A transcript closed short may owe its minutes now.
            self.pipeline.changed();
        }
    }

    // The one function called from any thread, the microphone's: it returns at once.
    pub fn hear(&self, track: u8, pcm: Vec<u8>) {
        self.recorder.hear(track, pcm);
    }

    // The whole meeting, lines included.
    pub fn meeting(&self, id: &MeetingId) -> Result<Meeting, LibraryError> {
        self.library.meeting(id)
    }

    // Ready to play: one channel, the tracks mixed. No app needs a track alone. Shorter than asked past SOUND_MS, as
    // where the audio ends.
    pub fn sound(&self, id: &MeetingId, from_ms: u64, length_ms: u64) -> Result<Vec<i16>, AudioError> {
        Ok(audio::mix(self.library.audio(id)?.read(from_ms, length_ms.min(SOUND_MS))?))
    }

    // Once the recorder has done all it was asked, and the pipeline all it can: their events are told by then.
    #[cfg(any(test, feature = "testing"))]
    pub fn settled(&self) {
        self.recorder.forget(&[]);
        self.pipeline.settled();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::sync::{Mutex, mpsc};

    use serde_json::Value;
    use tempfile::TempDir;
    use time::macros::{date, utc_datetime};

    use super::*;
    use crate::actions::ActionKey;
    use crate::audio::{FRAME_SAMPLES, FRAMES_PER_SECOND};
    use crate::engine::compiled::Runtimes;
    use crate::engine::lent::testing::App as Lending;
    use crate::engine::{About, Engine, EngineError, Hint, Segment, SpeechEngine, Stop};
    use crate::library::Linked;
    use crate::library::link::Name;
    use crate::meeting::Trace;
    use crate::meeting::merge::Conflict;
    use crate::meeting::stamps::{mark, marks, stamp};
    use crate::meeting::testing::{id, meeting};
    use crate::meeting::{ActionId, KeepAudio, MinutesState, key};
    use crate::recorder::testing::sound;
    use crate::recorder::{Problem, Progress};
    use crate::search::{SearchId, Searched};
    use crate::secret::testing::key;
    use crate::speech::testing::{quiet, talk};
    use crate::testing::each_damaged;

    // What the apps write and read of the recorder.
    const RECORDER: &str = include_str!("../tests/fixtures/bridge/recorder.json");
    const CHANGES: &str = include_str!("../tests/fixtures/bridge/changes.json");
    const ENGINES: &str = include_str!("../tests/fixtures/bridge/engines.json");
    const DEVICES: &str = include_str!("../tests/fixtures/bridge/devices.json");
    const CONFLICTS: &str = include_str!("../tests/fixtures/bridge/conflicts.json");
    const UNOPENED: &str = include_str!("../tests/fixtures/bridge/unopened.json");
    const SETTINGS: &str = include_str!("../tests/fixtures/bridge/settings.json");
    const BOARD: &str = include_str!("../tests/fixtures/bridge/board.json");
    const ORGANISATION: &str = include_str!("../tests/fixtures/bridge/organisation.json");
    const MODELS: &str = include_str!("../tests/fixtures/bridge/models.json");
    const AUDIO: &str = include_str!("../tests/fixtures/bridge/audio.json");
    const SEARCH: &str = include_str!("../tests/fixtures/bridge/search.json");

    // The side of an app: each event as it crossed.
    #[derive(Default)]
    struct App(Mutex<Vec<Value>>);

    impl Listener for App {
        fn on_event(&self, event: &Event) {
            self.0.lock().unwrap().push(as_text(event));
        }
    }

    impl App {
        fn told(&self) -> Vec<Value> {
            self.0.lock().unwrap().clone()
        }

        fn last_state(&self) -> Value {
            self.told().into_iter().rev().find(|event| event["type"] == "recorder").unwrap()
        }

        // The meeting the recorder made last.
        fn recorded(&self) -> MeetingId {
            let told = self.told().into_iter().rev().find_map(|event| event["meeting"].as_str().map(str::to_owned));
            MeetingId::new(told.unwrap()).unwrap()
        }
    }

    // As every app receives it: a level is written as the float it is, not widened.
    fn as_text(event: &Event) -> Value {
        serde_json::from_str(&event.json().unwrap()).unwrap()
    }

    fn opened(folder: &TempDir) -> (Arc<App>, Session) {
        let app = Arc::new(App::default());
        let session = Session::open(folder.path(), Some(key(1)), app.clone()).unwrap();
        (app, session)
    }

    fn ask(session: &Session, text: &str) {
        session.apply(Request::read(text).unwrap());
    }

    fn files(folder: &TempDir) -> Vec<String> {
        let names = fs::read_dir(folder.path()).unwrap().map(|entry| entry.unwrap().file_name());
        names
            .filter_map(|name| name.into_string().ok())
            .filter(|name| name.contains(".notitia") || name.contains(".audio"))
            .collect()
    }

    #[test]
    fn a_second_session_on_the_same_folder_is_refused_until_the_first_closes() {
        let folder = tempfile::tempdir().unwrap();
        let (_, first) = opened(&folder);
        let second = Session::open(folder.path(), Some(key(1)), Arc::new(App::default()));
        assert_eq!(second.err().map(|error| error.to_string()), Some("another session holds the meetings".into()));
        drop(first);
        assert!(Session::open(folder.path(), Some(key(1)), Arc::new(App::default())).is_ok());
    }

    #[test]
    fn a_session_is_shared_by_the_threads_of_an_app() {
        fn shared<T: Send + Sync>() {}
        shared::<Session>();
    }

    fn offered(names: &[&str]) -> Offer {
        let engines: Vec<Value> = names
            .iter()
            .map(|name| serde_json::json!({"kind": "speech", "name": name, "remote": false, "longestMs": 30_000}))
            .collect();
        Offer::read(&Value::Array(engines).to_string()).unwrap()
    }

    fn chosen(session: &Session) -> Option<String> {
        session.engines().speech().map(|engine| engine.about().name.clone())
    }

    #[test]
    fn the_devices_are_told_and_forgotten_as_the_apps_read_them() {
        let fixture: Value = serde_json::from_str(DEVICES).unwrap();
        let linked = |key: &str, device: &str, name: &str, synced_at, address: Option<&str>| Linked {
            key: key.into(),
            device: device.into(),
            name: name.into(),
            synced_at,
            address: address.map(str::to_owned),
            sync_by_hand: synced_at.is_some(),
        };
        let told = library::Event::Devices {
            devices: vec![
                linked(
                    "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
                    "computer-1",
                    "Ordinateur de Clément",
                    Some(time::macros::utc_datetime!(2026-12-12 14:32)),
                    Some("192.168.1.20:4242"),
                ),
                linked(
                    "2f4c1e9b7a3d58606c0b1d94e8a7f35b0d62c4e19a8b7d3f5e60a1c2b3d4e5f6",
                    "phone-2",
                    "Pixel de Lucas",
                    None,
                    None,
                ),
            ],
        };
        assert_eq!(serde_json::to_value(told).unwrap(), fixture["event"]);
        assert_eq!(serde_json::to_value(library::Event::Devices { devices: Vec::new() }).unwrap(), fixture["none"]);
        let key = PublicKey::parse(fixture["forget"]["key"].as_str().unwrap()).unwrap();
        assert_eq!(Request::read(&fixture["syncByHand"].to_string()), Some(Request::SyncByHand(key, true)));
        let by_hand = |rest: &str| format!(r#"{{"type":"syncByHand","key":"{key}"{rest}}}"#);
        assert_eq!(Request::read(&by_hand(r#","on":false"#)), Some(Request::SyncByHand(key, false)));
        for unsound in [
            by_hand(""),
            by_hand(r#","on":"true""#),
            by_hand(r#","on":null"#),
            r#"{"type":"syncByHand","on":true}"#.into(),
        ] {
            assert_eq!(Request::read(&unsound), None, "{unsound}");
        }
        assert_eq!(Request::read(&fixture["forget"].to_string()), Some(Request::ForgetDevice(key)));
        // A key that is not one is a fault of the app, and so is any other type of change with its key.
        assert_eq!(Request::read(r#"{"type":"forgetDevice","key":"abc"}"#), None);
        assert_eq!(Request::read(r#"{"type":"forgetDevice"}"#), None);
        let address = Address::try_from("192.168.1.20:4242".to_owned()).unwrap();
        assert_eq!(Request::read(&fixture["reached"].to_string()), Some(Request::Reached(key, address)));
        // An address is a short text of the app, which the core tells back without reading it: nothing else is one.
        let reached = |address: &str| format!(r#"{{"type":"reached","key":"{}","address":{address}}}"#, key);
        let longest = format!("\"{}\"", "1".repeat(64));
        assert!(Request::read(&reached(&longest)).is_some());
        for unsound in ["\"\"", &format!("\"{}\"", "1".repeat(65)), "\"192.168.1.20\\n:4242\"", "4242", "null"] {
            assert_eq!(Request::read(&reached(unsound)), None, "{unsound}");
        }
    }

    #[test]
    fn the_conflicts_are_told_and_dismissed_as_the_apps_read_them() {
        let fixture: Value = serde_json::from_str(CONFLICTS).unwrap();
        let lost =
            |what: &str, kept: &str, lost: &str| Conflict { what: what.into(), kept: kept.into(), lost: lost.into() };
        let noted = BTreeMap::from([(
            id("recorded-1"),
            vec![
                lost("title", "phone-2", "computer-1"),
                lost("actions/0/done", "tablet-9", "phone-2"),
                lost("nickname", "phone-2", "phone-2"),
                lost("colour", "phone-2", "phone-2"),
            ],
        )]);
        let name = |device: &str| (device == "computer-1").then(|| "MacBook de Clément".to_owned());
        let text = |_: &MeetingId, action: &ActionId| (action.as_str() == "0").then(|| "Envoyer le devis".to_owned());
        let told = library::Event::Conflicts { meetings: library::conflicts::lines(&noted, "phone-2", name, text) };
        assert_eq!(serde_json::to_value(told).unwrap(), fixture["event"]);
        let none = library::Event::Conflicts { meetings: Vec::new() };
        assert_eq!(serde_json::to_value(none).unwrap(), fixture["none"]);
        let all = Request::DismissConflicts(id("recorded-1"), None);
        assert_eq!(Request::read(&fixture["dismiss"].to_string()), Some(all));
        let shown: Vec<Shown> = serde_json::from_value(fixture["dismissShown"]["conflicts"].clone()).unwrap();
        let read = Request::read(&fixture["dismissShown"].to_string());
        assert_eq!(read, Some(Request::DismissConflicts(id("recorded-1"), Some(shown))));
        assert_eq!(Request::read(r#"{"type":"dismissConflicts","meeting":"../recorded-1"}"#), None);
        let unsound = r#"{"type":"dismissConflicts","meeting":"recorded-1","conflicts":[{"what":"title"}]}"#;
        assert_eq!(Request::read(unsound), None, "a conflict is named whole");
    }

    #[test]
    fn the_meetings_unopened_are_told_and_opened_as_the_apps_read_them() {
        let fixture: Value = serde_json::from_str(UNOPENED).unwrap();
        let told = library::Event::Unopened { meetings: vec![id("recorded-5"), id("recorded-6")] };
        assert_eq!(serde_json::to_value(told).unwrap(), fixture["event"]);
        let none = library::Event::Unopened { meetings: Vec::new() };
        assert_eq!(serde_json::to_value(none).unwrap(), fixture["none"]);
        assert_eq!(Request::read(&fixture["opened"].to_string()), Some(Request::Opened(id("recorded-5"))));
        assert_eq!(Request::read(r#"{"type":"opened","meeting":"../recorded-5"}"#), None);
    }

    #[test]
    fn each_request_of_the_organisation_is_one_the_core_reads() {
        let fixture: Value = serde_json::from_str(ORGANISATION).unwrap();
        for request in fixture["requests"].as_array().unwrap() {
            let read = Request::read(&request.to_string());
            match request["type"].as_str() {
                Some("organise") => assert!(matches!(read, Some(Request::Organise(_))), "{request}"),
                _ => assert!(matches!(read, Some(Request::Meetings(Change::Edit { .. }))), "{request}"),
            }
        }
        let unsound = r#"{"type":"organise","change":{"type":"pin","meeting":"../recorded-1","on":true}}"#;
        assert_eq!(Request::read(unsound), None);
    }

    // The meetings of the folder, written as a device leaves them: kept, so that they can be filed.
    fn kept(folder: &TempDir, meetings: &[Meeting]) {
        crate::library::testing::write(folder.path(), 1, "phone-1", meetings);
    }

    fn organise(session: &Session, change: Value) -> Result<(), OrganiseError> {
        session.organise(serde_json::from_value(change).unwrap())
    }

    // Nor a reminder: a meeting trashed on the computer stops ringing on the phone it syncs with.
    #[test]
    fn a_meeting_in_the_trash_has_no_action_on_the_board_and_goes_thirty_days_on() {
        let folder = tempfile::tempdir().unwrap();
        let mut ringing = meeting("recorded-1");
        if let MinutesState::Written { minutes } = &mut ringing.minutes {
            (minutes.actions[0].due, minutes.actions[0].reminder) = (Some(date!(2026 - 11 - 30)), true);
        }
        kept(&folder, &[ringing, meeting("recorded-2")]);
        let (app, session, today) = dated(&folder);
        let board = |session: &Session| {
            ask(session, r#"{"type":"board","today":"2026-11-27"}"#);
            app.told().into_iter().rev().find(|event| event["type"] == "board").unwrap()
        };
        let reminders =
            serde_json::json!([{"due": "2026-11-30", "actions": [{"meeting": "recorded-1", "action": "0"}]}]);
        assert_eq!(board(&session)["reminders"], reminders);
        assert!(board(&session).to_string().contains("recorded-2"));
        ask(&session, r#"{"type":"organise","change":{"type":"trash","meetings":["recorded-1"]}}"#);
        let after = board(&session);
        assert_eq!(after["reminders"], serde_json::json!([]));
        assert!(!after.to_string().contains("recorded-1") && after.to_string().contains("recorded-2"));

        days_later(&today, 29);
        ask(&session, r#"{"type":"tidy"}"#);
        assert!(session.meeting(&id("recorded-1")).is_ok());
        days_later(&today, 1);
        ask(&session, r#"{"type":"tidy"}"#);
        assert_eq!(session.meeting(&id("recorded-1")).err(), Some(LibraryError::NotFound));
        assert!(folder.path().join("recorded-1.deleted").exists(), "deleted on every device");
        let filed = app.told().into_iter().rev().find(|event| event["type"] == "organisation").unwrap();
        assert_eq!(filed["meetings"], serde_json::json!({}));
    }

    #[test]
    fn deleting_for_good_deletes_only_what_is_in_the_trash_and_a_refusal_is_said_back() {
        let folder = tempfile::tempdir().unwrap();
        kept(&folder, &[meeting("recorded-1"), meeting("recorded-2")]);
        let (_app, session, _today) = dated(&folder);
        organise(&session, serde_json::json!({"type": "trash", "meetings": ["recorded-1"]})).unwrap();
        organise(&session, serde_json::json!({"type": "purge", "meetings": ["recorded-1", "recorded-2"]})).unwrap();
        assert_eq!(session.meeting(&id("recorded-1")).err(), Some(LibraryError::NotFound));
        assert!(session.meeting(&id("recorded-2")).is_ok());
        let invalid =
            organise(&session, serde_json::json!({"type": "moveToFolder", "meeting": "recorded-2", "folder": "x"}));
        assert_eq!(invalid, Err(OrganiseError::Invalid));
    }

    #[test]
    fn the_engines_are_told_once_the_meetings_are_listed_then_at_each_offer() {
        let fixture: Value = serde_json::from_str(ENGINES).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        let kinds: Vec<Value> = app.told().iter().map(|event| event["type"].clone()).collect();
        assert_eq!(
            kinds,
            ["people", "listed", "settings", "devices", "conflicts", "unopened", "organisation", "engines"]
        );
        assert_eq!(app.told()[7], fixture["events"][0]);
        assert!(session.engines().speech().is_none());

        let offer = Offer::read(&fixture["offer"].to_string()).unwrap();
        session.offer(offer, Lending::answering(&[]));
        assert_eq!(app.told().last(), Some(&fixture["events"][1]));
        assert_eq!(chosen(&session).as_deref(), Some("speech-analyzer"));
        session.offer(Offer::read("[]").unwrap(), Lending::answering(&[]));
        assert_eq!(app.told().last(), Some(&fixture["events"][0]));
        assert!(session.engines().speech().is_none());
    }

    #[test]
    fn an_offer_replaces_the_engines_whole_and_a_call_keeps_those_it_started_with() {
        let folder = tempfile::tempdir().unwrap();
        let (_, session) = opened(&folder);
        session.offer(offered(&["a", "b"]), Lending::answering(&[]));
        let held = session.engines();
        session.offer(offered(&["c"]), Lending::answering(&[]));
        assert_eq!(chosen(&session).as_deref(), Some("c"));
        let told = serde_json::to_value(&*session.engines()).unwrap();
        assert_eq!(told["speech"], serde_json::json!([{"name": "c", "remote": false}]));
        assert_eq!(held.speech().map(|engine| engine.about().name.as_str()), Some("a"));
    }

    #[test]
    fn the_last_engines_told_are_those_that_hold_whatever_the_threads() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        let session = Arc::new(session);
        let threads: Vec<_> = ["a", "b", "c", "d"]
            .into_iter()
            .map(|name| {
                let session = session.clone();
                std::thread::spawn(move || {
                    for _ in 0..200 {
                        session.offer(offered(&[name]), Lending::answering(&[]));
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|thread| thread.join().unwrap());
        let last = app.told().into_iter().rev().find(|event| event["type"] == "engines").unwrap();
        assert_eq!(last["speech"][0]["name"].as_str().map(str::to_owned), chosen(&session));
    }

    // Hands each engines event to another thread, which reads the engines back, and waits for it: as an app that
    // posts to its main thread and waits would.
    #[derive(Default)]
    struct Handing {
        session: std::sync::OnceLock<Arc<Session>>,
        read: Mutex<Vec<Option<String>>>,
    }

    impl Listener for Handing {
        fn on_event(&self, event: &Event) {
            let (Event::Engines(_), Some(session)) = (event, self.session.get().cloned()) else {
                return;
            };
            let (sent, read) = std::sync::mpsc::channel();
            std::thread::spawn(move || sent.send(chosen(&session)));
            let read = read.recv_timeout(std::time::Duration::from_secs(5)).expect("the engines are held while told");
            self.read.lock().unwrap().push(read);
        }
    }

    #[test]
    fn the_engines_told_can_be_read_back_from_any_thread() {
        let folder = tempfile::tempdir().unwrap();
        let app = Arc::new(Handing::default());
        let session = Arc::new(Session::open(folder.path(), Some(key(1)), app.clone()).unwrap());
        app.session.set(session.clone()).ok().unwrap();
        session.offer(offered(&["a"]), Lending::answering(&[]));
        assert_eq!(*app.read.lock().unwrap(), [Some("a".to_owned())]);
    }

    // Panics on the engines, as a faulty app would: the engines it was told stay those of the core.
    struct Faulty;

    impl Listener for Faulty {
        fn on_event(&self, event: &Event) {
            if matches!(event, Event::Engines(catalogue) if catalogue.speech().is_some()) {
                panic!("a faulty listener");
            }
        }
    }

    #[test]
    fn a_listener_that_panics_leaves_the_engines_it_was_told() {
        let folder = tempfile::tempdir().unwrap();
        let session = Session::open(folder.path(), Some(key(1)), Arc::new(Faulty)).unwrap();
        let offer = || session.offer(offered(&["a"]), Lending::answering(&[]));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(offer)).is_err());
        assert_eq!(chosen(&session).as_deref(), Some("a"));
        session.offer(Offer::read("[]").unwrap(), Lending::answering(&[]));
        assert_eq!(chosen(&session), None);
    }

    // Panics on the engines once one can hear, and keeps what it was told before.
    #[derive(Default)]
    struct Failing(App);

    impl Listener for Failing {
        fn on_event(&self, event: &Event) {
            self.0.on_event(event);
            if matches!(event, Event::Engines(catalogue) if catalogue.speech().is_some()) {
                panic!("a faulty listener");
            }
        }
    }

    // Until the app offers its engines, the catalogue is the core's alone: what is owed stays told under way. Then the
    // stages the engines move come before them, so a listener that fails on these leaves them told.
    #[test]
    fn the_stages_the_engines_move_are_told_before_them_and_never_before_the_first_offer() {
        let folder = tempfile::tempdir().unwrap();
        kept(&folder, &[Meeting { minutes: MinutesState::Writing, ..meeting("recorded-1") }]);
        let app = Arc::new(Failing::default());
        let session = Session::open(folder.path(), Some(key(1)), app.clone()).unwrap();
        let kinds = || Vec::from_iter(app.0.told().into_iter().map(|event| event["type"].clone()));
        assert!(!kinds().contains(&Value::from("stages")));
        let listed = app.0.told().into_iter().find(|event| event["type"] == "listed").unwrap();
        assert_eq!(listed["stages"], serde_json::json!({"recorded-1": {"type": "writing"}}));
        let offer = || session.offer(offered(&["ear"]), Lending::answering(&[]));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(offer)).is_err());
        let told = app.0.told();
        assert_eq!(kinds()[told.len() - 2..], ["stages", "engines"]);
        assert_eq!(told[told.len() - 2]["meetings"], serde_json::json!({"recorded-1": {"type": "waitingToWrite"}}));
    }

    #[test]
    fn minutes_asked_again_are_written_at_once_by_the_engine_the_app_lent() {
        let folder = tempfile::tempdir().unwrap();
        let failed = Meeting {
            minutes: MinutesState::Failed,
            transcript: vec![crate::meeting::testing::line(0, "Bonjour à tous.")],
            ..crate::meeting::testing::meeting("recorded-1")
        };
        fs::write(folder.path().join("recorded-1.notitia"), crate::format::encode(&failed).unwrap()).unwrap();
        let (_, session) = opened(&folder);
        let pen = r#"[{"kind":"text","name":"pen","remote":false,"contextTokens":4096,"replyTokens":1024}]"#;
        let lender = Lending::answering(&[r#"{"type":"written","text":"SUMMARY: Un point rapide."}"#]);
        session.offer(Offer::read(pen).unwrap(), lender.clone());
        session.settled();
        assert_eq!(lender.asked(), [], "a failure is not written again by itself");
        ask(&session, "{\"type\":\"rewrite\",\"meeting\":\"recorded-1\"}");
        session.settled();
        let MinutesState::Written { minutes } = session.meeting(&id("recorded-1")).unwrap().minutes else {
            panic!("not written")
        };
        assert_eq!(minutes.summary, "Un point rapide.");
        let asked: Value = serde_json::from_str(&lender.asked()[0].1).unwrap();
        assert_eq!((&asked["type"], &asked["replyTokens"]), (&Value::from("complete"), &Value::from(1_024)));
    }

    // The microphone's bytes of a sound: sentences someone says, each followed by a pause.
    fn said(talks_ms: &[u64]) -> Vec<u8> {
        let sound = talks_ms.iter().flat_map(|ms| [talk(*ms), quiet(2_500)].concat());
        sound.flat_map(i16::to_le_bytes).collect()
    }

    #[test]
    fn a_meeting_recorded_is_heard_by_the_engine_the_app_lent_as_it_is_said() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        let heard = "{\"type\":\"heard\",\"segments\":[{\"fromMs\":0,\"toMs\":900,\"text\":\"Bonjour à tous.\"}]}";
        let lender = Lending::answering(&[heard, heard]);
        session.offer(offered(&["ear"]), lender.clone());
        ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
        // A second at a time, as a microphone gives it: the first sentence is heard before the second is said.
        let first = said(&[3_000]);
        first.chunks(32_000).for_each(|second| session.hear(0, second.to_vec()));
        session.settled();
        let meeting = app.recorded();
        assert_eq!(session.meeting(&meeting).unwrap().transcript.len(), 1);
        said(&[2_000]).chunks(32_000).for_each(|second| session.hear(0, second.to_vec()));
        ask(&session, "{\"type\":\"stop\"}");
        session.settled();
        let whole = session.meeting(&meeting).unwrap();
        let lines: Vec<(bool, Option<&str>)> =
            whole.transcript.iter().map(|line| (line.at_ms > 5_000, line.text.as_deref())).collect();
        assert_eq!(lines, [(false, Some("Bonjour à tous.")), (true, Some("Bonjour à tous."))]);
        // Owed: the app lent no engine to write them.
        assert_eq!((whole.transcribed_ms, whole.minutes), (None, MinutesState::Writing));
        let asked: Vec<Value> =
            lender.asked().iter().map(|(_, request, _)| serde_json::from_str(request).unwrap()).collect();
        let previous = ["", "Bonjour à tous."];
        let expected: Vec<Value> = previous
            .iter()
            .map(|previous| serde_json::json!({"type": "transcribe", "language": "fr", "previous": previous}))
            .collect();
        assert_eq!(asked, expected);
        let told = app.told().into_iter().filter(|event| event["meeting"]["id"] == meeting.as_str());
        let edges: Vec<Value> = told.map(|event| event["meeting"]["transcribedMs"].clone()).collect();
        assert_eq!(edges.last(), Some(&Value::Null), "the app reads how far it is heard in the meeting");
    }

    // An engine of the core, which holds its call until the test says, as a model takes seconds over a window.
    struct Holding {
        about: About,
        called: mpsc::Sender<()>,
        go: Mutex<mpsc::Receiver<()>>,
        stopped: Mutex<Vec<bool>>,
    }

    impl Engine for Holding {
        fn about(&self) -> &About {
            &self.about
        }
    }

    impl SpeechEngine for Holding {
        fn longest_ms(&self) -> u32 {
            30_000
        }

        fn transcribe(&self, _: &[i16], _: &Hint, stop: &Stop) -> Result<Vec<Segment>, EngineError> {
            self.called.send(()).unwrap();
            let _ = self.go.lock().unwrap().recv();
            self.stopped.lock().unwrap().push(stop.stopped());
            Ok(vec![Segment { from_ms: 0, to_ms: 900, text: "Bonjour à tous.".into() }])
        }
    }

    #[test]
    fn a_meeting_deleted_while_it_is_heard_stops_the_engine_and_does_not_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
        session.hear(0, said(&[3_000]));
        ask(&session, "{\"type\":\"stop\"}");
        session.settled();
        let meeting = app.recorded();
        let ((called, calling), (go, going)) = (mpsc::channel(), mpsc::channel());
        let about = About { name: "holding".into(), remote: false };
        let engine = Arc::new(Holding { about, called, go: Mutex::new(going), stopped: Mutex::default() });
        session.engines.set(Catalogue::new(vec![engine.clone()], vec![], vec![]));
        session.pipeline.offered();
        calling.recv().unwrap();
        ask(&session, &format!("{{\"type\":\"delete\",\"meetings\":[\"{}\"]}}", meeting.as_str()));
        assert!(files(&folder).is_empty());
        go.send(()).unwrap();
        session.settled();
        assert_eq!(*engine.stopped.lock().unwrap(), [true]);
        assert_eq!(session.meeting(&meeting).err(), Some(LibraryError::NotFound));
        assert!(files(&folder).is_empty());
    }

    #[test]
    fn a_meeting_deleted_while_it_is_recorded_stops_and_does_not_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
        session.hear(0, sound(1_200, 5_000.0, 440.0));
        session.settled();
        let meeting = app.recorded();
        assert_eq!(files(&folder).len(), 2);
        ask(&session, &format!("{{\"type\":\"delete\",\"meetings\":[\"{}\"]}}", meeting.as_str()));
        assert_eq!(app.last_state()["state"], "idle");
        assert!(files(&folder).is_empty());
        session.hear(0, sound(1_200, 5_000.0, 440.0));
        session.settled();
        assert_eq!((app.last_state()["state"].as_str(), files(&folder)), (Some("idle"), vec![]));
        assert_eq!(session.meeting(&meeting).err(), Some(LibraryError::NotFound));
        drop(session);
        let (_, session) = opened(&folder);
        assert_eq!(session.meeting(&meeting).err(), Some(LibraryError::NotFound));
    }

    // From a linked device that deleted it: as a deletion made here, the recording stops and its audio goes.
    #[test]
    fn a_deletion_received_while_its_meeting_is_recorded_stops_it_and_does_not_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
        session.hear(0, sound(1_200, 5_000.0, 440.0));
        session.settled();
        let meeting = app.recorded();
        let deleted =
            Trace::of(&session.meeting(&meeting).unwrap(), stamp(utc_datetime!(2026-12-02 10:00), 0, "computer-1"));
        let received = session
            .receive(Document::Deleted { meeting: meeting.clone(), trace: deleted }, &Origin::first_sync())
            .unwrap();
        assert!(received.deleted);
        assert_eq!((app.last_state()["state"].as_str(), files(&folder)), (Some("idle"), vec![]));
        session.hear(0, sound(1_200, 5_000.0, 440.0));
        session.settled();
        assert_eq!(files(&folder), Vec::<String>::new());
        drop(session);
        let (_, session) = opened(&folder);
        assert_eq!(session.meeting(&meeting).err(), Some(LibraryError::NotFound));
    }

    // Asked again on another device, the minutes of a meeting are owed here, where it was heard.
    #[test]
    fn minutes_asked_again_on_another_device_are_written_here_where_the_meeting_was_heard() {
        let folder = tempfile::tempdir().unwrap();
        let failed = Meeting {
            minutes: MinutesState::Failed,
            transcript: vec![crate::meeting::testing::line(0, "Bonjour à tous.")],
            ..crate::meeting::testing::meeting("recorded-1")
        };
        fs::write(folder.path().join("recorded-1.notitia"), crate::format::encode(&failed).unwrap()).unwrap();
        let (_, session) = opened(&folder);
        let pen = r#"[{"kind":"text","name":"pen","remote":false,"contextTokens":4096,"replyTokens":1024}]"#;
        let lender = Lending::answering(&[r#"{"type":"written","text":"SUMMARY: Un point rapide."}"#]);
        session.offer(Offer::read(pen).unwrap(), lender.clone());
        session.settled();
        let asked_on_the_computer =
            marks(&[(key::MINUTES, mark(stamp(utc_datetime!(2026-12-03 10:00), 0, "computer-1"), &[]))]);
        let device = fs::read_to_string(folder.path().join("device")).unwrap();
        let again = Meeting {
            minutes: MinutesState::Writing,
            recorded_on: Some(device),
            marks: asked_on_the_computer,
            ..failed
        };
        let received = session.receive(Document::Meeting(again), &Origin::first_sync()).unwrap();
        session.settled();
        assert!(received.ours);
        let MinutesState::Written { minutes } = session.meeting(&id("recorded-1")).unwrap().minutes else {
            panic!("not written")
        };
        assert_eq!(minutes.summary, "Un point rapide.");
    }

    // The meeting is not due here, and no copy is kept past what the device that heard it erased.
    #[test]
    fn an_audio_erased_elsewhere_goes_from_here_as_soon_as_the_meeting_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let (_, session) = opened(&folder);
        let copy = Meeting {
            started_at: utc_datetime!(2026-12-03 9:00),
            recorded_on: Some("computer-1".into()),
            ..crate::meeting::testing::heard("recorded-9")
        };
        session.receive(Document::Meeting(copy.clone()), &Origin::first_sync()).unwrap();
        fs::write(folder.path().join("recorded-9.audio"), b"as far as it has come").unwrap();
        let erased = Meeting { audio_erased_at: Some(utc_datetime!(2026-12-03 10:00)), ..copy };
        let received = session.receive(Document::Meeting(erased), &Origin::first_sync()).unwrap();
        assert!(received.erased);
        assert_eq!(audios(&folder), 0);
    }

    #[test]
    fn the_sound_of_a_meeting_comes_back_ready_to_play() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        ask(&session, "{\"type\":\"start\",\"tracks\":2,\"offsetMinutes\":60}");
        // As loud as each other and in step, read after read as two streams give them: added, they go past full scale.
        let heard = sound(1_000, 30_000.0, 440.0);
        for read in heard.chunks(640) {
            session.hear(0, read.to_vec());
            session.hear(1, read.to_vec());
        }
        ask(&session, "{\"type\":\"stop\"}");
        session.settled();
        let meeting = app.recorded();
        let played = session.sound(&meeting, 0, 1_000).unwrap();
        assert_eq!(played.len(), 16_000);
        assert_eq!(played.iter().max(), Some(&i16::MAX));
        assert_eq!(session.sound(&id("recorded-1"), 0, 1_000), Err(AudioError::Absent));
    }

    // A session whose days the test turns.
    fn dated(folder: &TempDir) -> (Arc<App>, Session, Arc<Mutex<time::UtcDateTime>>) {
        let today = Arc::new(Mutex::new(utc_datetime!(2026-11-27 8:00)));
        let clock = today.clone();
        let app = Arc::new(App::default());
        let session = Session::open_at(folder.path(), key(1), app.clone(), Box::new(move || *clock.lock().unwrap()));
        (app, session.unwrap(), today)
    }

    fn days_later(today: &Mutex<time::UtcDateTime>, days: i64) {
        *today.lock().unwrap() += time::Duration::days(days);
    }

    #[test]
    fn the_audio_is_erased_once_kept_30_days_and_the_text_stays() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session, today) = dated(&folder);
        ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
        session.hear(0, sound(1_200, 5_000.0, 440.0));
        ask(&session, "{\"type\":\"stop\"}");
        session.settled();
        let meeting = app.recorded();
        days_later(&today, 29);
        ask(&session, "{\"type\":\"tidy\"}");
        assert_eq!(files(&folder).len(), 2);
        days_later(&today, 2);
        ask(&session, "{\"type\":\"tidy\"}");
        session.settled();
        assert_eq!(files(&folder), [format!("{}.notitia", meeting.as_str())]);
        assert_eq!(session.sound(&meeting, 0, 1_000), Err(AudioError::Absent));
        let kept = session.meeting(&meeting).unwrap();
        assert_eq!((kept.duration_ms, kept.transcribed_ms), (1_200, None));
        let erased = app.told().into_iter().rev().find(|event| event["type"] == "changed").unwrap();
        assert_eq!(erased["meeting"]["audioErasedAt"], "2026-12-28T08:00:00Z");
    }

    #[test]
    fn the_user_erases_the_audio_of_one_meeting_now_and_the_text_stays() {
        let fixture: Value = serde_json::from_str(AUDIO).unwrap();
        assert_eq!(Request::read(&fixture["eraseAudio"].to_string()), Some(Request::EraseAudio(id("recorded-1"))));
        assert_eq!(Request::read(r#"{"type":"eraseAudio"}"#), None);

        let folder = tempfile::tempdir().unwrap();
        let (app, session, _) = dated(&folder);
        let erased = record(&session, &app, &[1_000]);
        stop(&session);
        let other = record(&session, &app, &[1_000]);
        stop(&session);
        ask(&session, &format!(r#"{{"type":"eraseAudio","meeting":"{}"}}"#, erased.as_str()));
        session.settled();
        assert_eq!(session.sound(&erased, 0, 1_000).err(), Some(AudioError::Absent));
        let kept = session.meeting(&erased).unwrap();
        assert!(kept.audio_erased_at.is_some() && kept.transcribed_ms.is_none());
        assert!(session.sound(&other, 0, 1_000).is_ok(), "the audio of the others stays");
    }

    #[test]
    fn the_meeting_being_recorded_keeps_its_audio_when_the_user_erases_it() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session, _) = dated(&folder);
        ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
        session.hear(0, sound(1_000, 5_000.0, 440.0));
        session.settled();
        let meeting = app.recorded();
        ask(&session, &format!(r#"{{"type":"eraseAudio","meeting":"{}"}}"#, meeting.as_str()));
        ask(&session, "{\"type\":\"stop\"}");
        session.settled();
        assert_eq!(session.meeting(&meeting).unwrap().audio_erased_at, None);
        assert!(session.sound(&meeting, 0, 1_000).is_ok());
    }

    #[test]
    fn the_meeting_being_recorded_keeps_its_audio_whatever_the_days() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session, today) = dated(&folder);
        ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
        session.hear(0, sound(1_000, 5_000.0, 440.0));
        session.settled();
        let meeting = app.recorded();
        days_later(&today, 40);
        ask(&session, "{\"type\":\"pause\"}");
        ask(&session, "{\"type\":\"tidy\"}");
        ask(&session, "{\"type\":\"resume\"}");
        session.hear(0, sound(1_000, 5_000.0, 440.0));
        ask(&session, "{\"type\":\"stop\"}");
        session.settled();
        assert_eq!(files(&folder).len(), 2);
        assert_eq!(session.meeting(&meeting).unwrap().audio_erased_at, None);
        assert_eq!(session.sound(&meeting, 0, 2_000).unwrap().len(), 32_000, "recorded on after the tidy-up");
        ask(&session, "{\"type\":\"tidy\"}");
        assert_eq!(files(&folder).len(), 1);
    }

    fn keep(session: &Session, keep_audio: &str) {
        ask(session, &format!("{{\"type\":\"settings\",\"keepAudio\":\"{keep_audio}\"}}"));
    }

    fn record(session: &Session, app: &App, talks_ms: &[u64]) -> MeetingId {
        ask(session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
        said(talks_ms).chunks(32_000).for_each(|second| session.hear(0, second.to_vec()));
        session.settled();
        app.recorded()
    }

    fn stop(session: &Session) {
        ask(session, "{\"type\":\"stop\"}");
        session.settled();
    }

    fn audios(folder: &TempDir) -> usize {
        files(folder).iter().filter(|name| name.ends_with(".audio")).count()
    }

    #[test]
    fn until_heard_the_audio_goes_once_the_meeting_is_heard_whole_and_its_minutes_come_from_its_lines() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        keep(&session, "untilHeard");
        let heard = "{\"type\":\"heard\",\"segments\":[{\"fromMs\":0,\"toMs\":900,\"text\":\"Bonjour à tous.\"}]}";
        let lender = Lending::answering(&[heard, r#"{"type":"written","text":"SUMMARY: Un point rapide."}"#]);
        let ear_and_pen = r#"[{"kind":"speech","name":"ear","remote":false,"longestMs":30000},
            {"kind":"text","name":"pen","remote":false,"contextTokens":4096,"replyTokens":1024}]"#;
        session.offer(Offer::read(ear_and_pen).unwrap(), lender.clone());
        let meeting = record(&session, &app, &[3_000]);
        // Heard as it is said, and kept while it is recorded.
        assert_eq!((session.meeting(&meeting).unwrap().transcript.len(), audios(&folder)), (1, 1));
        stop(&session);
        assert_eq!(files(&folder), [format!("{}.notitia", meeting.as_str())]);
        let whole = session.meeting(&meeting).unwrap();
        assert!(whole.audio_erased_at.is_some() && whole.transcribed_ms.is_none());
        let MinutesState::Written { minutes } = whole.minutes else { panic!("not written") };
        assert_eq!(minutes.summary, "Un point rapide.");
        // Heard once, then written: nothing asked to hear it again.
        let asked: Vec<String> = lender.asked().into_iter().map(|(engine, _, _)| engine).collect();
        assert_eq!(asked, ["ear", "pen"]);
    }

    #[test]
    fn a_shorter_choice_erases_at_once_what_passes_it_but_the_meeting_being_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session, today) = dated(&folder);
        // Fails every window: each meeting is heard whole all the same.
        session.offer(offered(&["ear"]), Lending::answering(&[]));
        let first = record(&session, &app, &[3_000]);
        stop(&session);
        assert_eq!(session.meeting(&first).unwrap().transcribed_ms, None);
        days_later(&today, 2);
        let second = record(&session, &app, &[3_000]);
        keep(&session, "week");
        assert_eq!(audios(&folder), 2, "begun two days ago");
        keep(&session, "day");
        assert_eq!(audios(&folder), 1);
        assert!(session.meeting(&first).unwrap().audio_erased_at.is_some());
        days_later(&today, 31);
        keep(&session, "untilHeard");
        assert_eq!(session.meeting(&second).unwrap().audio_erased_at, None, "being recorded, past a month even");
        stop(&session);
        assert_eq!(audios(&folder), 0, "heard whole once stopped");
    }

    // Chosen on a linked device: what passes the choice goes at once, as for a choice made here.
    #[test]
    fn a_shorter_choice_received_erases_at_once_what_passes_it() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session, today) = dated(&folder);
        session.offer(offered(&["ear"]), Lending::answering(&[]));
        record(&session, &app, &[3_000]);
        stop(&session);
        days_later(&today, 2);
        let chosen =
            r#"{"version":1,"keepAudio":"day","marks":{"keepAudio":{"at":"2026-11-29T08:00:00.000Z/0/computer-1"}}}"#;
        let received = session
            .receive(Document::read(&Name::Settings, chosen.as_bytes()).unwrap(), &Origin::first_sync())
            .unwrap();
        assert!(received.shorter);
        assert_eq!(audios(&folder), 0);
        assert_eq!(app.told().into_iter().rev().find(|event| event["type"] == "settings").unwrap()["keepAudio"], "day");
    }

    #[test]
    fn a_meeting_never_heard_keeps_its_audio_30_days_and_a_longer_choice_erases_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session, today) = dated(&folder);
        keep(&session, "day");
        let meeting = record(&session, &app, &[3_000]);
        stop(&session);
        days_later(&today, 29);
        ask(&session, "{\"type\":\"tidy\"}");
        assert_eq!(audios(&folder), 1, "no engine to hear it yet");
        days_later(&today, 1);
        keep(&session, "week");
        assert_eq!(audios(&folder), 1);
        ask(&session, "{\"type\":\"tidy\"}");
        assert_eq!(audios(&folder), 0);
        assert!(session.meeting(&meeting).unwrap().audio_erased_at.is_some());
    }

    #[test]
    fn the_meeting_being_recorded_is_told_before_the_meetings_list_it() {
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
        session.hear(0, sound(100, 5_000.0, 440.0));
        session.settled();
        let meeting = app.recorded();
        let told = app.told();
        let at = |found: &dyn Fn(&Value) -> bool| told.iter().position(found).unwrap();
        let named = at(&|event| event["type"] == "recorder" && event["meeting"] == meeting.as_str());
        let listed = at(&|event| event["type"] == "changed" && event["meeting"]["id"] == meeting.as_str());
        assert!(named < listed, "{told:?}");
    }

    #[test]
    fn the_sound_of_a_meeting_comes_back_a_minute_at_most() {
        let folder = tempfile::tempdir().unwrap();
        let (_, session) = opened(&folder);
        let meeting = id("recorded-9");
        session.library.apply(Change::Begin {
            id: meeting.clone(),
            started_at: utc_datetime!(2026-11-18 9:00),
            offset_minutes: 60,
        });
        let mut writer = session.library.record(&meeting, 1).unwrap();
        // Silence encodes fast: a minute and a second of it, without the recorder.
        for _ in 0..61 * FRAMES_PER_SECOND {
            writer.write(&[[0; FRAME_SAMPLES]]).unwrap();
        }
        writer.finish().unwrap();
        let played = session.sound(&meeting, 0, u64::MAX).unwrap();
        assert_eq!(played.len() as u64, SOUND_MS * 16);
        assert_eq!(session.sound(&meeting, 30_000, 2 * SOUND_MS).unwrap().len() as u64, 31_000 * 16);
    }

    #[test]
    fn the_requests_and_the_events_of_the_recorder_cross_as_the_apps_write_and_read_them() {
        let fixture: Value = serde_json::from_str(RECORDER).unwrap();
        let requests: Vec<Request> = fixture["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|text| Request::read(&text.to_string()).unwrap())
            .collect();
        let expected = vec![
            Request::Recorder(Command::Start { tracks: 1, offset_minutes: 60 }),
            Request::Recorder(Command::Start { tracks: 2, offset_minutes: -210 }),
            Request::Recorder(Command::Pause),
            Request::Recorder(Command::Resume),
            Request::Recorder(Command::Stop),
            Request::Recorder(Command::Cut { problem: Problem::Denied }),
            Request::Recorder(Command::Cut { problem: Problem::Busy }),
            Request::Recorder(Command::Cut { problem: Problem::Unavailable }),
            Request::Recorder(Command::Dismiss),
        ];
        assert_eq!(requests, expected);

        let begun = Progress { meeting: None, started_at: utc_datetime!(2026-11-18 9:00), recorded_ms: 0 };
        let heard = Progress {
            meeting: Some(id("6f1c2d3e-4a5b-4c6d-8e7f-0a1b2c3d4e5f")),
            recorded_ms: 61_000,
            ..begun.clone()
        };
        let states = [
            State::Idle,
            State::Failed { problem: Problem::Storage },
            State::Recording { progress: begun, level: 0.0 },
            State::Recording { progress: heard.clone(), level: 0.42 },
            State::Paused(heard.clone()),
            State::Interrupted(heard),
        ];
        let removed = library::Event::Removed { meetings: vec![id("recorded-1")] };
        let mut events: Vec<Value> = states.iter().map(|state| as_text(&Event::Recorder(state))).collect();
        events.push(as_text(&Event::Library(&removed)));
        assert_eq!(Value::Array(events), fixture["events"]);
    }

    #[test]
    fn the_settings_cross_as_the_apps_write_and_read_them() {
        let fixture: Value = serde_json::from_str(SETTINGS).unwrap();
        let requests: Vec<Request> = fixture["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|text| Request::read(&text.to_string()).unwrap())
            .collect();
        let choices =
            [Some(KeepAudio::UntilHeard), Some(KeepAudio::Day), Some(KeepAudio::Week), Some(KeepAudio::Month), None];
        let expected: Vec<Request> = choices.map(|keep_audio| Request::Settings(Choice { keep_audio })).into();
        assert_eq!(requests, expected);
        let events: Vec<Value> = choices
            .into_iter()
            .flatten()
            .map(|keep_audio| as_text(&Event::Library(&library::Event::Settings { keep_audio })))
            .collect();
        assert_eq!(Value::Array(events), fixture["events"]);
    }

    // The meetings of the example, lent to a session: each action in them is the one the events of the example tell.
    fn lend_the_board_meetings(session: &Session, fixture: &Value) {
        ask(session, &serde_json::json!({"type": "lend", "meetings": fixture["meetings"]}).to_string());
    }

    #[test]
    fn the_board_crosses_as_the_apps_write_and_read_it() {
        let fixture: Value = serde_json::from_str(BOARD).unwrap();
        let requests: Vec<Request> = fixture["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|text| Request::read(&text.to_string()).unwrap())
            .collect();
        let (today, next) = (date!(2026 - 10 - 26), date!(2026 - 10 - 27));
        let ticked = ActionKey { meeting: id("recorded-1"), action: ActionId::new("3").unwrap() };
        let expected = vec![
            Request::Board(Ask { today, lingering: Vec::new() }),
            Request::Board(Ask { today, lingering: vec![ticked] }),
            Request::Board(Ask { today: next, lingering: Vec::new() }),
        ];
        assert_eq!(requests, expected);

        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        lend_the_board_meetings(&session, &fixture);
        for (request, event) in
            fixture["requests"].as_array().unwrap().iter().zip(fixture["events"].as_array().unwrap())
        {
            ask(&session, &request.to_string());
            assert_eq!(app.told().last(), Some(event), "{request}");
        }
    }

    // Asked for in the middle of a recording, it answers and leaves the recording, the meetings and the other events
    // as they were.
    #[test]
    fn a_board_asked_tells_only_the_board_and_changes_nothing_while_a_meeting_is_recorded() {
        let fixture: Value = serde_json::from_str(BOARD).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        lend_the_board_meetings(&session, &fixture);
        ask(&session, "{\"type\":\"start\",\"tracks\":1,\"offsetMinutes\":60}");
        session.hear(0, sound(1_200, 5_000.0, 440.0));
        session.settled();
        let (told, state) = (app.told().len(), app.last_state());
        let before = session.meeting(&id("recorded-1")).unwrap();

        ask(&session, &fixture["requests"][0].to_string());
        let after = app.told();
        assert_eq!(after.len(), told + 1);
        assert_eq!(after.last(), Some(&fixture["events"][0]));
        assert_eq!(app.last_state(), state);
        assert!(session.meeting(&id("recorded-1")).unwrap() == before);
        assert_eq!(state["state"], "recording");
        ask(&session, "{\"type\":\"stop\"}");
        session.settled();
        assert_eq!(app.last_state()["state"], "idle");
    }

    // Four threads tick and untick the actions of the meetings while another asks: each answer is the meetings as they
    // were at one instant, so every action is told once and the counts agree.
    #[test]
    fn a_board_is_one_instant_whatever_the_threads_change() {
        let fixture: Value = serde_json::from_str(BOARD).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let (app, session) = opened(&folder);
        lend_the_board_meetings(&session, &fixture);
        let (meetings, actions) = (["recorded-1", "recorded-1", "recorded-2", "recorded-2"], ["0", "2", "0", "1"]);
        std::thread::scope(|scope| {
            for (meeting, action) in meetings.into_iter().zip(actions) {
                let session = &session;
                scope.spawn(move || {
                    for turn in 0..300 {
                        let edit = serde_json::json!({"type": "edit", "meeting": meeting,
                            "edit": {"type": "setDone", "action": action, "done": turn % 2 == 0}});
                        ask(session, &edit.to_string());
                    }
                });
            }
            for _ in 0..300 {
                ask(&session, &fixture["requests"][1].to_string());
            }
        });
        let boards: Vec<Value> = app.told().into_iter().filter(|event| event["type"] == "board").collect();
        assert_eq!(boards.len(), 300);
        for board in boards {
            let told = |list: &Value| list.as_array().unwrap().len();
            let in_groups: usize =
                board["groups"].as_array().unwrap().iter().map(|group| told(&group["actions"])).sum();
            // Seven actions in the meetings: each is in one list, and `open` is what the lists of the open ones hold.
            assert_eq!(told(&board["toComplete"]) + in_groups + told(&board["done"]), 7, "{board}");
            assert_eq!(board["open"].as_u64().unwrap() as usize, told(&board["toComplete"]) + in_groups, "{board}");
        }
    }

    #[test]
    fn the_models_an_app_hands_the_core_and_how_it_last_ended_cross_as_the_apps_write_and_read_them() {
        let fixture: Value = serde_json::from_str(MODELS).unwrap();
        let requests: Vec<Request> = fixture["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|text| Request::read(&text.to_string()).unwrap())
            .collect();
        assert_eq!(requests, [Cause::Crash, Cause::Memory, Cause::Other].map(Request::Exited));
        // A core that runs whisper, on a phone where the model the example names was never delivered.
        let folder = tempfile::tempdir().unwrap();
        let app = Arc::new(App::default());
        let whisper = crate::engine::compiled::testing::Fake::named("whisper");
        let runtimes = Runtimes::of(vec![whisper]);
        let clock = Box::new(|| utc_datetime!(2026-11-28 8:00));
        let session = Session::open_with(folder.path(), key(1), app.clone(), clock, runtimes).unwrap();
        ask(&session, &fixture["requests"][2].to_string());
        session.offer(Offer::read(&fixture["offer"].to_string()).unwrap(), Lending::answering(&[]));
        assert_eq!(app.told().last(), Some(&fixture["events"][0]));
        assert_eq!(chosen(&session).as_deref(), Some("gateway-transcribe"));
    }

    fn line(at_ms: u64, speaker: Option<&str>, text: &str) -> crate::meeting::TranscriptLine {
        let line = crate::meeting::testing::line(at_ms, text);
        crate::meeting::TranscriptLine { speaker: speaker.map(str::to_owned), ..line }
    }

    // Begun `hour` o'clock on the day of the example, the later the higher in the list, saying `lines`.
    fn saying(name: &str, hour: u8, lines: Vec<crate::meeting::TranscriptLine>) -> Meeting {
        let started_at = utc_datetime!(2026-12-15 0:00) + time::Duration::hours(i64::from(hour));
        Meeting { started_at, offset_minutes: Some(60), transcript: lines, ..meeting(name) }
    }

    fn searched(search: &str, text: &str) -> Request {
        Request::Search(SearchId::try_from(search.to_owned()).unwrap(), Searched::try_from(text.to_owned()).unwrap())
    }

    fn answers(app: &App) -> Vec<Value> {
        app.told().into_iter().filter(|event| event["type"] == "answer").collect()
    }

    #[test]
    fn the_search_crosses_as_the_apps_write_and_read_it() {
        let fixture: Value = serde_json::from_str(SEARCH).unwrap();
        let requests: Vec<Option<Request>> =
            fixture["requests"].as_array().unwrap().iter().map(|request| Request::read(&request.to_string())).collect();
        let question = "Où en est le budget ?";
        assert_eq!(
            requests,
            [
                Some(searched("s-1", "budget")),
                Some(searched("s-2", question)),
                Some(Request::StopSearch),
                Some(Request::Suggest)
            ]
        );

        let folder = tempfile::tempdir().unwrap();
        let lines = vec![
            line(0, Some("1"), "On garde le budget pour le domaine."),
            line(4_000, Some("2"), "Le budget reste à zéro."),
        ];
        kept(&folder, &[saying("recorded-1", 9, lines)]);
        let (app, session) = opened(&folder);
        let sample = saying("sample-1", 8, vec![line(60_000, None, "Budget du serveur : 40 euros par mois.")]);
        session.apply(Request::Meetings(Change::Lend { meetings: vec![sample] }));
        ask(&session, &fixture["requests"][0].to_string());
        assert_eq!(app.told().last(), Some(&fixture["found"]));
        ask(&session, r#"{"type":"search","search":"s-3","text":"zèbre"}"#);
        assert_eq!(app.told().last(), Some(&fixture["nothingFound"]));

        let asking = |search: &str| session.apply(searched(search, question));
        // No engine to answer with yet.
        asking("s-4");
        let engines = r#"[{"kind":"embedding","name":"gateway-embed","remote":true},
            {"kind":"text","name":"gateway-answer","remote":true,"contextTokens":8192,"replyTokens":1024}]"#;
        let lender = Lending::answering(&[
            // The passages of the meeting kept, then the question: the closer to the second passage.
            r#"{"type":"embedded","vectors":[[1.0,0.0],[0.0,1.0]]}"#,
            r#"{"type":"embedded","vectors":[[0.6,0.8]]}"#,
            r#"{"type":"written","text":"Le budget reste à zéro [1].\nFOLLOW-UP: Et la démo ?"}"#,
            r#"{"type":"embedded","vectors":[[0.6,0.8]]}"#,
            r#"{"type":"written","text":"NOTHING"}"#,
        ]);
        session.offer(Offer::read(engines).unwrap(), lender.clone());
        session.settled();
        ask(&session, &fixture["requests"][1].to_string());
        session.settled();
        asking("s-5");
        session.settled();
        // The gateway answers no more.
        asking("s-6");
        session.settled();
        assert_eq!(Value::Array(answers(&app)), fixture["answers"]);
        let asked: Value = serde_json::from_str(&lender.asked()[1].1).unwrap();
        assert_eq!(asked, serde_json::json!({"type": "embed", "texts": [question]}), "the question alone (#180)");
    }

    #[test]
    fn a_search_of_words_reads_every_meeting_but_those_in_the_trash() {
        let folder = tempfile::tempdir().unwrap();
        let budget = || vec![line(0, None, "Le budget.")];
        let being_heard = Meeting { transcribed_ms: Some(30_000), ..saying("recorded-2", 10, budget()) };
        let mut retyped = saying("recorded-3", 11, vec![line(0, None, "Le budjet.")]);
        retyped.edited.lines.insert(0, "Le budget.".into());
        kept(&folder, &[saying("recorded-1", 9, budget()), being_heard, retyped, saying("recorded-4", 12, budget())]);
        let (app, session) = opened(&folder);
        session.apply(Request::Meetings(Change::Lend { meetings: vec![saying("sample-1", 8, budget())] }));
        ask(&session, r#"{"type":"organise","change":{"type":"trash","meetings":["recorded-4"]}}"#);
        session.apply(searched("s-1", "BUDGET"));
        let found = app.told().pop().unwrap();
        let meetings: Vec<&Value> =
            found["meetings"].as_array().unwrap().iter().map(|found| &found["meeting"]).collect();
        assert_eq!(meetings, ["recorded-3", "recorded-2", "recorded-1", "sample-1"]);
        assert_eq!(found["count"], 4);
    }

    #[test]
    fn the_words_offered_are_the_users_own_as_the_apps_read_them() {
        let fixture: Value = serde_json::from_str(SEARCH).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let said = vec![
            line(0, Some("1"), "Le budget de la démo."),
            line(4_000, Some("2"), "Le budget du registre RGPD."),
            line(8_000, Some("1"), "Le RGPD et le budget."),
            line(12_000, None, "La démo, le RGPD et le budget."),
        ];
        let trashed = vec![line(0, None, "La maquette, la maquette, la maquette.")];
        kept(&folder, &[saying("recorded-1", 9, said), saying("recorded-2", 10, trashed)]);
        let (app, session) = opened(&folder);
        let sample = vec![line(0, None, "Le contrat, le contrat, le contrat.")];
        session.apply(Request::Meetings(Change::Lend { meetings: vec![saying("sample-1", 11, sample.clone())] }));
        ask(&session, r#"{"type":"organise","change":{"type":"trash","meetings":["recorded-2"]}}"#);
        ask(&session, &fixture["requests"][3].to_string());
        assert_eq!(app.told().last(), Some(&fixture["suggestions"]), "neither the sample nor the trash");

        // The samples alone: the user said nothing yet.
        let empty = tempfile::tempdir().unwrap();
        let (app, session) = opened(&empty);
        session.apply(Request::Meetings(Change::Lend { meetings: vec![saying("sample-1", 11, sample)] }));
        session.apply(Request::Suggest);
        assert_eq!(app.told().last(), Some(&fixture["noSuggestions"]));
    }

    #[test]
    fn each_word_offered_finds_the_lines_it_came_from() {
        let folder = tempfile::tempdir().unwrap();
        let said = vec![
            line(0, None, "Les tests de l'appli passent par l'e-mail."),
            line(4_000, None, "Un test de l'Appli, puis un e-mail aux clients."),
            line(8_000, None, "Le client du CHU attend l'e-mail du CHU."),
        ];
        kept(&folder, &[saying("recorded-1", 9, said)]);
        let (app, session) = opened(&folder);
        session.apply(Request::Suggest);
        let offered = app.told().last().unwrap()["words"].clone();
        assert_eq!(offered, serde_json::json!(["mail", "appli", "CHU", "client", "test"]));
        for word in offered.as_array().unwrap() {
            session.apply(searched("s-1", word.as_str().unwrap()));
            let found = app.told().last().unwrap().clone();
            assert!(found["count"].as_u64().unwrap() >= 1, "{word} finds nothing");
        }
    }

    #[test]
    fn the_words_offered_follow_every_change_of_the_lines_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let said = vec![line(0, None, "Le budget, le budget."), line(4_000, None, "Le devis, le devis, le devis.")];
        kept(&folder, &[saying("recorded-1", 9, said)]);
        let (app, session) = opened(&folder);
        let offered = |request: &str| {
            ask(&session, request);
            session.apply(Request::Suggest);
            app.told().last().unwrap()["words"].clone()
        };
        let edit = |edit: Value| serde_json::json!({"type": "edit", "meeting": "recorded-1", "edit": edit}).to_string();
        let organise = |change: &str| {
            serde_json::json!({"type": "organise", "change": {"type": change, "meetings": ["recorded-1"]}}).to_string()
        };
        assert_eq!(offered(r#"{"type":"board","today":"2026-12-16"}"#), serde_json::json!(["devis", "budget"]));
        assert_eq!(
            offered(&edit(serde_json::json!({"type": "rename", "title": "Point devis"}))),
            serde_json::json!(["devis", "budget"])
        );
        assert_eq!(
            offered(&edit(serde_json::json!({"type": "retypeLine", "atMs": 4_000, "text": "Rien."}))),
            serde_json::json!(["budget"])
        );
        assert_eq!(offered(&organise("trash")), serde_json::json!([]));
        assert_eq!(offered(&organise("restore")), serde_json::json!(["budget"]));
        assert_eq!(offered(r#"{"type":"delete","meetings":["recorded-1"]}"#), serde_json::json!([]));
    }

    #[test]
    fn a_search_is_named_and_bounded_or_refused() {
        let search = |search: &str, text: &str| {
            serde_json::json!({"type": "search", "search": search, "text": text}).to_string()
        };
        assert!(Request::read(&search(&"s".repeat(64), &"é".repeat(1_000))).is_some());
        for unsound in [
            search("", "budget"),
            search(&"s".repeat(65), "budget"),
            search("s\n1", "budget"),
            search("s-1", &"é".repeat(1_001)),
            r#"{"type":"search","search":"s-1"}"#.into(),
            r#"{"type":"search","text":"budget"}"#.into(),
            r#"{"type":"search","search":7,"text":"budget"}"#.into(),
        ] {
            assert_eq!(Request::read(&unsound), None, "{unsound}");
        }
    }

    #[test]
    fn every_change_the_apps_write_is_still_a_request() {
        let changes: Vec<Value> = serde_json::from_str(CHANGES).unwrap();
        for change in changes {
            let read = serde_json::from_value(change.clone()).unwrap();
            assert_eq!(Request::read(&change.to_string()), Some(Request::Meetings(read)));
        }
    }

    #[test]
    fn a_damaged_request_is_refused_or_read() {
        let recorder: Value = serde_json::from_str(RECORDER).unwrap();
        let changes: Vec<Value> = serde_json::from_str(CHANGES).unwrap();
        let settings: Value = serde_json::from_str(SETTINGS).unwrap();
        let board: Value = serde_json::from_str(BOARD).unwrap();
        let requests = recorder["requests"].as_array().unwrap().iter().chain(&changes);
        let requests = requests.chain(settings["requests"].as_array().unwrap());
        let requests = requests.chain(board["requests"].as_array().unwrap());
        let models: Value = serde_json::from_str(MODELS).unwrap();
        let requests = requests.chain(models["requests"].as_array().unwrap());
        let search: Value = serde_json::from_str(SEARCH).unwrap();
        let requests = requests.chain(search["requests"].as_array().unwrap());
        let texts: Vec<String> = requests.map(Value::to_string).collect();
        let good: Vec<&[u8]> = texts.iter().map(String::as_bytes).collect();
        each_damaged(&good, 2_000, |text| {
            let _ = Request::read(&String::from_utf8_lossy(text));
        });
    }

    #[test]
    fn what_is_neither_a_command_nor_a_change_is_refused() {
        for text in [
            "",
            "{}",
            "{\"type\":\"start\"}",
            "{\"type\":\"start\",\"tracks\":256,\"offsetMinutes\":0}",
            "{\"type\":\"cut\",\"problem\":\"storage2\"}",
            "{\"type\":\"begin\",\"id\":\"recorded-1\",\"startedAt\":\"2026-11-11T07:00:00Z\",\"offsetMinutes\":60}",
            "{\"type\":\"forget\",\"meetings\":[]}",
            "{\"type\":\"heard\",\"meeting\":\"recorded-1\",\"lines\":[],\"fromMs\":0,\"untilMs\":null}",
            "{\"type\":\"settings\",\"keepAudio\":\"fortnight\"}",
            "{\"type\":\"settings\",\"keepAudio\":30}",
            "{\"type\":\"setting\",\"keepAudio\":\"day\"}",
            "{\"type\":\"board\"}",
            "{\"type\":\"board\",\"today\":null}",
            "{\"type\":\"board\",\"today\":\"2026-02-30\"}",
            "{\"type\":\"board\",\"today\":\"26/10/2026\"}",
            "{\"type\":\"board\",\"today\":\"2026-10-26\",\"lingering\":[{\"meeting\":\"../x\",\"action\":\"1\"}]}",
            "{\"type\":\"boards\",\"today\":\"2026-10-26\"}",
            "{\"type\":\"exited\"}",
            "{\"type\":\"exited\",\"cause\":\"swiped\"}",
            "{\"type\":\"exited\",\"cause\":null}",
            "{\"type\":\"exited\"}",
            "{\"type\":\"exited\",\"cause\":\"swiped\"}",
            "{\"type\":\"exited\",\"cause\":null}",
        ] {
            assert_eq!(Request::read(text), None, "{text}");
        }
    }
}
