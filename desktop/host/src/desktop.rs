use std::fmt;
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use notitia::{AudioError, Event, LibraryError, Listener, MeetingId, Request, Session};
use serde::Serialize;
use serde_json::{Value, json};

use crate::keystore::{self, NoKey, SystemVault, Vault};
use crate::mic::{self, Capture, Cut, Sink};
use crate::models::{Models, Wanted};
use crate::organisation::{self, OrganisationError, Store};

// What the window gets from the core, one line of JSON at a time, as the phones get it (docs/adr/0004-pont-json.md).
pub type Emit = Arc<dyn Fn(String) + Send + Sync>;

// Holds a sound while it is heard. Dropping it closes it.
pub trait Hearing: Send {}

impl Hearing for Capture {}

// Where the sound comes from: the microphone and what the computer plays, or stand-ins in the tests.
pub trait Source: Send + Sync {
    fn open(&self, wanted: Option<&str>, sink: Arc<dyn Sink>) -> Result<Box<dyn Hearing>, Cut>;
    fn names(&self) -> Vec<String>;
    // Refused where the system offers no way to it: a recording then has the microphone alone.
    fn computer(&self, sink: Arc<dyn Sink>) -> Result<Box<dyn Hearing>, Cut>;
}

struct SystemSound;

impl Source for SystemSound {
    fn open(&self, wanted: Option<&str>, sink: Arc<dyn Sink>) -> Result<Box<dyn Hearing>, Cut> {
        Ok(Box::new(Capture::microphone(wanted, sink)?))
    }

    fn names(&self) -> Vec<String> {
        mic::names()
    }

    fn computer(&self, sink: Arc<dyn Sink>) -> Result<Box<dyn Hearing>, Cut> {
        Ok(Box::new(Capture::computer(sink)?))
    }
}

// The tracks of a recording on a computer (docs/adr/0005-audio.md, point 5).
const MICROPHONE: u8 = 0;
const COMPUTER: u8 = 1;

// The microphone and, when the recording has its track, what the computer plays: closed together.
struct Ears {
    _microphone: Box<dyn Hearing>,
    _computer: Option<Box<dyn Hearing>>,
}

impl Hearing for Ears {}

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

// Relays the events, and lets the sound go as soon as the recorder is no longer recording: a recording that was cut, or
// failed, or whose meeting was deleted, must not leave the light of the system on.
struct Relay {
    emit: Emit,
    ears: Arc<Mutex<Option<Box<dyn Hearing>>>>,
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
                *held(&self.ears) = None;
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

// The microphone's way into the core, and back to it when the microphone fails. Its first sound lets the computer's in.
struct Feed {
    session: Arc<Session>,
    played: Arc<Played>,
}

impl Sink for Feed {
    fn sound(&self, pcm: Vec<u8>) {
        self.session.hear(MICROPHONE, pcm);
        self.played.counts.store(true, Ordering::Release);
    }

    fn lost(&self, cut: Cut) {
        ask(&self.session, json!({"type": "cut", "problem": cut.code()}));
    }
}

// What the computer plays, into its track. Left out until the microphone gives its first sound: the microphone is the
// clock of a recording, and the core brings a track that falls behind it into step, never one ahead of it
// (docs/adr/0006-enregistreur.md, point 11). A microphone that gives nothing then leaves no meeting, however long the
// computer plays, as on the phone (point 4).
struct Played {
    session: Arc<Session>,
    emit: Emit,
    counts: AtomicBool,
}

impl Sink for Played {
    fn sound(&self, pcm: Vec<u8>) {
        if self.counts.load(Ordering::Acquire) {
            self.session.hear(COMPUTER, pcm);
        }
    }

    // The meeting goes on without it: the core fills its track with silence, and the window says so.
    fn lost(&self, _: Cut) {
        (self.emit)(computer_sound(false));
    }

