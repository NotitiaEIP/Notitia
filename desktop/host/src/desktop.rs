use std::fmt;
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use notitia::library::{self, Organise, OrganiseError};
use notitia::{AudioError, Event, LibraryError, Listener, MeetingId, Request, Session};
use serde::Serialize;
use serde_json::{Value, json};

use crate::file;
use crate::import;
use crate::keystore::{self, NoKey, SystemVault, Vault};
use crate::link::{self, Link, Linking, Network, SystemNetwork};
use crate::mic::{self, Capture, Cut, Sink};
use crate::models::{Models, Wanted};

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
    // No local network to link a device on.
    Offline,
    // The place the user chose for a file takes none.
    Unwritable,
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
            Refusal::Unwritable => "unwritable",
            Refusal::Failed => "failed",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl From<OrganiseError> for Refusal {
    fn from(error: OrganiseError) -> Self {
        match error {
            OrganiseError::Invalid => Refusal::Invalid,
            OrganiseError::Locked => Refusal::Locked,
            OrganiseError::Failed => Refusal::Failed,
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
    // The door of the link wants a device linked: never the session itself, which holds this relay.
    linking: Arc<Linking>,
}

impl Listener for Relay {
    fn on_event(&self, event: &Event) {
        if let Event::Library(library::Event::Devices { devices }) = event {
            self.linking.devices(!devices.is_empty());
        }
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
        (self.emit)(json);
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64)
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
    // First, so that its connections are cut and let go of the session before anything else closes.
    link: Link,
    emit: Emit,
    // Before the session, so dropped first: the sound is closed before the core it feeds.
    ears: Arc<Mutex<Option<Box<dyn Hearing>>>>,
    source: Box<dyn Source>,
    chosen: Mutex<Option<String>>,
    // The recording under way has a track for what the computer plays: a resume opens it again.
    computer_track: AtomicBool,
    said: Arc<Said>,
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
// of its own at a first launch, and write over the meetings of the first. The system lets it go when the process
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
    // `root` holds everything the app keeps: the files of the core in `meetings/`, the models, and the port of the link.
    // `bundled`: the folder of the models the installer brought.
    pub fn open(root: &Path, bundled: Option<PathBuf>, emit: Emit) -> Result<Self, Refusal> {
        Self::open_with(root, bundled, &SystemVault, Box::new(SystemSound), Arc::new(SystemNetwork), emit)
    }

    pub fn open_with(
        root: &Path,
        bundled: Option<PathBuf>,
        vault: &dyn Vault,
        source: Box<dyn Source>,
        network: Arc<dyn Network>,
        emit: Emit,
    ) -> Result<Self, Refusal> {
        let directory = root.join("meetings");
        fs::create_dir_all(&directory).map_err(|_| Refusal::Unreadable)?;
        let lock = hold(root)?;
        let material = keystore::load_or_create(vault, now_ms());
        let key = material.as_ref().ok().and_then(|material| material.key());
        let status = if key.is_some() { Ok(()) } else { Err(NoKey::Vault) };
        let ears: Arc<Mutex<Option<Box<dyn Hearing>>>> = Arc::default();
        let said = Arc::new(Said::default());
        // Before the session, which tells whether a device is linked as it opens.
        let linking = Arc::new(Linking::default());
        let listener =
            Arc::new(Relay { emit: emit.clone(), ears: ears.clone(), said: said.clone(), linking: linking.clone() });
        // Without a key the core only reads: a change stays in memory, told as `unsaved`, and nothing is recorded
        // (docs/adr/0014-reunions-scellees.md, point 6).
        let session = Arc::new(Session::open(&directory, key, listener).map_err(Refusal::from)?);
        if let Ok(material) = &material {
            import::take(root, material.bytes(), &session);
        }
        let models = Models::new(root, bundled);
        models.offer(&session);
        let link = Link::new(session.clone(), emit.clone(), linking, network, root.join("link-port"))?;
        Ok(Self {
            link,
            emit,
            ears,
            source,
            chosen: Mutex::new(None),
            computer_track: AtomicBool::new(false),
            said,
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
            Some(request @ (Request::Meetings(_) | Request::ForgetDevice(_) | Request::DismissConflicts(..))) => {
                self.session.apply(request);
                Ok(())
            }
            _ => Err(Refusal::Invalid),
        }
    }

    // How the user files the meetings: folders, tags, pins and the trash, which the core keeps and syncs (ADR 0020,
    // rule 39). What changed comes back as the `organisation` event; a refusal is a code the window puts in words.
    pub fn organise(&self, change: &str) -> Result<(), Refusal> {
        let change: Organise = serde_json::from_str(change).map_err(|_| Refusal::Invalid)?;
        Ok(self.session.organise(change)?)
    }

    // Once at launch and every hour: the core deletes what this computer put in the trash thirty days ago, and erases
    // each audio kept as long as the user chose. The core has no clock of its own: without this call it erases nothing
    // (docs/adr/0015-audio-30-jours.md, point 2, and 0016, point 8).
    pub fn maintain(&self) {
        ask(&self.session, json!({"type": "tidy"}));
    }

    // The QR a phone scans to link to this computer (docs/adr/0020-lien-entre-appareils.md, rule 21). This computer
    // listens on the local network while it lives, 5 minutes at most, and as long as a device is linked (rule 36), and
    // tells the end of each connection as a `connection` event. `fallback` names the computer when its system does
    // not. `Offline` with no local network, `Locked` when the core cannot link now.
    pub fn invite(&self, fallback: &str) -> Result<String, Refusal> {
        self.link.invite(&link::computer_name(fallback))
    }

    // The QR is no longer shown: the door stays only for the devices linked, and a connection under way goes on.
    pub fn stop_inviting(&self) {
        self.link.stop();
    }

    // A meeting sent to another device as a file, saved where the user chose (docs/adr/0020-lien-entre-appareils.md, rule
    // 40): how it ended, and the code that opens it once written. A key and a file of the size of the audio: seconds,
    // never on a thread that serves the window.
    pub fn send_file(&self, meeting: &str, path: &Path) -> Result<String, Refusal> {
        file::send(&self.session, meeting, path)
    }

    // A file received, which the user picked or the system opened with the app, read with the code typed: how it ended.
    pub fn open_file(&self, path: &Path, code: &str) -> Result<String, Refusal> {
        file::open(&self.session, path, code)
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
    use std::io;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use notitia::BROKEN;
    use tempfile::TempDir;

    use super::*;
    use crate::keystore::VaultError;
    use crate::link::Announcement;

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
        lan: Arc<Lan>,
    }

    // A meeting written by the phone, as the core keeps it: the same file the core's own tests read.
    const WRITTEN: &str = include_str!("../../../core/tests/fixtures/meeting-v2.notitia");
    const ID: &str = "recorded-1";

    fn open_on(folder: &Path) -> Result<Desktop, Refusal> {
        open_with_vault(folder, &Memory::default())
    }

    fn open_with_vault(folder: &Path, vault: &dyn Vault) -> Result<Desktop, Refusal> {
        let lan = Arc::new(Lan::default());
        Desktop::open_with(folder, None, vault, Box::new(Fake::default()), lan, Arc::new(|_| {}))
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
        opened_at(folder, vault, fake, Arc::new(Lan::default()))
    }

    fn opened_at(folder: TempDir, vault: &dyn Vault, fake: Fake, lan: Arc<Lan>) -> Opened {
        let told: Arc<Mutex<Vec<Value>>> = Arc::default();
        let into = told.clone();
        let emit: Emit = Arc::new(move |event| into.lock().unwrap().push(serde_json::from_str(&event).unwrap()));
        let (mic, computer) = (fake.mic.clone(), fake.computer.clone());
        let desktop = Desktop::open_with(folder.path(), None, vault, Box::new(fake), lan.clone(), emit).unwrap();
        Opened { _folder: folder, desktop, told, mic, computer, lan }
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

    // Two computers never linked: the meeting goes from one to the other by a file saved where the user chose, which a
    // wrong code leaves closed. A meeting as the app stores it shares the extension, and is no file sent.
    #[test]
    fn a_meeting_goes_to_another_computer_by_a_file_and_its_code() {
        let from = opened_in(&Memory::default(), Arc::default(), &[(ID, WRITTEN)]);
        let to = opened();
        let place = TempDir::new().unwrap();
        let path = place.path().join("Réunion Notitia.notitia");
        let sent: Value = serde_json::from_str(&from.desktop.send_file(ID, &path).unwrap()).unwrap();
        assert_eq!(sent["end"], json!({"type": "written", "meetings": 1, "audios": 0}));
        let code = sent["code"].as_str().unwrap();
        let wrong = format!("{}{}", if code.starts_with('A') { 'B' } else { 'A' }, &code[1..]);
        let read = |path: &Path, code: &str| -> Value {
            serde_json::from_str(&to.desktop.open_file(path, code).unwrap()).unwrap()
        };
        assert_eq!(read(&path, &wrong), json!({"type": "refused", "why": "code"}));
        assert!(to.meetings().is_empty(), "a wrong code writes nothing");
        assert_eq!(read(&path, code)["meetings"], json!([ID]));
        assert_eq!(to.meetings().len(), 1);
        let stored = from._folder.path().join("meetings").join(format!("{ID}.notitia"));
        assert_eq!(read(&stored, code), json!({"type": "refused", "why": "foreign"}));
        // A meeting that cannot leave leaves no file behind.
        let gone = place.path().join("gone.notitia");
        let sent: Value = serde_json::from_str(&from.desktop.send_file("recorded-9", &gone).unwrap()).unwrap();
        assert_eq!(sent, json!({"end": {"type": "refused", "why": "absent"}}));
        assert!(!gone.exists());
        assert_eq!(from.desktop.send_file("../x", &gone), Err(Refusal::Invalid));
        assert_eq!(from.desktop.send_file(ID, &place.path().join("no/such/folder.notitia")), Err(Refusal::Unwritable));
        assert_eq!(to.desktop.open_file(&path, "K7Q2M"), Err(Refusal::Invalid));
        assert_eq!(to.desktop.open_file(&gone, code), Err(Refusal::NotFound));
    }

    // A disk full under the last piece of a file: the turn that fails carries the end already, so the core has nothing
    // more to say. The file ends broken, where the loop of the link once read a file it could not read, for ever.
    #[test]
    fn a_file_whose_last_bytes_do_not_land_ends_broken_at_once() {
        struct Disk {
            room: usize,
            written: usize,
        }
        impl io::Write for Disk {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if self.written + bytes.len() > self.room {
                    return Err(io::ErrorKind::StorageFull.into());
                }
                self.written += bytes.len();
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        impl io::Read for Disk {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::Unsupported.into())
            }
        }
        let app = opened_in(&Memory::default(), Arc::default(), &[(ID, WRITTEN)]);
        let session = app.desktop.session.clone();
        let write = move |room: usize| {
            let code = Session::draw_code().unwrap();
            let mut disk = Disk { room, written: 0 };
            let end = link::carry(session.export_file(ID, &code).unwrap(), &mut disk);
            (serde_json::from_str::<Value>(&end).unwrap(), disk.written)
        };
        let (end, whole) = write(usize::MAX);
        assert_eq!(end["type"], "written");
        let (done, ended) = std::sync::mpsc::channel();
        thread::spawn(move || done.send(write(whole - 1)));
        let (end, _) = ended.recv_timeout(Duration::from_secs(60)).expect("the loop spins on a file it cannot finish");
        assert_eq!(end, serde_json::from_str::<Value>(BROKEN).unwrap());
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
        assert_eq!(engines["refused"], json!([{"kind": "speech", "name": "whisper-small-q8_0", "why": "missing"}]));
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
        assert_eq!(
            app.engines()["refused"],
            json!([{"kind": "speech", "name": "whisper-small-q8_0", "why": "unreadable"}])
        );
    }

    #[test]
    fn only_the_models_found_are_offered_the_preferred_first() {
        let app = opened();
        for file in ["ggml-large-v3-turbo-q5_0.bin", "ggml-small-q5_1.bin", "ggml-unknown.bin"] {
            fs::write(app.models().join(file), b"not a model").unwrap();
        }
        app.desktop.retry();
        let refused = json!([
            {"kind": "speech", "name": "whisper-small-q5_1", "why": "unreadable"},
            {"kind": "speech", "name": "whisper-large-v3-turbo-q5_0", "why": "unreadable"},
        ]);
        assert_eq!(app.engines()["refused"], refused);
    }

    #[test]
    fn a_module_put_in_place_is_offered_beside_the_model_that_hears() {
        let app = opened();
        fs::write(app.models().join("notitia-proto-20261209-1830-q8_0.gguf"), b"not a model").unwrap();
        app.desktop.retry();
        let refused = json!([
            {"kind": "speech", "name": "whisper-small-q8_0", "why": "missing"},
            {"kind": "text", "name": "notitia-proto-20261209-1830-q8_0", "why": "unreadable"},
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

    // A meeting with no network, from the sound to its minutes, in an app closed twice while it writes: neither closing
    // counts against the model, which two crashes would have given up. NOTITIA_MODELS holds a module beside Whisper, and
    // NOTITIA_SPEECH what core/tests/whisper.rs says:
    // NOTITIA_MODELS=… NOTITIA_SPEECH=… cargo test --release -p notitia-desktop-host -- --ignored closed_while
    #[cfg(unix)]
    #[test]
    #[ignore = "needs the real models and French speech, outside the repo"]
    fn a_meeting_comes_out_with_its_minutes_from_an_app_closed_while_it_writes() {
        use notitia::known::Module;

        let [models, speech] = ["NOTITIA_MODELS", "NOTITIA_SPEECH"]
            .map(|name| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} names a folder"))));
        let is_module = |path: &PathBuf| path.file_name().and_then(|name| name.to_str()).and_then(Module::of).is_some();
        let module = fs::read_dir(&models).unwrap().map(|file| file.unwrap().path()).find(is_module).unwrap();
        let vault = Memory::default();
        let fake = || Fake { mic: Arc::default(), computer: Pushed::refusing(Cut::Unavailable) };
        let mut app = opened_from(&vault, fake(), &[]);
        for model in [models.join("ggml-small-q8_0.bin"), module] {
            std::os::unix::fs::symlink(&model, app.models().join(model.file_name().unwrap())).unwrap();
        }
        app.desktop.retry();
        assert_eq!(app.engines()["refused"], json!([]));
        app.desktop.start(60, None);
        for rank in 0..10 {
            app.mic.sink().sound(fs::read(speech.join(format!("{rank:03}.pcm"))).unwrap());
            app.mic.sink().sound(vec![0; 48_000]);
        }
        app.desktop.recording("stop").unwrap();
        let id = {
            let told = app.told.lock().unwrap();
            told.iter().find_map(|event| event["meeting"]["id"].as_str()).unwrap().to_owned()
        };
        // At the end of the transcript, then as the app opens again.
        let writing =
            |event: &Value| event["stage"]["type"] == "writing" || event["stages"][id.as_str()]["type"] == "writing";
        for _ in 0..2 {
            while !app.told.lock().unwrap().iter().any(writing) {
                thread::sleep(Duration::from_millis(100));
            }
            // Past the loading, and before the end of the shortest minutes.
            thread::sleep(Duration::from_secs(4));
            let Opened { _folder: folder, desktop, .. } = app;
            let closing = Instant::now();
            drop(desktop);
            assert!(closing.elapsed() < Duration::from_secs(2), "closed in {:?}", closing.elapsed());
            app = opened_at(folder, &vault, fake(), Arc::new(Lan::default()));
            let owed: Value = serde_json::from_str(&app.desktop.meeting(&id).unwrap()).unwrap();
            assert_eq!(owed["minutes"]["type"], "writing", "closed before the end");
        }
        let minutes = app.meetings()[0]["minutes"].clone();
        assert_eq!(minutes["type"], "written");
        assert!(!minutes["minutes"]["summary"].as_str().unwrap().is_empty());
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
        app.desktop.organise(&json!({"type":"purge","meetings":[id]}).to_string()).unwrap();
        assert!(app.desktop.meeting(&id).is_ok());

        app.desktop.organise(&json!({"type":"trash","meetings":[id]}).to_string()).unwrap();
        assert!(app.organisation()["meetings"][&id]["trashedAt"].is_string());
        assert!(app.desktop.meeting(&id).is_ok(), "the trash keeps the meeting and its audio");
        assert!(app.desktop.sound(&id, 0, 1_000).is_ok());

        app.desktop.organise(&json!({"type":"purge"}).to_string()).unwrap();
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

    // As this computer kept it before the core held the organisation: tests/fixtures/desktop-organisation-v1.json.
    const BEFORE: &[u8] = include_bytes!("../../../core/tests/fixtures/desktop-organisation-v1.json");

    #[test]
    fn the_organisation_kept_before_is_given_to_the_core_once_then_set_aside() {
        let vault = Memory::default();
        vault.0.borrow_mut().insert("meetings-key".into(), vec![5; 32]);
        let folder = TempDir::new().unwrap();
        fs::create_dir_all(folder.path().join("meetings")).unwrap();
        fs::write(folder.path().join("meetings/recorded-1.notitia"), WRITTEN).unwrap();
        import::testing::write(folder.path(), &[5; 32], BEFORE);
        let app = opened_at(folder, &vault, Fake::default(), Arc::new(Lan::default()));
        let filed = &app.organisation()["meetings"][ID];
        assert_eq!((filed["pinned"].clone(), filed["folder"].clone()), (json!(true), json!("3f9a1c2b4d5e6f70")));
        assert_eq!(app.organisation()["folders"].as_array().unwrap().len(), 2);
        let meeting: Value = serde_json::from_str(&app.desktop.meeting(ID).unwrap()).unwrap();
        assert_eq!(meeting["edited"]["lines"]["0"], "Bonjour à toutes et à tous.");
        let listed = app.meetings().into_iter().find(|listed| listed["id"] == ID).unwrap();
        assert_eq!(listed["edited"]["summary"], "Point sur la démo, corrigé à la main.", "the list shows it too");
        assert!(import::testing::is_taken(app._folder.path()));
    }

    #[test]
    fn an_organisation_kept_under_another_key_is_left_where_it_is() {
        let folder = TempDir::new().unwrap();
        import::testing::write(folder.path(), &[9; 32], BEFORE);
        let app = opened_at(folder, &Memory::default(), Fake::default(), Arc::new(Lan::default()));
        assert_eq!(app.organisation()["folders"], json!([]));
        assert!(!import::testing::is_taken(app._folder.path()));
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
    const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const WAITED: Duration = Duration::from_secs(20);

    // The local network of the tests: an address the test may move or take away, and the announcements heard on it.
    struct Lan {
        address: Mutex<Option<IpAddr>>,
        refuses: AtomicBool,
        heard: Arc<Mutex<Vec<(u64, SocketAddr)>>>,
        made: Mutex<u64>,
    }

    impl Default for Lan {
        fn default() -> Self {
            Lan::at(Some(LOOPBACK))
        }
    }

    struct Heard {
        id: u64,
        heard: Arc<Mutex<Vec<(u64, SocketAddr)>>>,
    }

    impl Announcement for Heard {}

    impl Drop for Heard {
        fn drop(&mut self) {
            self.heard.lock().unwrap().retain(|(id, _)| *id != self.id);
        }
    }

    impl Network for Lan {
        fn address(&self) -> Option<IpAddr> {
            *self.address.lock().unwrap()
        }

        fn announce(&self, ip: IpAddr, port: u16) -> Option<Box<dyn Announcement>> {
            if self.refuses.load(Ordering::SeqCst) {
                return None;
            }
            let id = {
                let mut made = self.made.lock().unwrap();
                *made += 1;
                *made
            };
            self.heard.lock().unwrap().push((id, SocketAddr::new(ip, port)));
            Some(Box::new(Heard { id, heard: self.heard.clone() }))
        }
    }

    impl Lan {
        fn at(address: Option<IpAddr>) -> Self {
            Lan {
                address: Mutex::new(address),
                refuses: AtomicBool::new(false),
                heard: Arc::default(),
                made: Mutex::new(0),
            }
        }

        fn heard(&self) -> Vec<SocketAddr> {
            self.heard.lock().unwrap().iter().map(|(_, address)| *address).collect()
        }

        fn announcements(&self) -> u64 {
            *self.made.lock().unwrap()
        }

        fn move_to(&self, address: Option<IpAddr>) {
            *self.address.lock().unwrap() = address;
        }
    }

    // Once `holds` is true, or fails after WAITED.
    fn eventually(what: &str, holds: impl Fn() -> bool) {
        let until = Instant::now() + WAITED;
        while !holds() {
            assert!(Instant::now() < until, "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    impl Opened {
        // The last event of this kind, once one is told or after WAITED.
        fn last(&self, kind: &str) -> Value {
            let until = Instant::now() + WAITED;
            loop {
                let found = self.told.lock().unwrap().iter().rev().find(|event| event["type"] == kind).cloned();
                if let Some(found) = found {
                    return found;
                }
                assert!(Instant::now() < until, "no {kind} event");
                thread::sleep(Duration::from_millis(10));
            }
        }

        fn names(&self) -> Vec<String> {
            let devices = self.last("devices");
            let devices = devices["devices"].as_array().cloned().unwrap_or_default();
            devices.iter().filter_map(|device| device["name"].as_str().map(str::to_owned)).collect()
        }

        fn door(&self) -> Option<SocketAddr> {
            self.desktop.link.door()
        }

        // The door once it is open, and heard on the network.
        fn opened_door(&self) -> SocketAddr {
            eventually("the door never opened", || self.door().is_some_and(|door| self.lan.heard() == [door]));
            self.door().unwrap()
        }

        // Its announcement goes before its socket, which refuses a moment later.
        fn closed_door(&self, door: SocketAddr) {
            eventually("the door stayed open", || {
                self.door().is_none() && self.lan.heard().is_empty() && refused(door)
            });
        }

        // The same folder, vault and network, as at the next launch.
        fn relaunched(self, vault: &dyn Vault, lan: Arc<Lan>) -> Opened {
            let Opened { _folder, desktop, mic, computer, .. } = self;
            drop(desktop);
            opened_at(_folder, vault, Fake { mic, computer }, lan)
        }
    }

    #[allow(clippy::disallowed_types, reason = "the side of the phone, in a test")]
    fn connect_to(address: SocketAddr) -> std::net::TcpStream {
        let socket = std::net::TcpStream::connect(address).unwrap();
        socket.set_read_timeout(Some(WAITED)).unwrap();
        socket
    }

    #[allow(clippy::disallowed_types, reason = "the side of the phone, in a test")]
    fn connect(qr: &str) -> std::net::TcpStream {
        connect_to(Session::scanned(qr).unwrap().parse().unwrap())
    }

    #[allow(clippy::disallowed_types, reason = "the side of the phone, in a test")]
    fn refused(address: SocketAddr) -> bool {
        std::net::TcpStream::connect(address).is_err()
    }

    // `phone` scans the QR of `computer`, and the two are linked by the first synchronisation.
    fn link(phone: &Opened, computer: &Opened) -> String {
        let qr = computer.desktop.link.invite("Ordinateur").unwrap();
        let end = link::carry(phone.desktop.session.join(&qr, "Pixel").unwrap(), &mut connect(&qr));
        assert!(end.starts_with(r#"{"type":"synced""#), "{end}");
        qr
    }

    fn json_of(end: &str) -> Value {
        serde_json::from_str(end).unwrap()
    }

    #[test]
    fn a_phone_that_scans_the_qr_is_linked_and_receives_the_meetings() {
        let computer = opened();
        computer.desktop.start(0, None);
        computer.mic.say(2);
        computer.desktop.recording("stop").unwrap();
        let phone = opened();

        let qr = link(&phone, &computer);
        let end = computer.last("connection")["end"].clone();
        assert_eq!((end["type"].as_str(), end["pairing"].as_bool()), (Some("synced"), Some(true)), "{end}");
        assert_eq!(computer.names(), ["Pixel"]);
        assert_eq!(phone.names(), ["Ordinateur"]);
        assert_eq!(phone.meetings().len(), 1, "the meeting of the computer did not reach the phone");
        // The QR is used up: its door stays for the phone linked, and the core refuses a second scan of it.
        let again = link::carry(phone.desktop.session.join(&qr, "Pixel").unwrap(), &mut connect(&qr));
        assert_eq!(json_of(&again), json!({"type": "cut", "opened": false, "pairing": true}));
    }

    #[test]
    fn nothing_listens_nor_is_announced_without_a_device_or_a_qr() {
        let app = opened();
        thread::sleep(MOVED_IN_TESTS);
        assert_eq!((app.door(), app.lan.announcements()), (None, 0));
        assert!(app.names().is_empty());
    }

    // As long as a look at the route, and a little more.
    const MOVED_IN_TESTS: Duration = Duration::from_millis(2_500);

    #[test]
    fn a_qr_opens_the_door_and_closing_its_panel_closes_it_when_no_device_is_linked() {
        let app = opened();
        let qr = app.desktop.link.invite("Ordinateur").unwrap();
        let door = app.opened_door();
        assert_eq!(Session::scanned(&qr), Some(door.to_string()), "the QR gives the address of the door");
        assert_eq!(door.ip(), LOOPBACK);
        app.desktop.stop_inviting();
        app.closed_door(door);
    }

    #[test]
    fn without_a_network_the_qr_is_refused_and_nothing_listens() {
        let folder = TempDir::new().unwrap();
        let app = opened_at(folder, &Memory::default(), Fake::default(), Arc::new(Lan::at(None)));
        assert_eq!(app.desktop.link.invite("Ordinateur"), Err(Refusal::Offline));
        assert_eq!(app.door(), None);
    }

    #[test]
    fn a_linked_phone_syncs_again_by_its_key_without_a_qr() {
        let computer = opened();
        computer.desktop.start(0, None);
        computer.mic.say(2);
        computer.desktop.recording("stop").unwrap();
        let phone = opened();
        link(&phone, &computer);
        computer.desktop.stop_inviting();
        let door = computer.opened_door();
        thread::sleep(MOVED_IN_TESTS);
        assert_eq!(computer.door(), Some(door), "the door closed with the QR while a device is linked");

        let id = phone.meetings()[0]["id"].as_str().unwrap().to_owned();
        phone
            .desktop
            .apply(&json!({"type":"edit","meeting":id,"edit":{"type":"rename","title":"Point produit"}}).to_string())
            .unwrap();
        let key = phone.last("devices")["devices"][0]["key"].as_str().unwrap().to_owned();
        let before = computer.told.lock().unwrap().len();
        let end = link::carry(phone.desktop.session.dial(&key).unwrap(), &mut connect_to(door));

        assert_eq!(json_of(&end)["type"], "synced", "{end}");
        assert!(json_of(&end).get("pairing").is_none());
        assert!(computer.desktop.meeting(&id).unwrap().contains("Point produit"));
        eventually("the computer never told this synchronisation", || {
            let told = computer.told.lock().unwrap();
            told[before..].iter().any(|event| event["type"] == "devices" && event["devices"][0]["syncedAt"].is_string())
        });
    }

    #[test]
    fn the_door_opens_at_launch_when_a_device_is_linked_and_keeps_its_port() {
        let vault = Memory::default();
        let lan = Arc::new(Lan::default());
        let computer = opened_at(TempDir::new().unwrap(), &vault, Fake::default(), lan.clone());
        let phone = opened();
        link(&phone, &computer);
        computer.desktop.stop_inviting();
        let door = computer.opened_door();

        let computer = computer.relaunched(&vault, lan);
        let again = computer.opened_door();
        // The connection of the pairing may leave the port in TIME_WAIT, which only Unix lets be listened on again.
        if cfg!(unix) {
            assert_eq!(again, door, "another port at the next launch");
        }
        assert_eq!(computer.names(), ["Pixel"]);
    }

    // As a window reloaded in development: the app before closed with a connection it cut.
    #[test]
    fn the_door_comes_back_after_a_close_that_cut_a_connection() {
        let vault = Memory::default();
        let lan = Arc::new(Lan::default());
        let computer = opened_at(TempDir::new().unwrap(), &vault, Fake::default(), lan.clone());
        let phone = opened();
        link(&phone, &computer);
        let door = computer.opened_door();
        let _stranger = connect_to(door);
        eventually("the connection was never served", || computer.desktop.link_live());

        let computer = computer.relaunched(&vault, lan);
        let again = computer.opened_door();
        // Unix lets a port in TIME_WAIT be listened on again; Windows may give another, which DNS-SD tells the phone.
        if cfg!(unix) {
            assert_eq!(again, door);
        }
        assert_eq!(computer.names(), ["Pixel"]);
    }

    #[test]
    #[allow(clippy::disallowed_types, reason = "another program on the port, in a test")]
    fn a_port_taken_by_another_gives_a_new_one_kept_for_next_time() {
        let taken = std::net::TcpListener::bind(SocketAddr::new(LOOPBACK, 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        let folder = TempDir::new().unwrap();
        fs::create_dir_all(folder.path().join("meetings")).unwrap();
        fs::write(folder.path().join("link-port"), port.to_string()).unwrap();
        let app = opened_at(folder, &Memory::default(), Fake::default(), Arc::default());
        app.desktop.link.invite("Ordinateur").unwrap();
        let door = app.opened_door();
        assert_ne!(door.port(), port);
        let kept = fs::read_to_string(app._folder.path().join("link-port")).unwrap();
        assert_eq!(kept, door.port().to_string());
    }

    #[test]
    fn forgetting_the_last_device_closes_the_door_but_not_a_live_connection() {
        let computer = opened();
        let phone = opened();
        link(&phone, &computer);
        computer.desktop.stop_inviting();
        let door = computer.opened_door();
        // The computer ends the link a little after the phone: the connection live below must be the stranger's.
        eventually("the link was never over", || !computer.desktop.link_live());
        // A connection that says nothing: it lives its 30 seconds of quiet, whatever the door does.
        let _stranger = connect_to(door);
        eventually("the connection was never served", || computer.desktop.link_live());
        let key = computer.last("devices")["devices"][0]["key"].as_str().unwrap().to_owned();

        assert_eq!(computer.desktop.apply(r#"{"type":"forgetDevice","key":"not a key"}"#), Err(Refusal::Invalid));
        computer.desktop.apply(&format!(r#"{{"type":"forgetDevice","key":"{key}"}}"#)).unwrap();
        computer.desktop.settled();
        assert!(computer.names().is_empty());
        computer.closed_door(door);
        assert!(computer.desktop.link_live(), "the door cut the connection under way");
    }

    #[test]
    fn a_new_qr_keeps_the_door_and_the_one_before_is_refused() {
        let computer = opened();
        let phone = opened();
        let before = computer.desktop.link.invite("Ordinateur").unwrap();
        let after = computer.desktop.link.invite("Ordinateur").unwrap();
        assert_eq!(Session::scanned(&before), Session::scanned(&after));
        assert_eq!(computer.lan.announcements(), 1, "the door was opened twice");
        let refused = link::carry(phone.desktop.session.join(&before, "Pixel").unwrap(), &mut connect(&before));
        assert!(json_of(&refused)["type"] != "synced", "{refused}");
        let linked = link::carry(phone.desktop.session.join(&after, "Pixel").unwrap(), &mut connect(&after));
        assert_eq!(json_of(&linked)["type"], "synced", "{linked}");
    }

    #[test]
    fn the_door_follows_a_new_address_with_the_same_port() {
        let computer = opened();
        computer.desktop.link.invite("Ordinateur").unwrap();
        let door = computer.opened_door();
        let elsewhere = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));
        computer.lan.move_to(Some(elsewhere));
        eventually("the door stayed where it was", || computer.door().is_some_and(|moved| moved.ip() == elsewhere));
        let moved = computer.opened_door();
        assert_eq!(moved.port(), door.port());
        assert!(refused(door));
        assert_eq!(computer.lan.announcements(), 2);
    }

    #[test]
    fn the_door_closes_without_a_network_and_opens_once_one_comes() {
        let vault = Memory::default();
        let computer = opened_at(TempDir::new().unwrap(), &vault, Fake::default(), Arc::default());
        let phone = opened();
        link(&phone, &computer);
        computer.desktop.stop_inviting();
        let door = computer.opened_door();

        let lan = Arc::new(Lan::at(None));
        let computer = computer.relaunched(&vault, lan.clone());
        thread::sleep(MOVED_IN_TESTS);
        assert_eq!(computer.door(), None);
        lan.move_to(Some(LOOPBACK));
        let reopened = computer.opened_door();
        assert_eq!(reopened.port(), door.port());
        lan.move_to(None);
        computer.closed_door(reopened);
    }

    #[test]
    fn a_door_that_cannot_be_announced_still_listens_and_is_announced_once_it_can() {
        let computer = opened();
        computer.lan.refuses.store(true, Ordering::SeqCst);
        let phone = opened();
        link(&phone, &computer);
        assert!(computer.door().is_some() && computer.lan.heard().is_empty());
        computer.lan.refuses.store(false, Ordering::SeqCst);
        computer.opened_door();
    }

    #[test]
    fn closing_cuts_a_live_connection_withdraws_the_door_and_frees_the_folder() {
        let app = opened();
        let qr = app.desktop.link.invite("Ordinateur").unwrap();
        // A stranger who connects and says nothing: its connection holds the session until its 30 seconds of quiet.
        let _stranger = connect(&qr);
        eventually("the connection was never served", || app.desktop.link_live());
        let Opened { _folder: folder, desktop, told, lan, .. } = app;

        let started = Instant::now();
        Desktop::close(Arc::new(desktop));
        assert!(started.elapsed() < Duration::from_secs(5), "closing waited for the quiet of the connection");
        assert!(lan.heard().is_empty(), "still announced once closed");
        assert!(open_on(folder.path()).is_ok(), "the connection still held the folder");
        let ends: Vec<Value> =
            told.lock().unwrap().iter().filter(|event| event["type"] == "connection").cloned().collect();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0]["end"], json!({"type": "cut", "opened": false}));
    }
}
