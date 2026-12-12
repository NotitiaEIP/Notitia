use std::fmt;
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use notitia::{AudioError, Event, LibraryError, Listener, MeetingId, Request, Session};
use serde::Serialize;
use serde_json::{Value, json};

use crate::keystore::{self, NoKey, SystemVault, Vault};
use crate::link::{self, Link};
use crate::mic::{self, Cut, Mic, Sink};
use crate::models::{Models, Wanted};
use crate::organisation::{self, OrganisationError, Store};

// What the window gets from the core, one line of JSON at a time, as the phones get it (docs/adr/0004-pont-json.md).
pub type Emit = Arc<dyn Fn(String) + Send + Sync>;

// Holds the microphone while it is heard. Dropping it closes it.
pub trait Hearing: Send {}

impl Hearing for Mic {}

// Where the sound comes from: the microphone of the system, or a stand-in in the tests.
pub trait Source: Send + Sync {
    fn open(&self, wanted: Option<&str>, sink: Arc<dyn Sink>) -> Result<Box<dyn Hearing>, Cut>;
    fn names(&self) -> Vec<String>;
}

struct SystemMic;

impl Source for SystemMic {
    fn open(&self, wanted: Option<&str>, sink: Arc<dyn Sink>) -> Result<Box<dyn Hearing>, Cut> {
        Ok(Box::new(Mic::open(wanted, sink)?))
    }

    fn names(&self) -> Vec<String> {
        mic::names()
    }
}

// Why a call is refused. Only a code leaves: nothing a meeting holds ever rides on an error (product rule 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    // Not a request the core knows, or one that is not for this call: a fault of the window.
    Invalid,
    NotFound,
    Unreadable,
    // No key, another key, or a file changed since it was sealed.
    Locked,
    // The meeting has no audio: never recorded, or deleted since.
    Absent,
    // Another Notitia keeps the folder of the app.
    Busy,
    // No local network to link a device on.
    Offline,
    Failed,
}