    fn found(&self) {
        (self.emit)(computer_sound(true));
    }
}

// Told by the app, not the core: whether what the computer plays, the voices of a call, is recorded beside the
// microphone.
fn computer_sound(heard: bool) -> String {
    json!({"type": "computerSound", "heard": heard}).to_string()
}

fn ask(session: &Session, request: Value) {
    if let Some(request) = Request::read(&request.to_string()) {
        session.apply(request);
    }
}

pub struct Desktop {
    emit: Emit,
    // Before the session, so dropped first: the sound is closed before the core it feeds.
    ears: Arc<Mutex<Option<Box<dyn Hearing>>>>,
    source: Box<dyn Source>,
    chosen: Mutex<Option<String>>,
    // The recording under way has a track for what the computer plays: a resume opens it again.
    computer_track: AtomicBool,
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
        Self::open_with(root, bundled, &SystemVault, Box::new(SystemSound), emit)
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
        let ears: Arc<Mutex<Option<Box<dyn Hearing>>>> = Arc::default();
        let said = Arc::new(Said::default());
        let listener = Arc::new(Relay {
            emit: emit.clone(),
            ears: ears.clone(),
            said: said.clone(),
            organisation: organisation.clone(),
        });
        // Without a key the core only reads: a change stays in memory, told as `unsaved`, and nothing is recorded
        // (docs/adr/0014-reunions-scellees.md, point 6).
        let session = Session::open(&directory, key, listener).map_err(Refusal::from)?;
        let models = Models::new(root, bundled);
        models.offer(&session);
        emit(held(&organisation).event());
        Ok(Self {
            emit,
            ears,
            source,
            chosen: Mutex::new(None),
            computer_track: AtomicBool::new(false),
            said,
            organisation,
            session: Arc::new(session),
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

    // A change to the meetings: a title, an action, a deletion. The recorder has its own calls, below.
    pub fn apply(&self, request: &str) -> Result<(), Refusal> {
        match Request::read(request) {
            Some(request @ Request::Meetings(_)) => {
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
        let mut ears = held(&self.ears);
        // A recording under way, paused or cut included, is taken up with `resume`, not started again.
        if ears.is_some() || matches!(held(&self.said.state).as_str(), "recording" | "paused" | "interrupted") {
            return;
        }
        *held(&self.chosen) = device;
        // Without a key the core fails the recording at once: nothing is opened.
        if self.key.is_err() {
            ask(&self.session, json!({"type": "start", "tracks": 1, "offsetMinutes": offset_minutes}));
            return;
        }
        // Opened before the start, which says how many tracks the recording has.
        let played = self.played();
        let computer = self.source.computer(played.clone()).ok();
        self.computer_track.store(computer.is_some(), Ordering::Release);
        let tracks = if computer.is_some() { 2 } else { 1 };
        ask(&self.session, json!({"type": "start", "tracks": tracks, "offsetMinutes": offset_minutes}));
        self.listen(&mut ears, computer, played);
    }

    // `pause`, `resume`, `stop` or `dismiss`. The sound is shut on a pause as on a stop: a meeting paused is not
    // listened to, and the light of the system says so.
    pub fn recording(&self, command: &str) -> Result<(), Refusal> {
        match command {
            "pause" | "dismiss" => {
                let mut ears = held(&self.ears);
                *ears = None;
                ask(&self.session, json!({"type": command}));
            }
            "stop" => {
                {
                    let mut ears = held(&self.ears);
                    *ears = None;
                    ask(&self.session, json!({"type": "stop"}));
                }
                // Outside the lock its event needs: a start that follows must not meet the end of this recording,
                // which would shut the microphone it opens.
                self.flush();
            }
            "resume" => {
                let mut ears = held(&self.ears);
                *ears = None;
                let played = self.played();
                let computer = if self.computer_track.load(Ordering::Acquire) {
                    self.source.computer(played.clone()).ok()
                } else {
                    None
                };
                ask(&self.session, json!({"type": "resume"}));
                self.listen(&mut ears, computer, played);
            }
            _ => return Err(Refusal::Invalid),
        }
        Ok(())
    }

    // Returns once the recorder has done what it was asked and told it: a deletion of no meeting at all, which waits for
    // the recorder and the pipeline to let go and changes nothing. Never called with the lock of the sound, which the
    // events it waits for may need.
    fn flush(&self) {
        if let Some(request) = Request::read(r#"{"type":"delete","meetings":[]}"#) {
            self.session.apply(request);
        }
    }

    // `computer` feeds `played`, which the microphone opens at its first sound. A computer that cannot be heard in a
    // recording that has its track leaves it to the silence the core fills it with.
    fn listen(&self, ears: &mut Option<Box<dyn Hearing>>, computer: Option<Box<dyn Hearing>>, played: Arc<Played>) {
        let chosen = held(&self.chosen).clone();
        let feed = Feed { session: self.session.clone(), played };
        let microphone = match self.source.open(chosen.as_deref(), Arc::new(feed)) {
            Ok(opened) => opened,
            Err(cut) => return ask(&self.session, json!({"type": "cut", "problem": cut.code()})),
        };
        (self.emit)(computer_sound(computer.is_some()));
        *ears = Some(Box::new(Ears { _microphone: microphone, _computer: computer }));
    }

    fn played(&self) -> Arc<Played> {
        let (session, emit) = (self.session.clone(), self.emit.clone());
        Arc::new(Played { session, emit, counts: AtomicBool::new(false) })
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

    // A sound that gives what the test pushes: the microphone, or what the computer plays.
    #[derive(Default)]
    struct Pushed {
        sink: Mutex<Option<Arc<dyn Sink>>>,
        refuses: Option<Cut>,
        opened: Mutex<u32>,
        // Plays a second while this opens, as a computer would while a microphone is slow to open.
        meanwhile: Option<Arc<Pushed>>,
    }

    struct Guard(Arc<Pushed>);

    impl Hearing for Guard {}

    impl Drop for Guard {
        fn drop(&mut self) {
            *self.0.sink.lock().unwrap() = None;
        }
    }

    #[derive(Default)]
    struct Fake {
        mic: Arc<Pushed>,
        computer: Arc<Pushed>,
    }

    impl Source for Fake {
        fn open(&self, _: Option<&str>, sink: Arc<dyn Sink>) -> Result<Box<dyn Hearing>, Cut> {
            Pushed::give(&self.mic, sink)
        }

        fn names(&self) -> Vec<String> {
            vec!["Micro de test".into()]
        }

        fn computer(&self, sink: Arc<dyn Sink>) -> Result<Box<dyn Hearing>, Cut> {
            Pushed::give(&self.computer, sink)
        }
    }

    impl Pushed {
        fn refusing(cut: Cut) -> Arc<Self> {
            Arc::new(Pushed { refuses: Some(cut), ..Pushed::default() })
        }

        fn give(pushed: &Arc<Self>, sink: Arc<dyn Sink>) -> Result<Box<dyn Hearing>, Cut> {
            if let Some(cut) = pushed.refuses {
                return Err(cut);
            }
            *pushed.sink.lock().unwrap() = Some(sink);
            *pushed.opened.lock().unwrap() += 1;
            if let Some(other) = &pushed.meanwhile {
                other.say(1);
            }
            Ok(Box::new(Guard(pushed.clone())))
        }

        fn open(&self) -> bool {
            self.sink.lock().unwrap().is_some()
        }

        fn sink(&self) -> Arc<dyn Sink> {
            self.sink.lock().unwrap().clone().unwrap()
        }

        // A tenth of a second as the system would give it: a tone, or silence.
        fn tenth(&self, at: usize, tone: bool) {
            let pcm: Vec<u8> = (at * 1_600..(at + 1) * 1_600)
                .map(|n| if tone { ((f64::from(n as u32) * 0.2).sin() * 8_000.0) as i16 } else { 0 })
                .flat_map(i16::to_le_bytes)
                .collect();
            self.sink().sound(pcm);
        }

        // Seconds of a tone.
        fn say(&self, seconds: usize) {
            (0..seconds * 10).for_each(|at| self.tenth(at, true));
        }
    }

    // The loudest sample of a sound the desktop gives.
    fn loudest(sound: &[u8]) -> i32 {
        sound.as_chunks::<2>().0.iter().map(|pair| i32::from(i16::from_le_bytes(*pair)).abs()).max().unwrap_or(0)
    }

    struct Opened {
        // Held for the files.
        _folder: TempDir,
        desktop: Desktop,
        told: Arc<Mutex<Vec<Value>>>,
        mic: Arc<Pushed>,
        computer: Arc<Pushed>,
    }

    // A meeting written by the phone, as the core keeps it: the same file the core's own tests read.
    const WRITTEN: &str = include_str!("../../../core/tests/fixtures/meeting-v2.notitia");
    const ID: &str = "recorded-1";

    fn open_on(folder: &Path) -> Result<Desktop, Refusal> {
        open_with_vault(folder, &Memory::default())
    }

    fn open_with_vault(folder: &Path, vault: &dyn Vault) -> Result<Desktop, Refusal> {
        Desktop::open_with(folder, None, vault, Box::new(Fake::default()), Arc::new(|_| {}))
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
        opened_from(vault, Fake { mic, computer: Arc::default() }, meetings)
    }

    fn opened_from(vault: &dyn Vault, fake: Fake, meetings: &[(&str, &str)]) -> Opened {
        let folder = TempDir::new().unwrap();
        fs::create_dir_all(folder.path().join("meetings")).unwrap();
        for (id, file) in meetings {
            fs::write(folder.path().join("meetings").join(format!("{id}.notitia")), file).unwrap();
        }
        let told: Arc<Mutex<Vec<Value>>> = Arc::default();
        let into = told.clone();
        let emit: Emit = Arc::new(move |event| into.lock().unwrap().push(serde_json::from_str(&event).unwrap()));
        let (mic, computer) = (fake.mic.clone(), fake.computer.clone());
        let desktop = Desktop::open_with(folder.path(), None, vault, Box::new(fake), emit).unwrap();
        Opened { _folder: folder, desktop, told, mic, computer }
    }

    fn opened_hearing(mic: Arc<Pushed>, computer: Arc<Pushed>) -> Opened {
        opened_from(&Memory::default(), Fake { mic, computer }, &[])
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

        // What the window was told last of the computer's sound.
        fn computer_sound(&self) -> Value {
            let told = self.told.lock().unwrap();
            let last = told.iter().rev().find(|event| event["type"] == "computerSound");
            last.map_or(Value::Null, |event| event["heard"].clone())
        }

        fn only_meeting(&self) -> String {
            let meetings = self.meetings();
            assert_eq!(meetings.len(), 1, "{meetings:?}");
            meetings[0]["id"].as_str().unwrap().to_owned()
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
    fn a_pause_closes_the_microphone_and_the_computer_and_a_resume_opens_them_again() {
        let app = opened();
        app.desktop.start(0, None);
        app.mic.say(1);
        app.desktop.recording("pause").unwrap();
        assert_eq!(app.state()["state"], "paused");
        assert!(!app.mic.open());
        assert!(!app.computer.open());
        app.desktop.recording("resume").unwrap();
        assert_eq!(app.state()["state"], "recording");
        assert!(app.mic.open());
        assert!(app.computer.open());
        assert_eq!(*app.mic.opened.lock().unwrap(), 2);
        assert_eq!(*app.computer.opened.lock().unwrap(), 2);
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
        let app = opened_with(&Memory::default(), Pushed::refusing(Cut::Denied));
        app.desktop.start(0, None);
        let state = app.state();
        assert_eq!(state["state"], "failed");
        assert_eq!(state["problem"], "denied");
        assert!(app.meetings().is_empty());
        assert!(!app.computer.open(), "the computer is listened to without a microphone");
        app.desktop.recording("dismiss").unwrap();
        assert_eq!(app.state()["state"], "idle");
    }

    #[test]
    fn a_microphone_that_goes_away_mid_meeting_interrupts_it_and_is_let_go() {
        let app = opened();
        app.desktop.start(0, None);
        app.mic.say(1);
        app.mic.sink().lost(Cut::Unavailable);
        assert_eq!(app.state()["state"], "interrupted");
        assert!(!app.mic.open(), "the light of the system stays on");
        assert!(!app.computer.open());
    }

    #[test]
    fn without_a_key_nothing_is_recorded_and_the_microphone_stays_shut() {
        let app = opened_with(&Closed, Arc::default());
        assert_eq!(app.desktop.info().key, "vault");
        app.desktop.start(0, None);
        let state = app.state();
        assert_eq!((state["state"].as_str(), state["problem"].as_str()), (Some("failed"), Some("storage")));
        assert_eq!(*app.mic.opened.lock().unwrap(), 0);
        assert_eq!(*app.computer.opened.lock().unwrap(), 0);
    }

    #[test]
    fn a_call_is_recorded_with_what_the_computer_plays_beside_the_microphone() {
        let app = opened();
        app.desktop.start(0, None);
        assert!(app.mic.open() && app.computer.open());
        assert_eq!(app.computer_sound(), true);
        // The microphone hears nothing: what the meeting holds, the computer played.
        for at in 0..20 {
            app.mic.tenth(at, false);
            app.computer.tenth(at, true);
        }
        app.desktop.recording("stop").unwrap();
        assert!(!app.computer.open(), "the computer is still listened to after the stop");
        let id = app.only_meeting();
        assert!(loudest(&app.desktop.sound(&id, 0, 1_000).unwrap()) > 4_000, "the voices of the call are missing");
    }

    #[test]
    fn without_the_computer_s_sound_the_microphone_is_recorded_alone_and_the_window_told() {
        let app = opened_hearing(Arc::default(), Pushed::refusing(Cut::Unavailable));
        app.desktop.start(0, None);
        assert_eq!(app.state()["state"], "recording");
        assert_eq!(app.computer_sound(), false);
        app.mic.say(2);
        app.desktop.recording("pause").unwrap();
        app.desktop.recording("resume").unwrap();
        assert_eq!(app.computer_sound(), false);
        app.desktop.recording("stop").unwrap();
        let id = app.only_meeting();
        assert!(loudest(&app.desktop.sound(&id, 0, 1_000).unwrap()) > 4_000);
    }

    #[test]
    fn what_the_computer_plays_while_the_microphone_opens_is_left_out() {
        let computer = Arc::new(Pushed::default());
        let mic = Arc::new(Pushed { meanwhile: Some(computer.clone()), ..Pushed::default() });
        let app = opened_hearing(mic, computer);
        app.desktop.start(0, None);
        (0..10).for_each(|at| app.mic.tenth(at, false));
        app.desktop.recording("stop").unwrap();
        let id = app.only_meeting();
        // Kept, it would lie a second ahead of the microphone that heard nothing then.
        assert!(loudest(&app.desktop.sound(&id, 0, 1_000).unwrap()) < 500);
    }

    #[test]
    fn a_microphone_that_gives_nothing_leaves_no_meeting_however_long_the_computer_plays() {
        let app = opened();
        app.desktop.start(0, None);
        app.computer.say(3);
        assert!(app.meetings().is_empty(), "a meeting with no microphone in it");
        app.desktop.recording("stop").unwrap();
        assert!(app.meetings().is_empty());
    }

    #[test]
    fn a_computer_that_goes_quiet_mid_call_leaves_the_meeting_recording_and_the_window_told() {
        let app = opened();
        app.desktop.start(0, None);
        app.mic.say(1);
        app.computer.sink().lost(Cut::Unavailable);
        assert_eq!(app.computer_sound(), false);
        assert_eq!(app.state()["state"], "recording");
        assert!(app.mic.open());
        app.computer.sink().found();
        assert_eq!(app.computer_sound(), true);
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
}