impl Refusal {
    pub fn code(self) -> &'static str {
        match self {
            Refusal::Invalid => "invalid",
            Refusal::NotFound => "not_found",
            Refusal::Unreadable => "unreadable",
            Refusal::Locked => "locked",
            Refusal::Absent => "absent",
            Refusal::Busy => "busy",
            Refusal::Offline => "offline",
            Refusal::Failed => "failed",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl From<OrganisationError> for Refusal {
    fn from(error: OrganisationError) -> Self {
        match error {
            OrganisationError::Invalid => Refusal::Invalid,
            OrganisationError::Locked => Refusal::Locked,
            OrganisationError::Failed => Refusal::Failed,
        }
    }
}

impl From<LibraryError> for Refusal {
    fn from(error: LibraryError) -> Self {
        match error {
            LibraryError::NotFound => Refusal::NotFound,
            LibraryError::Unreadable => Refusal::Unreadable,
            LibraryError::Busy => Refusal::Busy,
        }
    }
}

impl From<AudioError> for Refusal {
    fn from(error: AudioError) -> Self {
        match error {
            AudioError::Absent => Refusal::Absent,
            AudioError::Locked => Refusal::Locked,
            _ => Refusal::Unreadable,
        }
    }
}

// What the settings show of the installation.
#[derive(Serialize)]
pub struct Info {
    pub version: &'static str,
    pub directory: String,
    // "ready", or "vault" when the vault of the system does not answer.
    pub key: &'static str,
    // The model the settings ask for while the core tells it missing: which file, and where it goes.
    pub model: Option<Wanted>,
}

impl Info {
    pub fn json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

// What the recorder said last.
#[derive(Default)]
struct Said {
    state: Mutex<String>,
}

// Relays the events, and lets the microphone go as soon as the recorder is no longer recording: a recording that was
// cut, or failed, or whose meeting was deleted, must not leave the light of the system on.
struct Relay {
    emit: Emit,
    mic: Arc<Mutex<Option<Box<dyn Hearing>>>>,
    said: Arc<Said>,
    organisation: Arc<Mutex<Store>>,
}

impl Listener for Relay {
    fn on_event(&self, event: &Event) {
        let Some(json) = event.json() else { return };
        if json.starts_with(r#"{"type":"recorder""#) {
            let state = serde_json::from_str::<Value>(&json).ok();
            let state = state.as_ref().and_then(|state| state["state"].as_str()).unwrap_or_default().to_owned();
            // A pause is left to its own call, which has shut the microphone already: the resume that follows may
            // have opened another before this reaches here.
            if matches!(state.as_str(), "idle" | "interrupted" | "failed") {
                *held(&self.mic) = None;
            }
            *held(&self.said.state) = state;
        }
        let removed = removed(&json);
        (self.emit)(json);
        // The core has deleted these: the organisation lets go of them too, and the window is told.
        if !removed.is_empty() {
            let mut store = held(&self.organisation);
            if store.forget(&removed) == Ok(true) {
                (self.emit)(store.event());
            }
        }
    }
}

// The identifiers a `removed` event names.
fn removed(json: &str) -> Vec<String> {
    if !json.starts_with(r#"{"type":"removed""#) {
        return Vec::new();
    }
    let event = serde_json::from_str::<Value>(json).ok();
    let ids = event.as_ref().and_then(|event| event["meetings"].as_array());
    ids.map(|ids| ids.iter().filter_map(|id| id.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

// The microphone's way into the core, and back to it when the microphone fails.
struct Feed(Arc<Session>);

impl Sink for Feed {
    fn sound(&self, pcm: Vec<u8>) {
        self.0.hear(0, pcm);
    }

    fn lost(&self, cut: Cut) {
        ask(&self.0, json!({"type": "cut", "problem": cut.code()}));
    }
}

fn ask(session: &Session, request: Value) {
    if let Some(request) = Request::read(&request.to_string()) {
        session.apply(request);
    }
}

pub struct Desktop {
    // First, so that its connections are cut and let go of the session before anything else closes.
    link: Link,
    emit: Emit,
    // Before the session, so dropped first: the microphone is closed before the core it feeds.
    mic: Arc<Mutex<Option<Box<dyn Hearing>>>>,
    source: Box<dyn Source>,
    chosen: Mutex<Option<String>>,
    said: Arc<Said>,
    organisation: Arc<Mutex<Store>>,
    session: Arc<Session>,
    models: Models,
    directory: PathBuf,
    key: Result<(), NoKey>,
    // Last, so let go once everything above is closed.
    _held: Option<File>,
}

// How long a reopening waits for the calls under way to let go of the app before: a call holds it for milliseconds,
// a recording being written or a model being stopped for a few seconds.
const LETTING_GO: Duration = Duration::from_secs(10);

// Taken before anything is read or written, the vault included: a second Notitia on the same folder would draw a key
// of its own at a first launch, and write over the organisation of the first. The system lets it go when the process
// ends, crashed or not. A system that keeps no lock opens as before, unguarded. Tried for half a second, as the core
// tries its own (core/src/library/store.rs): a program started meanwhile, a process of WebKit say, holds a copy of the
// lock from its fork to its exec.
fn hold(root: &Path) -> Result<Option<File>, Refusal> {
    let Ok(file) = File::options().read(true).write(true).create(true).truncate(false).open(root.join("lock")) else {
        return Ok(None);
    };
    for _ in 0..50 {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(10)),
            Err(TryLockError::Error(_)) => return Ok(None),
        }
    }
    Err(Refusal::Busy)
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A thread that panicked left the value as it was: the call goes on with it, for a recording must not end there.
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Desktop {
    // `root` holds everything the app keeps: the meetings of the core in `meetings/`, and the file of the organisation.
    // `bundled`: the folder of the models the installer brought.
    pub fn open(root: &Path, bundled: Option<PathBuf>, emit: Emit) -> Result<Self, Refusal> {
        Self::open_with(root, bundled, &SystemVault, Box::new(SystemMic), emit)
    }

    pub fn open_with(
        root: &Path,
        bundled: Option<PathBuf>,
        vault: &dyn Vault,
        source: Box<dyn Source>,
        emit: Emit,
    ) -> Result<Self, Refusal> {
        let directory = root.join("meetings");
        fs::create_dir_all(&directory).map_err(|_| Refusal::Unreadable)?;
        let lock = hold(root)?;
        let material = keystore::load_or_create(vault, now_ms());
        let key = material.as_ref().ok().and_then(|material| material.key());
        let status = if key.is_some() { Ok(()) } else { Err(NoKey::Vault) };
        let organisation = Arc::new(Mutex::new(Store::open(
            &root.join("organisation.seal"),
            material.as_ref().ok().map(|material| material.bytes()),
        )));
        let mic: Arc<Mutex<Option<Box<dyn Hearing>>>> = Arc::default();
        let said = Arc::new(Said::default());
        let listener = Arc::new(Relay {
            emit: emit.clone(),
            mic: mic.clone(),
            said: said.clone(),
            organisation: organisation.clone(),
        });
        // Without a key the core only reads: a change stays in memory, told as `unsaved`, and nothing is recorded
        // (docs/adr/0014-reunions-scellees.md, point 6).
        let session = Arc::new(Session::open(&directory, key, listener).map_err(Refusal::from)?);
        let models = Models::new(root, bundled);
        models.offer(&session);
        emit(held(&organisation).event());
        Ok(Self {
            link: Link::new(session.clone(), emit.clone()),
            emit,
            mic,
            source,
            chosen: Mutex::new(None),
            said,
            organisation,
            session,
            models,
            directory: root.to_path_buf(),
            key: status,
            _held: lock,
        })
    }

    // Once the calls under way have let go of it, so that the app opened next finds its folder free. Past LETTING_GO,
    // the last of them closes it, and the next opening is told `busy` meanwhile.
    pub fn close(mut desktop: Arc<Self>) {
        for _ in 0..LETTING_GO.as_millis() / 10 {
            match Arc::try_unwrap(desktop) {
                Ok(_closed) => return,
                Err(shared) => desktop = shared,
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn info(&self) -> Info {
        Info {
            version: env!("CARGO_PKG_VERSION"),
            directory: self.directory.display().to_string(),
            key: self.key.err().map_or("ready", NoKey::code),
            model: self.models.wanted(),
        }
    }

    // The models offered again: once a file is put in place by hand, or after one failed to load for lack of memory.
    // One that took the app down stays refused until the app or its file changes (docs/adr/0018-modeles-du-coeur.md).
    pub fn retry(&self) {
        self.models.offer(&self.session);
    }

    // A change to the meetings (a title, an action, a deletion), a linked device forgotten, or the conflicts of a meeting
    // read. The recorder has its own calls, below.
    pub fn apply(&self, request: &str) -> Result<(), Refusal> {
        match Request::read(request) {
            Some(request @ (Request::Meetings(_) | Request::ForgetDevice(_) | Request::DismissConflicts(_))) => {
                self.session.apply(request);
                Ok(())
            }
            _ => Err(Refusal::Invalid),
        }
    }

    // A change to what the app keeps about the meetings: folders, tags, pins, the trash, and what the user retyped.
    pub fn organise(&self, change: &str) -> Result<(), Refusal> {
        let change: organisation::Change = serde_json::from_str(change).map_err(|_| Refusal::Invalid)?;
        let outcome = {
            let mut store = held(&self.organisation);
            let outcome = store.apply(change, now())?;
            (self.emit)(store.event());
            outcome
        };
        self.delete(&outcome.delete);
        Ok(())
    }

    // Once at launch and every hour: what has been thirty days in the trash is deleted, audio included, and the core
    // erases each audio that has stayed as long as the user chose. The core has no clock of its own: without this
    // call it erases nothing (docs/adr/0015-audio-30-jours.md, point 2, and 0016, point 8).
    pub fn maintain(&self) {
        let due = held(&self.organisation).organisation.due(now());
        self.delete(&due);
        ask(&self.session, json!({"type": "tidy"}));
    }

    // Outside the lock of the organisation, which the `removed` event that answers needs.
    fn delete(&self, meetings: &[String]) {
        if !meetings.is_empty() {
            ask(&self.session, json!({"type": "delete", "meetings": meetings}));
        }
    }

    // The QR a phone scans to link to this computer (docs/adr/0020-lien-entre-appareils.md, rule 21). This computer
    // listens for it on the local network while it lives, 5 minutes at most, and tells the end of each connection as
    // a `connection` event. `fallback` names the computer when its system does not. `Offline` with no local network,
    // `Locked` when the core cannot link now.
    pub fn invite(&self, fallback: &str) -> Result<String, Refusal> {
        self.link.invite(&link::computer_name(fallback))
    }

    // The QR is no longer shown: nothing more is accepted, and a connection under way goes on.
    pub fn stop_inviting(&self) {
        self.link.stop();
    }

    pub fn meeting(&self, id: &str) -> Result<String, Refusal> {
        let id = MeetingId::new(id).map_err(|_| Refusal::Invalid)?;
        self.session.meeting(&id)?.json().ok_or(Refusal::Failed)
    }

    // 16-bit little-endian at 16 kHz, one channel, at most a minute.
    pub fn sound(&self, id: &str, from_ms: u64, length_ms: u64) -> Result<Vec<u8>, Refusal> {
        let id = MeetingId::new(id).map_err(|_| Refusal::Invalid)?;
        let heard = self.session.sound(&id, from_ms, length_ms)?;
        Ok(heard.into_iter().flat_map(i16::to_le_bytes).collect())
    }

    pub fn microphones(&self) -> Vec<String> {
        self.source.names()
    }

    pub fn start(&self, offset_minutes: i16, device: Option<String>) {
        // What the recorder was asked before is told before this reads its state.
        self.flush();
        let mut mic = held(&self.mic);
        // A recording under way, paused or cut included, is taken up with `resume`, not started again.
        if mic.is_some() || matches!(held(&self.said.state).as_str(), "recording" | "paused" | "interrupted") {
            return;
        }
        *held(&self.chosen) = device;
        ask(&self.session, json!({"type": "start", "tracks": 1, "offsetMinutes": offset_minutes}));
        // Without a key the core has already failed the recording: the microphone stays shut.
        if self.key.is_ok() {
            self.listen(&mut mic);
        }
    }

    // `pause`, `resume`, `stop` or `dismiss`. The microphone is shut on a pause as on a stop: a meeting paused is not
    // listened to, and the light of the system says so.
    pub fn recording(&self, command: &str) -> Result<(), Refusal> {
        match command {
            "pause" | "dismiss" => {
                let mut mic = held(&self.mic);
                *mic = None;
                ask(&self.session, json!({"type": command}));
            }
            "stop" => {
                {
                    let mut mic = held(&self.mic);
                    *mic = None;
                    ask(&self.session, json!({"type": "stop"}));
                }
                // Outside the lock its event needs: a start that follows must not meet the end of this recording,
                // which would shut the microphone it opens.
                self.flush();
            }
            "resume" => {
                let mut mic = held(&self.mic);
                *mic = None;
                ask(&self.session, json!({"type": "resume"}));
                self.listen(&mut mic);
            }
            _ => return Err(Refusal::Invalid),
        }
        Ok(())
    }

    // Returns once the recorder has done what it was asked and told it: a deletion of no meeting at all, which waits for
    // the recorder and the pipeline to let go and changes nothing. Never called with the lock of the microphone, which
    // the events it waits for may need.
    fn flush(&self) {
        if let Some(request) = Request::read(r#"{"type":"delete","meetings":[]}"#) {
            self.session.apply(request);
        }
    }

    fn listen(&self, mic: &mut Option<Box<dyn Hearing>>) {
        let chosen = held(&self.chosen).clone();
        match self.source.open(chosen.as_deref(), Arc::new(Feed(self.session.clone()))) {
            Ok(opened) => *mic = Some(opened),
            Err(cut) => ask(&self.session, json!({"type": "cut", "problem": cut.code()})),
        }
    }

    #[cfg(test)]
    fn link_live(&self) -> bool {
        self.link.live()
    }

    #[cfg(test)]
    fn settled(&self) {
        self.session.settled();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use tempfile::TempDir;

    use super::*;
    use crate::keystore::VaultError;

    #[derive(Default)]
    struct Memory(RefCell<BTreeMap<String, Vec<u8>>>);

    // Only the thread that opens the desktop touches the vault.
    impl Vault for Memory {
        fn read(&self, account: &str) -> Result<Option<Vec<u8>>, VaultError> {
            Ok(self.0.borrow().get(account).cloned())
        }

        fn write(&self, account: &str, secret: &[u8]) -> Result<(), VaultError> {
            self.0.borrow_mut().insert(account.to_owned(), secret.to_vec());
            Ok(())
        }
    }

    struct Closed;

    impl Vault for Closed {
        fn read(&self, _: &str) -> Result<Option<Vec<u8>>, VaultError> {
            Err(VaultError::Unavailable)
        }

        fn write(&self, _: &str, _: &[u8]) -> Result<(), VaultError> {
            Err(VaultError::Unavailable)
        }
    }

    // A microphone that gives what the test pushes.
    #[derive(Default)]
    struct Pushed {
        sink: Mutex<Option<Arc<dyn Sink>>>,
        refuses: Option<Cut>,
        opened: Mutex<u32>,
    }

    struct Guard(Arc<Pushed>);

    impl Hearing for Guard {}

    impl Drop for Guard {
        fn drop(&mut self) {
            *self.0.sink.lock().unwrap() = None;
        }
    }

    struct Fake(Arc<Pushed>);

    impl Source for Fake {
        fn open(&self, _: Option<&str>, sink: Arc<dyn Sink>) -> Result<Box<dyn Hearing>, Cut> {
            if let Some(cut) = self.0.refuses {
                return Err(cut);
            }
            *self.0.sink.lock().unwrap() = Some(sink);
            *self.0.opened.lock().unwrap() += 1;
            Ok(Box::new(Guard(self.0.clone())))
        }

        fn names(&self) -> Vec<String> {
            vec!["Micro de test".into()]
        }
    }

    impl Pushed {
        fn open(&self) -> bool {
            self.sink.lock().unwrap().is_some()
        }

        // A second of a tone, as the microphone would give it.
        fn say(&self, seconds: usize) {
            let sink = self.sink.lock().unwrap().clone().unwrap();
            for second in 0..seconds {
                for tenth in 0..10 {
                    let at = (second * 10 + tenth) * 1_600;
                    let pcm: Vec<u8> = (at..at + 1_600)
                        .map(|n| ((f64::from(n as u32) * 0.2).sin() * 8_000.0) as i16)
                        .flat_map(i16::to_le_bytes)
                        .collect();
                    sink.sound(pcm);
                }
            }
        }
    }

    struct Opened {
        // Held for the files.
        _folder: TempDir,
        desktop: Desktop,
        told: Arc<Mutex<Vec<Value>>>,
        mic: Arc<Pushed>,
    }

    // A meeting written by the phone, as the core keeps it: the same file the core's own tests read.
    const WRITTEN: &str = include_str!("../../../core/tests/fixtures/meeting-v2.notitia");
    const ID: &str = "recorded-1";

    fn open_on(folder: &Path) -> Result<Desktop, Refusal> {
        open_with_vault(folder, &Memory::default())
    }

    fn open_with_vault(folder: &Path, vault: &dyn Vault) -> Result<Desktop, Refusal> {
        Desktop::open_with(folder, None, vault, Box::new(Fake(Arc::default())), Arc::new(|_| {}))
    }

    #[test]
    fn a_second_notitia_on_the_same_folder_is_refused_until_the_first_closes() {
        let app = opened();
        let folder = app._folder.path().to_path_buf();
        // A vault where no key is kept yet, as at a first launch: the second must not draw one over the first's.
        let vault = Memory::default();
        assert_eq!(open_with_vault(&folder, &vault).err(), Some(Refusal::Busy));
        assert!(vault.0.borrow().is_empty(), "the second Notitia wrote in the vault");
        let Opened { _folder, desktop, .. } = app;
        drop(desktop);
        assert!(open_on(&folder).is_ok());
    }

    #[test]
    fn closing_waits_for_a_call_under_way_then_frees_the_folder() {
        let app = opened();
        let Opened { _folder: folder, desktop, .. } = app;
        let desktop = Arc::new(desktop);
        let call = desktop.clone();
        let calling = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            call.microphones()
        });
        Desktop::close(desktop);
        assert!(open_on(folder.path()).is_ok(), "opened while the call held the first one");
        calling.join().unwrap();
    }

    fn opened_in(vault: &dyn Vault, mic: Arc<Pushed>, meetings: &[(&str, &str)]) -> Opened {
        let folder = TempDir::new().unwrap();
        fs::create_dir_all(folder.path().join("meetings")).unwrap();
        for (id, file) in meetings {
            fs::write(folder.path().join("meetings").join(format!("{id}.notitia")), file).unwrap();
        }
        let told: Arc<Mutex<Vec<Value>>> = Arc::default();
        let into = told.clone();
        let emit: Emit = Arc::new(move |event| into.lock().unwrap().push(serde_json::from_str(&event).unwrap()));
        let desktop = Desktop::open_with(folder.path(), None, vault, Box::new(Fake(mic.clone())), emit).unwrap();
        Opened { _folder: folder, desktop, told, mic }
    }

    fn opened_with(vault: &dyn Vault, mic: Arc<Pushed>) -> Opened {
        opened_in(vault, mic, &[])
    }

    fn opened() -> Opened {
        opened_with(&Memory::default(), Arc::default())
    }

    impl Opened {
        fn state(&self) -> Value {
            self.desktop.settled();
            let told = self.told.lock().unwrap();
            told.iter().rev().find(|event| event["type"] == "recorder").cloned().unwrap_or(Value::Null)
        }

        // As the window keeps them: the list, then each change in its place.
        fn meetings(&self) -> Vec<Value> {
            self.desktop.settled();
            let mut meetings: Vec<Value> = Vec::new();
            for event in self.told.lock().unwrap().iter() {
                match event["type"].as_str() {
                    Some("listed") => meetings = event["meetings"].as_array().cloned().unwrap_or_default(),
                    Some("changed") => {
                        meetings.retain(|known| known["id"] != event["meeting"]["id"]);
                        meetings.push(event["meeting"].clone());
                    }
                    Some("removed") => meetings
                        .retain(|known| !event["meetings"].as_array().is_some_and(|gone| gone.contains(&known["id"]))),
                    _ => {}
                }
            }
            meetings
        }
    }

    #[test]
    fn opening_lists_the_meetings_and_names_the_engines() {
        let app = opened();
        let types: Vec<String> =
            app.told.lock().unwrap().iter().map(|event| event["type"].as_str().unwrap_or("").to_owned()).collect();
        assert!(types.contains(&"listed".to_owned()), "{types:?}");
        assert!(types.contains(&"engines".to_owned()), "{types:?}");
        assert_eq!(app.desktop.info().key, "ready");
    }

    #[test]
    fn a_meeting_is_recorded_from_the_first_sound_to_the_stop() {
        let app = opened();
        app.desktop.start(60, None);
        assert!(app.mic.open());
        assert_eq!(app.state()["state"], "recording");

        app.mic.say(3);
        assert!(app.state()["recordedMs"].as_u64().unwrap_or(0) >= 2_000, "{}", app.state());
        assert!(app.state()["meeting"].is_string());

        app.desktop.recording("stop").unwrap();
        assert_eq!(app.state()["state"], "idle");
        assert!(!app.mic.open(), "the microphone stays open after the stop");
        let meetings = app.meetings();
        assert_eq!(meetings.len(), 1);
        let id = meetings[0]["id"].as_str().unwrap().to_owned();
        assert!(app.desktop.meeting(&id).unwrap().contains(&id));
        let heard = app.desktop.sound(&id, 0, 1_000).unwrap();
        assert_eq!(heard.len(), 32_000);
    }

    #[test]
    fn a_pause_closes_the_microphone_and_a_resume_opens_it_again() {
        let app = opened();
        app.desktop.start(0, None);
        app.mic.say(1);
        app.desktop.recording("pause").unwrap();
        assert_eq!(app.state()["state"], "paused");
        assert!(!app.mic.open());
        app.desktop.recording("resume").unwrap();
        assert_eq!(app.state()["state"], "recording");
        assert!(app.mic.open());
        assert_eq!(*app.mic.opened.lock().unwrap(), 2);
    }

    #[test]
    fn a_second_start_does_not_open_a_second_microphone() {
        let app = opened();
        app.desktop.start(0, None);
        app.desktop.start(0, None);
        assert_eq!(*app.mic.opened.lock().unwrap(), 1);
    }

    #[test]
    fn a_start_right_after_a_stop_keeps_its_microphone() {
        let app = opened();
        for _ in 0..40 {
            app.desktop.start(0, None);
            assert!(app.mic.open());
            app.desktop.recording("stop").unwrap();
            assert!(!app.mic.open());
        }
        app.desktop.start(0, None);
        app.desktop.settled();
        assert!(app.mic.open(), "the end of the last recording shut the microphone of this one");
        assert_eq!(app.state()["state"], "recording");
    }

    #[test]
    fn a_start_while_a_recording_is_paused_does_not_open_the_microphone() {
        let app = opened();
        app.desktop.start(0, None);
        app.mic.say(1);
        app.desktop.recording("pause").unwrap();
        app.desktop.settled();
        app.desktop.start(0, None);
        assert!(!app.mic.open());
    }

    #[test]
    fn a_microphone_the_system_refuses_fails_the_recording() {
        let mic = Arc::new(Pushed { refuses: Some(Cut::Denied), ..Pushed::default() });
        let app = opened_with(&Memory::default(), mic);
        app.desktop.start(0, None);
        let state = app.state();
        assert_eq!(state["state"], "failed");
        assert_eq!(state["problem"], "denied");
        assert!(app.meetings().is_empty());
        app.desktop.recording("dismiss").unwrap();
        assert_eq!(app.state()["state"], "idle");
    }

    #[test]
    fn a_microphone_that_goes_away_mid_meeting_interrupts_it_and_is_let_go() {
        let app = opened();
        app.desktop.start(0, None);
        app.mic.say(1);
        let sink = app.mic.sink.lock().unwrap().clone().unwrap();
        sink.lost(Cut::Unavailable);
        assert_eq!(app.state()["state"], "interrupted");
        assert!(!app.mic.open(), "the light of the system stays on");
    }

    #[test]
    fn without_a_key_nothing_is_recorded_and_the_microphone_stays_shut() {
        let app = opened_with(&Closed, Arc::default());
        assert_eq!(app.desktop.info().key, "vault");
        app.desktop.start(0, None);
        let state = app.state();
        assert_eq!((state["state"].as_str(), state["problem"].as_str()), (Some("failed"), Some("storage")));
        assert_eq!(*app.mic.opened.lock().unwrap(), 0);
    }

    #[test]
    fn the_window_cannot_start_the_recorder_through_the_meetings() {
        let app = opened();
        assert_eq!(app.desktop.apply(r#"{"type":"start","tracks":1,"offsetMinutes":0}"#), Err(Refusal::Invalid));
        assert_eq!(app.desktop.apply("not json"), Err(Refusal::Invalid));
        assert_eq!(app.desktop.recording("explode"), Err(Refusal::Invalid));
        assert_eq!(app.desktop.meeting("../etc/passwd"), Err(Refusal::Invalid));
        assert_eq!(app.desktop.meeting("nobody"), Err(Refusal::NotFound));
    }

    impl Opened {
        fn organisation(&self) -> Value {
            self.desktop.settled();
            let told = self.told.lock().unwrap();
            told.iter().rev().find(|event| event["type"] == "organisation").cloned().unwrap_or(Value::Null)
        }
    }

    impl Opened {
        fn engines(&self) -> Value {
            self.desktop.settled();
            let told = self.told.lock().unwrap();
            told.iter().rev().find(|event| event["type"] == "engines").cloned().unwrap_or(Value::Null)
        }

        fn models(&self) -> PathBuf {
            self._folder.path().join("models")
        }
    }

    #[test]
    fn the_preferred_model_is_offered_even_absent_and_the_settings_say_where_it_goes() {
        let app = opened();
        let engines = app.engines();
        assert_eq!(engines["speech"], json!([]));
        assert_eq!(engines["refused"], json!([{"name": "whisper-small-q8_0", "why": "missing"}]));
        let info: Value = serde_json::from_str(&app.desktop.info().json()).unwrap();
        let wanted =
            json!({"folder": app.models().display().to_string(), "file": "ggml-small-q8_0.bin", "bytes": 264_464_607});
        assert_eq!(info["model"], wanted);
        assert!(app.models().is_dir());
    }

    #[test]
    fn a_file_put_in_place_is_looked_at_once_asked_and_one_that_is_no_model_is_refused() {
        let app = opened();
        fs::write(app.models().join("ggml-small-q8_0.bin"), b"not a model").unwrap();
        assert_eq!(app.engines()["refused"][0]["why"], "missing", "looked at once asked, not before");
        app.desktop.retry();
        assert_eq!(app.engines()["refused"], json!([{"name": "whisper-small-q8_0", "why": "unreadable"}]));
    }

    #[test]
    fn only_the_models_found_are_offered_the_preferred_first() {
        let app = opened();
        for file in ["ggml-large-v3-turbo-q5_0.bin", "ggml-small-q5_1.bin", "ggml-unknown.bin"] {
            fs::write(app.models().join(file), b"not a model").unwrap();
        }
        app.desktop.retry();
        let refused = json!([
            {"name": "whisper-small-q5_1", "why": "unreadable"},
            {"name": "whisper-large-v3-turbo-q5_0", "why": "unreadable"},
        ]);
        assert_eq!(app.engines()["refused"], refused);
    }

    // NOTITIA_MODELS=~/.cache/notitia-bench/models cargo test -p notitia-desktop-host -- --ignored: the file is only
    // glanced at, never loaded.
    #[cfg(unix)]
    #[test]
    #[ignore = "needs the real model, outside the repo"]
    fn the_real_model_put_in_place_is_the_one_that_hears() {
        let folder = std::env::var_os("NOTITIA_MODELS").expect("NOTITIA_MODELS names the folder of the models");
        let app = opened();
        let file = "ggml-small-q8_0.bin";
        std::os::unix::fs::symlink(Path::new(&folder).join(file), app.models().join(file)).unwrap();
        app.desktop.retry();
        let engines = app.engines();
        assert_eq!(
            (&engines["speech"], &engines["refused"]),
            (&json!([{"name": "whisper-small-q8_0", "remote": false}]), &json!([]))
        );
    }

    #[test]
    fn the_organisation_is_told_at_launch_and_after_each_change() {
        let app = opened();
        assert_eq!(app.organisation()["writable"], true);
        app.desktop.organise(r#"{"type":"createFolder","name":"Clients"}"#).unwrap();
        assert_eq!(app.organisation()["folders"][0]["name"], "Clients");
        assert_eq!(app.desktop.organise(r#"{"type":"nope"}"#), Err(Refusal::Invalid));
    }

    #[test]
    fn without_a_key_the_organisation_cannot_be_changed() {
        let app = opened_with(&Closed, Arc::default());
        assert_eq!(app.organisation()["writable"], false);
        assert_eq!(app.desktop.organise(r#"{"type":"createFolder","name":"Clients"}"#), Err(Refusal::Locked));
    }

    #[test]
    fn a_trashed_meeting_is_deleted_for_good_by_the_core_and_forgotten() {
        let app = opened();
        app.desktop.start(0, None);
        app.mic.say(2);
        app.desktop.recording("stop").unwrap();
        let id = app.meetings()[0]["id"].as_str().unwrap().to_owned();

        // Not from the list of meetings: only what is in the trash is deleted for good.
        app.desktop.organise(&json!({"type":"deleteForever","meetings":[id]}).to_string()).unwrap();
        assert!(app.desktop.meeting(&id).is_ok());

        app.desktop.organise(&json!({"type":"trash","meetings":[id]}).to_string()).unwrap();
        assert!(app.organisation()["meetings"][&id]["trashedAt"].is_i64());
        assert!(app.desktop.meeting(&id).is_ok(), "the trash keeps the meeting and its audio");
        assert!(app.desktop.sound(&id, 0, 1_000).is_ok());

        app.desktop.organise(&json!({"type":"deleteForever","meetings":[id]}).to_string()).unwrap();
        app.desktop.settled();
        assert_eq!(app.desktop.meeting(&id), Err(Refusal::NotFound));
        assert!(app.organisation()["meetings"].get(&id).is_none());
    }

    #[test]
    fn the_upkeep_asks_the_core_to_tidy_and_keeps_an_audio_of_today() {
        assert!(Request::read(r#"{"type":"tidy"}"#).is_some(), "the core no longer knows the tidy-up");
        let app = opened();
        app.desktop.start(0, None);
        app.mic.say(2);
        app.desktop.recording("stop").unwrap();
        let id = app.meetings()[0]["id"].as_str().unwrap().to_owned();
        app.desktop.maintain();
        app.desktop.settled();
        assert!(app.desktop.sound(&id, 0, 1_000).is_ok());
        let meeting: Value = serde_json::from_str(&app.desktop.meeting(&id).unwrap()).unwrap();
        assert!(meeting.get("audioErasedAt").is_none());
    }

    #[test]
    fn a_meeting_deleted_by_another_way_is_forgotten_by_the_organisation() {
        let app = opened();
        app.desktop.start(0, None);
        app.mic.say(2);
        app.desktop.recording("stop").unwrap();
        let id = app.meetings()[0]["id"].as_str().unwrap().to_owned();
        app.desktop.organise(&json!({"type":"pin","meeting":id,"on":true}).to_string()).unwrap();
        app.desktop.apply(&json!({"type":"delete","meetings":[id]}).to_string()).unwrap();
        assert!(app.organisation()["meetings"].get(&id).is_none());
    }

    #[test]
    fn a_meeting_is_renamed_and_deleted_with_its_audio() {
        let app = opened();
        app.desktop.start(0, None);
        app.mic.say(2);
        app.desktop.recording("stop").unwrap();
        let id = app.meetings()[0]["id"].as_str().unwrap().to_owned();

        app.desktop
            .apply(&json!({"type":"edit","meeting":id,"edit":{"type":"rename","title":"Point produit"}}).to_string())
            .unwrap();
        assert!(app.desktop.meeting(&id).unwrap().contains("Point produit"));

        app.desktop.apply(&json!({"type":"delete","meetings":[id]}).to_string()).unwrap();
        app.desktop.settled();
        assert_eq!(app.desktop.meeting(&id), Err(Refusal::NotFound));
        assert_eq!(app.desktop.sound(&id, 0, 1_000), Err(Refusal::Absent));
    }

    #[test]
    fn an_empty_folder_opens_on_an_empty_list() {
        let app = opened();
        assert!(app.meetings().is_empty());
        assert_eq!(app.desktop.info().directory, app._folder.path().display().to_string());
    }

    #[test]
    fn a_meeting_written_elsewhere_is_listed_and_read_whole() {
        let app = opened_in(&Memory::default(), Arc::default(), &[(ID, WRITTEN)]);
        assert_eq!(app.meetings().len(), 1);
        let meeting: Value = serde_json::from_str(&app.desktop.meeting(ID).unwrap()).unwrap();
        assert_eq!(meeting["title"], "Revue de sprint");
        assert_eq!(meeting["minutes"]["type"], "written");
        assert!(meeting["transcript"].as_array().is_some_and(|lines| !lines.is_empty()));
    }

    #[test]
    fn an_action_is_done_through_the_meetings() {
        let app = opened_in(&Memory::default(), Arc::default(), &[(ID, WRITTEN)]);
        app.desktop
            .apply(&json!({"type":"edit","meeting":ID,"edit":{"type":"setDone","action":"1","done":true}}).to_string())
            .unwrap();
        let meeting: Value = serde_json::from_str(&app.desktop.meeting(ID).unwrap()).unwrap();
        assert_eq!(meeting["minutes"]["minutes"]["actions"][1]["done"], true);
    }

    #[test]
    fn without_a_key_the_meetings_are_still_listed_and_read() {
        let app = opened_in(&Closed, Arc::default(), &[(ID, WRITTEN)]);
        assert_eq!(app.meetings().len(), 1);
        assert!(app.desktop.meeting(ID).is_ok());
    }

    #[test]
    fn a_secret_that_is_not_a_key_is_set_aside_and_a_new_key_used() {
        let vault = Memory::default();
        vault.0.borrow_mut().insert("meetings-key".to_owned(), vec![1, 2, 3]);
        let app = opened_with(&vault, Arc::default());
        assert_eq!(app.desktop.info().key, "ready");
        let accounts = vault.0.borrow();
        assert_eq!(accounts.get("meetings-key").map(Vec::len), Some(32));
        assert!(
            accounts.iter().any(|(account, secret)| account.starts_with("meetings-key.lost-") && *secret == [1, 2, 3])
        );
    }

    // The link, between two apps on this computer: one shows the QR, the other connects to it as a phone would, through
    // TCP on the loopback.
    const LOOPBACK: std::net::IpAddr = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
    const WAITED: Duration = Duration::from_secs(20);

    impl Opened {
        // The last event of this kind, once one is told or after WAITED.
        fn last(&self, kind: &str) -> Value {
            let until = std::time::Instant::now() + WAITED;
            loop {
                let found = self.told.lock().unwrap().iter().rev().find(|event| event["type"] == kind).cloned();
                if let Some(found) = found {
                    return found;
                }
                assert!(std::time::Instant::now() < until, "no {kind} event");
                thread::sleep(Duration::from_millis(10));
            }
        }

        fn names(&self) -> Vec<String> {
            let devices = self.last("devices");
            let devices = devices["devices"].as_array().cloned().unwrap_or_default();
            devices.iter().filter_map(|device| device["name"].as_str().map(str::to_owned)).collect()
        }
    }

    #[allow(clippy::disallowed_types, reason = "the side of the phone, in a test")]
    fn connect(qr: &str) -> std::net::TcpStream {
        let socket = std::net::TcpStream::connect(Session::scanned(qr).unwrap()).unwrap();
        socket.set_read_timeout(Some(WAITED)).unwrap();
        socket
    }

    #[allow(clippy::disallowed_types, reason = "the side of the phone, in a test")]
    fn refused(qr: &str) -> bool {
        let until = std::time::Instant::now() + WAITED;
        while std::net::TcpStream::connect(Session::scanned(qr).unwrap()).is_ok() {
            if std::time::Instant::now() > until {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
        true
    }

    #[test]
    fn a_phone_that_scans_the_qr_is_linked_and_receives_the_meetings() {
        let computer = opened();
        computer.desktop.start(0, None);
        computer.mic.say(2);
        computer.desktop.recording("stop").unwrap();
        let phone = opened();

        let qr = computer.desktop.link.invite_on(LOOPBACK, "Ordinateur").unwrap();
        let joined = phone.desktop.session.join(&qr, "Pixel").unwrap();
        let end = link::carry(joined, &mut connect(&qr));

        assert!(end.starts_with(r#"{"type":"synced""#), "{end}");
        assert_eq!(computer.last("connection")["end"]["type"], "synced");
        assert_eq!(computer.names(), ["Pixel"]);
        assert_eq!(phone.names(), ["Ordinateur"]);
        assert_eq!(phone.meetings().len(), 1, "the meeting of the computer did not reach the phone");
        assert!(refused(&qr), "the computer still listens once the phone is linked");
    }

    #[test]
    fn a_device_forgotten_leaves_the_list() {
        let computer = opened();
        let phone = opened();
        let qr = computer.desktop.link.invite_on(LOOPBACK, "Ordinateur").unwrap();
        link::carry(phone.desktop.session.join(&qr, "Pixel").unwrap(), &mut connect(&qr));
        let key = computer.last("devices")["devices"][0]["key"].as_str().unwrap().to_owned();

        assert_eq!(computer.desktop.apply(r#"{"type":"forgetDevice","key":"not a key"}"#), Err(Refusal::Invalid));
        computer.desktop.apply(&format!(r#"{{"type":"forgetDevice","key":"{key}"}}"#)).unwrap();
        computer.desktop.settled();
        assert!(computer.names().is_empty());
    }

    #[test]
    fn the_qr_is_no_longer_listened_to_once_its_panel_closes() {
        let computer = opened();
        let qr = computer.desktop.link.invite_on(LOOPBACK, "Ordinateur").unwrap();
        computer.desktop.stop_inviting();
        assert!(refused(&qr));
    }

    #[test]
    fn a_new_qr_stops_the_listener_of_the_one_before() {
        let computer = opened();
        let before = computer.desktop.link.invite_on(LOOPBACK, "Ordinateur").unwrap();
        let after = computer.desktop.link.invite_on(LOOPBACK, "Ordinateur").unwrap();
        assert!(refused(&before));
        assert!(!refused_now(&after));
    }

    #[allow(clippy::disallowed_types, reason = "the side of the phone, in a test")]
    fn refused_now(qr: &str) -> bool {
        std::net::TcpStream::connect(Session::scanned(qr).unwrap()).is_err()
    }

    #[test]
    fn closing_cuts_a_live_connection_and_frees_the_folder() {
        let app = opened();
        let qr = app.desktop.link.invite_on(LOOPBACK, "Ordinateur").unwrap();
        // A stranger who connects and says nothing: its connection holds the session until its 30 seconds of quiet.
        let _stranger = connect(&qr);
        let Opened { _folder: folder, desktop, told, .. } = app;
        let until = std::time::Instant::now() + WAITED;
        while !desktop.link_live() {
            assert!(std::time::Instant::now() < until, "the connection was never served");
            thread::sleep(Duration::from_millis(10));
        }

        let started = std::time::Instant::now();
        Desktop::close(Arc::new(desktop));
        assert!(started.elapsed() < Duration::from_secs(5), "closing waited for the quiet of the connection");
        assert!(open_on(folder.path()).is_ok(), "the connection still held the folder");
        let ends: Vec<Value> =
            told.lock().unwrap().iter().filter(|event| event["type"] == "connection").cloned().collect();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0]["end"], json!({"type": "cut", "opened": false}));
    }
}
