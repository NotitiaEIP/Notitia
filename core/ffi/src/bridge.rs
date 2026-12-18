use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Mutex, PoisonError};

use notitia::{
    AudioError, BROKEN, Connection, Event, Key, Lender, LibraryError, Listener, MeetingId, Offer, Request, Session,
    Turn,
};

// The core as the phones reach it, and the only crate that speaks to UniFFI: the computer calls the core without it.
// Text goes in and text comes out, the JSON of requests, events and meetings; only the sound and the key of the app
// cross as bytes. A new request or a new event touches neither RustCore.kt nor RustCore.swift, which are written by
// hand and, for Swift, compiled by the CI alone.
#[derive(uniffi::Object)]
pub struct Bridge {
    // Shared with the connections it makes: one that lives holds the folder, and opening the core again is Busy.
    session: Arc<Session>,
}

// One connection to another device, on a thread of its own: bytes of the socket in, bytes to write out
// (docs/adr/0020-lien-entre-appareils.md, rule 35). The app calls one function at a time on it.
#[derive(uniffi::Object)]
pub struct BridgeConnection {
    // None once a call panicked: nothing of it can be trusted, and it must let go of the session.
    connection: Mutex<Option<Connection>>,
}

// What the app does next: write `send`, then pull the rest while `more`, otherwise read its socket. `end` is the JSON
// of how the connection ended, which also means: write `send`, shut the socket and let the connection go.
#[derive(Default, uniffi::Record)]
pub struct ConnectionTurn {
    pub send: Vec<u8>,
    pub more: bool,
    pub end: Option<String>,
}

impl From<Turn> for ConnectionTurn {
    fn from(turn: Turn) -> Self {
        Self { send: turn.send, more: turn.more, end: turn.end.map(|over| over.json()) }
    }
}

// Held by the app. Called on the thread that asked for a change, before its file is written, or on the recorder's or
// the pipeline's. It may read a meeting back, it must not ask for anything, which would wait for itself.
#[uniffi::export(with_foreign)]
pub trait BridgeListener: Send + Sync {
    fn on_event(&self, event: String);
}

// Engines held by the app, which the core asks in text (core/src/engine/lent.rs). Blocks until the engine is done,
// on a thread of the core. It must never throw: UniFFI turns an exception thrown here into a panic of the core, so
// both apps hand their engines through neverThrowing (NotitiaCore.kt).
#[uniffi::export(with_foreign)]
pub trait BridgeEngines: Send + Sync {
    fn run(&self, engine: String, request: String, sound: Vec<u8>) -> String;
}

// Carries no text of a meeting: an error may end up in a log (product rule 1).
#[derive(Debug, PartialEq, uniffi::Error)]
pub enum BridgeError {
    // No meeting has this identifier, or it has no audio.
    NotFound,
    // The folder, the file of the meeting or its audio.
    Unreadable,
    // The text is not a request nor an offer, or the key not 32 bytes: a fault of the app, never of its user.
    Invalid,
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BridgeError::NotFound => "no meeting, or no audio, has this identifier",
            BridgeError::Unreadable => "the meetings or their audio cannot be read",
            BridgeError::Invalid => "the text is not a request nor an offer, or the key is not 32 bytes",
        })
    }
}

impl std::error::Error for BridgeError {}

impl From<LibraryError> for BridgeError {
    fn from(error: LibraryError) -> Self {
        match error {
            LibraryError::NotFound => BridgeError::NotFound,
            // A phone runs one process: a second session on its folder is a fault of the app, as an unreadable one.
            LibraryError::Unreadable | LibraryError::Busy => BridgeError::Unreadable,
        }
    }
}

impl From<AudioError> for BridgeError {
    fn from(error: AudioError) -> Self {
        match error {
            AudioError::Absent => BridgeError::NotFound,
            AudioError::Locked
            | AudioError::Unsupported
            | AudioError::Unreadable
            | AudioError::Codec
            | AudioError::Tracks
            | AudioError::Ended => BridgeError::Unreadable,
        }
    }
}

struct Told(Arc<dyn BridgeListener>);

impl Listener for Told {
    fn on_event(&self, event: &Event) {
        if let Some(event) = event.json() {
            self.0.on_event(event);
        }
    }
}

struct Ran(Arc<dyn BridgeEngines>);

impl Lender for Ran {
    fn run(&self, engine: &str, request: &str, sound: Vec<u8>) -> String {
        self.0.run(engine.to_owned(), request.to_owned(), sound)
    }
}

#[uniffi::export]
impl Bridge {
    // The key of the app is wiped once read. Without one the meetings open, but no audio is written nor read.
    #[uniffi::constructor]
    pub fn open(
        directory: String,
        key: Option<Vec<u8>>,
        listener: Arc<dyn BridgeListener>,
    ) -> Result<Self, BridgeError> {
        let key = key.map(Key::take).transpose().map_err(|_| BridgeError::Invalid)?;
        Ok(Self { session: Arc::new(Session::open(directory, key, Arc::new(Told(listener)))?) })
    }

    // The whole meeting, lines included, as its file holds it.
    pub fn meeting(&self, id: String) -> Result<String, BridgeError> {
        self.session.meeting(&named(id)?)?.json().ok_or(BridgeError::Unreadable)
    }

    // Says nothing back but a text it cannot read: what changed, and a file that could not be written, come as
    // events.
    pub fn apply(&self, request: String) -> Result<(), BridgeError> {
        self.session.apply(Request::read(&request).ok_or(BridgeError::Invalid)?);
        Ok(())
    }

    // The one function called from any thread, the microphone's: it returns at once.
    pub fn hear(&self, track: u8, pcm: Vec<u8>) {
        self.session.hear(track, pcm);
    }

    // Every engine the app can run now, in place of those it offered before: an engine more is a line more in the
    // offer, not a function more here. The core tells which it chose as an event.
    pub fn offer(&self, offered: String, engines: Arc<dyn BridgeEngines>) -> Result<(), BridgeError> {
        self.session.offer(Offer::read(&offered).ok_or(BridgeError::Invalid)?, Arc::new(Ran(engines)));
        Ok(())
    }

    // The linking returns a Result throughout, though the core fails only by saying nothing: UniFFI unwraps an
    // infallible function in Swift, and a panic of the core, on the text of a QR from anybody, would end the iPhone app.
    //
    // The QR to show for a device to link to this one, which will connect to `address`: where this device listens.
    // None when nothing can be linked now.
    pub fn invite(&self, name: String, address: String) -> Result<Option<String>, BridgeError> {
        Ok(self.session.invite(&name, &address))
    }

    // Where to connect, from the text of a QR: None for a text that is none.
    pub fn scanned(&self, text: String) -> Result<Option<String>, BridgeError> {
        Ok(Session::scanned(&text))
    }

    // To a device that is linked, by its key. A key that is not known or was forgotten is told by the first turn.
    pub fn dial(&self, key: String) -> Result<Arc<BridgeConnection>, BridgeError> {
        self.session.dial(&key).map(BridgeConnection::of).ok_or(BridgeError::Invalid)
    }

    // To the device of the QR just scanned, as `name`.
    pub fn join(&self, text: String, name: String) -> Result<Arc<BridgeConnection>, BridgeError> {
        self.session.join(&text, &name).map(BridgeConnection::of).ok_or(BridgeError::Invalid)
    }

    // For a device that connects: it says nothing until it is spoken to.
    pub fn answer(&self) -> Result<Arc<BridgeConnection>, BridgeError> {
        Ok(BridgeConnection::of(self.session.answer()))
    }

    // A meeting sent as a file is a connection to a file (docs/adr/0020-lien-entre-appareils.md, rule 40): the same
    // object, the same loop of the app, a file in place of the socket.
    //
    // The code to seal a file with, as the user reads it out. None when the system gives no randomness.
    pub fn draw_code(&self) -> Result<Option<String>, BridgeError> {
        Ok(Session::draw_code())
    }

    // The file of a meeting under `code`: its bytes come out turn after turn, and the first turn pays for the key, a few
    // tenths of a second. A text that is no code or no meeting is Invalid.
    pub fn export_file(&self, meeting: String, code: String) -> Result<Arc<BridgeConnection>, BridgeError> {
        self.session.export_file(&meeting, &code).map(BridgeConnection::of).ok_or(BridgeError::Invalid)
    }

    // A file to read, which `code` is to open: the app hands it the bytes of the file, as a socket's. A text that is no
    // code is Invalid.
    pub fn import_file(&self, code: String) -> Result<Arc<BridgeConnection>, BridgeError> {
        self.session.import_file(&code).map(BridgeConnection::of).ok_or(BridgeError::Invalid)
    }

    // As the microphone gives it, 16-bit little-endian at 16 kHz, ready to play: a minute at most per call.
    pub fn sound(&self, id: String, from_ms: u64, length_ms: u64) -> Result<Vec<u8>, BridgeError> {
        let samples = self.session.sound(&named(id)?, from_ms, length_ms)?;
        let mut pcm = Vec::with_capacity(samples.len() * 2);
        samples.iter().for_each(|sample| pcm.extend_from_slice(&sample.to_le_bytes()));
        Ok(pcm)
    }
}

impl BridgeConnection {
    fn of(connection: Connection) -> Arc<Self> {
        Arc::new(Self { connection: Mutex::new(Some(connection)) })
    }

    // A panic of the core ends the connection in the same call, told broken, and lets the session go: the app drops it
    // then, and makes no other call. If it does, it is told nothing more.
    fn turned(&self, call: impl FnOnce(&mut Connection) -> Turn) -> ConnectionTurn {
        let mut held = self.connection.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(connection) = held.as_mut() else { return ConnectionTurn::default() };
        match panic::catch_unwind(AssertUnwindSafe(|| call(connection))) {
            Ok(turn) => turn.into(),
            Err(_) => {
                *held = None;
                ConnectionTurn { end: Some(BROKEN.to_owned()), ..ConnectionTurn::default() }
            }
        }
    }
}

#[uniffi::export]
impl BridgeConnection {
    // The bytes the app read from its socket, whatever their number and wherever they are cut, or none to pull what is
    // left to send, or, for the one who opens, to begin. A panic of the core reaches the app as an error, which it turns
    // into a broken connection.
    pub fn receive(&self, bytes: Vec<u8>) -> Result<ConnectionTurn, BridgeError> {
        Ok(self.turned(|connection| connection.receive(&bytes)))
    }

    // The socket ended: the connection is told how far it went.
    pub fn closed(&self) -> Result<ConnectionTurn, BridgeError> {
        Ok(self.turned(Connection::closed))
    }
}

// An identifier that cannot name a file names no meeting.
fn named(id: String) -> Result<MeetingId, BridgeError> {
    MeetingId::new(id).map_err(|_| BridgeError::NotFound)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;

    use notitia::engine::{Hint, Stop};
    use notitia::recorder::testing::sound;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;

    // The side of an app: each event as it crossed.
    #[derive(Default)]
    struct App(Mutex<Vec<Value>>);

    impl BridgeListener for App {
        fn on_event(&self, event: String) {
            self.0.lock().unwrap().push(serde_json::from_str(&event).unwrap());
        }
    }

    impl App {
        fn told(&self) -> Vec<String> {
            self.0.lock().unwrap().iter().map(|event| event["type"].as_str().unwrap().to_owned()).collect()
        }

        fn last(&self, kind: &str) -> Value {
            self.0.lock().unwrap().iter().rev().find(|event| event["type"] == kind).cloned().unwrap()
        }
    }

    // Made up, like every key of the tests.
    fn key() -> Option<Vec<u8>> {
        Some(vec![7; 32])
    }

    fn opened() -> (TempDir, Arc<App>, Bridge) {
        let folder = tempfile::tempdir().unwrap();
        let app = Arc::new(App::default());
        let bridge = Bridge::open(folder.path().to_str().unwrap().into(), key(), app.clone()).unwrap();
        (folder, app, bridge)
    }

    // Heard, then stopped: the meeting the recorder made, once its audio is whole.
    fn recorded(bridge: &Bridge, app: &App, pcm: Vec<u8>) -> String {
        bridge.apply(json!({"type": "start", "tracks": 1, "offsetMinutes": 60}).to_string()).unwrap();
        bridge.hear(0, pcm);
        bridge.apply(json!({"type": "stop"}).to_string()).unwrap();
        bridge.session.settled();
        assert_eq!(app.last("recorder")["state"], "idle");
        app.last("changed")["meeting"]["id"].as_str().unwrap().to_owned()
    }

    // The side of an app that lends an ear and a pen: it hears every window as the same sentence, and writes minutes
    // that fail, as a model out of reach once answered.
    struct Lending;

    impl BridgeEngines for Lending {
        fn run(&self, engine: String, _: String, _: Vec<u8>) -> String {
            match engine.as_str() {
                "ear" => json!({"type": "heard", "segments": [{"fromMs": 0, "toMs": 900, "text": "Bonjour à tous."}]}),
                _ => json!({"type": "failed"}),
            }
            .to_string()
        }
    }

    #[test]
    fn a_meeting_is_heard_written_corrected_played_back_and_deleted_in_text() {
        let (folder, app, bridge) = opened();
        let offer = json!([
            {"kind": "speech", "name": "ear", "remote": false, "longestMs": 30_000},
            {"kind": "text", "name": "pen", "remote": false, "contextTokens": 4_096, "replyTokens": 1_024},
        ]);
        bridge.offer(offer.to_string(), Arc::new(Lending)).unwrap();
        // Two seconds said between two silences: speech, against the noise learned from the silence.
        let said = [sound(1_000, 0.0, 440.0), sound(2_000, 5_000.0, 440.0), sound(2_500, 0.0, 440.0)].concat();
        let meeting = recorded(&bridge, &app, said);
        let rename = json!({"type": "edit", "meeting": meeting, "edit": {"type": "rename", "title": "Point"}});
        bridge.apply(rename.to_string()).unwrap();
        let whole: Value = serde_json::from_str(&bridge.meeting(meeting.clone()).unwrap()).unwrap();
        let read = (&whole["title"], &whole["durationMs"], &whole["transcript"][0]["text"], &whole["minutes"]["type"]);
        assert_eq!(read, (&json!("Point"), &json!(5_500), &json!("Bonjour à tous."), &json!("failed")));
        // What the Kotlin transcription handed over, gone with it: the core hears every meeting.
        let transcribed = json!({"type": "transcribed", "meeting": meeting, "minutes": {"type": "writing"}});
        assert_eq!(bridge.apply(transcribed.to_string()), Err(BridgeError::Invalid));
        let changed = app.last("changed");
        // The meeting an event tells has the shape of the one read back, without its lines.
        assert_eq!((&changed["meeting"]["title"], &changed["meeting"]["transcript"]), (&whole["title"], &Value::Null));
        let played = bridge.sound(meeting.clone(), 1_000, 1_000).unwrap();
        assert_eq!(played.len(), 32_000);
        assert!(played.chunks(2).any(|sample| i16::from_le_bytes([sample[0], sample[1]]).abs() > 1_000));
        bridge.apply(json!({"type": "delete", "meetings": [meeting]}).to_string()).unwrap();
        assert_eq!(app.told().last().map(String::as_str), Some("removed"));
        assert_eq!(bridge.meeting(meeting.clone()), Err(BridgeError::NotFound));
        assert_eq!(bridge.sound(meeting, 0, 1_000), Err(BridgeError::NotFound));
        assert!(fs::read_dir(folder.path()).unwrap().all(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            !name.ends_with(".notitia") && !name.ends_with(".audio")
        }));
    }

    #[test]
    fn what_the_core_cannot_do_is_an_error() {
        let (folder, app, bridge) = opened();
        for nobody in ["recorded-1", "../recorded-9", ""] {
            assert_eq!(bridge.meeting(nobody.into()), Err(BridgeError::NotFound));
            assert_eq!(bridge.sound(nobody.into(), 0, 1_000), Err(BridgeError::NotFound));
        }
        for text in [
            "",
            "{\"type\":\"forget\"}",
            "{\"type\":\"delete\",\"meetings\":[\"../recorded-9\"]}",
            "{\"type\":\"settings\",\"keepAudio\":\"fortnight\"}",
        ] {
            assert_eq!(bridge.apply(text.into()), Err(BridgeError::Invalid));
        }
        assert_eq!(
            app.told(),
            ["people", "listed", "settings", "devices", "conflicts", "unopened", "organisation", "engines"]
        );
        let meeting = recorded(&bridge, &app, sound(1_000, 5_000.0, 440.0));
        fs::write(folder.path().join(format!("{meeting}.notitia")), "{\"version\":").unwrap();
        assert_eq!(bridge.meeting(meeting), Err(BridgeError::Unreadable));
        let taken = folder.path().join("device").join("meetings");
        let closed = Bridge::open(taken.to_str().unwrap().into(), key(), Arc::new(App::default()));
        assert_eq!(closed.err(), Some(BridgeError::Unreadable));
        let elsewhere = folder.path().join("elsewhere").to_str().unwrap().to_owned();
        for wrong in [vec![], vec![7; 31], vec![7; 33]] {
            let refused = Bridge::open(elsewhere.clone(), Some(wrong), Arc::new(App::default()));
            assert_eq!(refused.err(), Some(BridgeError::Invalid));
        }
    }

    #[test]
    fn without_the_key_the_meetings_open_and_nothing_is_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let app = Arc::new(App::default());
        let bridge = Bridge::open(folder.path().to_str().unwrap().into(), None, app.clone()).unwrap();
        bridge.apply(json!({"type": "start", "tracks": 1, "offsetMinutes": 60}).to_string()).unwrap();
        bridge.hear(0, sound(1_000, 5_000.0, 440.0));
        bridge.session.settled();
        assert_eq!(app.last("recorder"), json!({"type": "recorder", "state": "failed", "problem": "storage"}));
        let told =
            ["people", "listed", "settings", "devices", "conflicts", "unopened", "organisation", "engines", "recorder"];
        assert_eq!(app.told(), told);
    }

    // The side of an app that lends an engine: it hears every window as the same sentence.
    struct Gateway(Mutex<Vec<(String, Value, usize)>>);

    impl BridgeEngines for Gateway {
        fn run(&self, engine: String, request: String, sound: Vec<u8>) -> String {
            self.0.lock().unwrap().push((engine, serde_json::from_str(&request).unwrap(), sound.len()));
            json!({"type": "heard", "segments": [{"fromMs": 0, "toMs": 900, "text": "Bonjour à tous."}]}).to_string()
        }
    }

    #[test]
    fn an_engine_of_the_app_is_offered_chosen_and_run_in_text() {
        let (_folder, app, bridge) = opened();
        let offer = json!([
            {"kind": "speech", "name": "gateway-transcribe", "remote": true, "longestMs": 30_000},
            {"kind": "speech", "name": "speech-analyzer", "remote": false, "longestMs": 600_000},
        ]);
        let gateway = Arc::new(Gateway(Mutex::new(Vec::new())));
        bridge.offer(offer.to_string(), gateway.clone()).unwrap();
        assert_eq!(app.last("engines")["speech"][0]["name"], "speech-analyzer");

        let engines = bridge.session.engines();
        let speech = engines.speech().unwrap();
        let hint = Hint { language: "fr", previous: "" };
        let segments = speech.transcribe(&[0; 16_000], &hint, &Stop::default()).unwrap();
        assert_eq!((segments.len(), segments[0].to_ms, segments[0].text.as_str()), (1, 900, "Bonjour à tous."));
        let asked = gateway.0.lock().unwrap().clone();
        let request = json!({"type": "transcribe", "language": "fr", "previous": ""});
        assert_eq!(asked, vec![("speech-analyzer".to_owned(), request, 32_000)]);

        for wrong in ["", "{}", "[{\"kind\":\"speech\",\"name\":\"s\",\"remote\":false}]"] {
            assert_eq!(bridge.offer(wrong.into(), gateway.clone()), Err(BridgeError::Invalid));
        }
        assert_eq!(app.last("engines")["speech"][0]["name"], "speech-analyzer");
    }

    // What an app might send by mistake, a byte at a time: an error, never a panic through the bridge.
    #[test]
    fn any_text_or_sound_is_refused_or_heard_without_a_panic() {
        let (_folder, app, bridge) = opened();
        bridge.apply(json!({"type": "start", "tracks": 2, "offsetMinutes": 60}).to_string()).unwrap();
        let mut drawn: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            drawn ^= drawn << 13;
            drawn ^= drawn >> 7;
            drawn ^= drawn << 17;
            drawn
        };
        for _ in 0..500 {
            let length = (next() % 64) as usize;
            let bytes: Vec<u8> = (0..length).map(|_| next() as u8).collect();
            let _ = bridge.apply(String::from_utf8_lossy(&bytes).into_owned());
            bridge.hear(next() as u8, bytes);
        }
        bridge.session.settled();
        // A panic on the recorder's thread would have failed the recording.
        assert_ne!(app.last("recorder")["state"], "failed");
    }

    fn opened_by(byte: u8) -> (TempDir, Arc<App>, Bridge) {
        let folder = tempfile::tempdir().unwrap();
        let app = Arc::new(App::default());
        let bridge = Bridge::open(folder.path().to_str().unwrap().into(), Some(vec![byte; 32]), app.clone()).unwrap();
        (folder, app, bridge)
    }

    // Two apps with one thread each, and a socket of memory between them: each writes what it was handed, pulls what is
    // left, and reads a few bytes at a time otherwise. How each ended, as the app reads it.
    fn between(opens: &BridgeConnection, answers: &BridgeConnection) -> [Value; 2] {
        struct End<'a> {
            connection: &'a BridgeConnection,
            inbox: std::collections::VecDeque<u8>,
            more: bool,
            began: bool,
            end: Option<Value>,
        }
        let end = |connection| End { connection, inbox: Default::default(), more: false, began: false, end: None };
        let mut ends = [end(opens), end(answers)];
        for _ in 0..100_000 {
            if ends.iter().all(|end| end.end.is_some()) {
                return ends.map(|end| end.end.unwrap());
            }
            for at in 0..2 {
                let gone = ends[1 - at].end.is_some();
                let me = &mut ends[at];
                if me.end.is_some() {
                    continue;
                }
                let turn = if me.inbox.is_empty() && gone {
                    me.connection.closed()
                } else if !me.began || me.more {
                    me.began = true;
                    me.connection.receive(Vec::new())
                } else if me.inbox.is_empty() {
                    continue;
                } else {
                    let bytes: Vec<u8> = me.inbox.drain(..me.inbox.len().min(1_000)).collect();
                    me.connection.receive(bytes)
                }
                .unwrap();
                me.more = turn.more;
                me.end = turn.end.map(|end| serde_json::from_str(&end).unwrap());
                if !gone {
                    ends[1 - at].inbox.extend(turn.send);
                }
            }
        }
        panic!("the two apps wait for each other");
    }

    #[test]
    fn two_apps_link_synchronise_and_forget_each_other_through_the_bridge() {
        let (_one, computer_app, computer) = opened_by(1);
        let (_two, phone_app, phone) = opened_by(2);
        let qr = computer.invite("Ordinateur".into(), "192.168.1.20:4242".into()).unwrap().unwrap();
        assert_eq!(phone.scanned(qr.clone()).unwrap().as_deref(), Some("192.168.1.20:4242"));
        assert_eq!(phone.scanned("not a qr".into()), Ok(None));

        let linked = between(&phone.join(qr, "Téléphone".into()).unwrap(), &computer.answer().unwrap());
        assert!(linked.iter().all(|end| end["type"] == "synced"), "{linked:?}");
        let phone_knows = phone_app.last("devices");
        assert_eq!(phone_knows["devices"][0]["name"], "Ordinateur");
        assert_eq!(computer_app.last("devices")["devices"][0]["name"], "Téléphone");

        let key = phone_knows["devices"][0]["key"].as_str().unwrap().to_owned();
        let again = between(&phone.dial(key).unwrap(), &computer.answer().unwrap());
        assert_eq!(again.map(|end| end["type"].clone()), [json!("synced"), json!("synced")]);

        let computer_key = computer_app.last("devices")["devices"][0]["key"].as_str().unwrap().to_owned();
        computer.apply(json!({"type": "forgetDevice", "key": computer_key}).to_string()).unwrap();
        assert_eq!(computer_app.last("devices")["devices"], json!([]));
        let key = phone_app.last("devices")["devices"][0]["key"].as_str().unwrap().to_owned();
        let refused = between(&phone.dial(key).unwrap(), &computer.answer().unwrap());
        assert_eq!(refused[0], json!({"type": "refused", "why": "forgotten"}));
    }

    // The bytes an export hands out, and how it ended, as an app that writes them to a file reads them.
    fn written(export: &BridgeConnection) -> (Vec<u8>, Value) {
        let mut file = Vec::new();
        loop {
            let turn = export.receive(Vec::new()).unwrap();
            file.extend(turn.send);
            if let Some(end) = turn.end {
                return (file, serde_json::from_str(&end).unwrap());
            }
        }
    }

    fn read(import: &BridgeConnection, file: &[u8]) -> Value {
        for piece in file.chunks(65_537) {
            if let Some(end) = import.receive(piece.to_vec()).unwrap().end {
                return serde_json::from_str(&end).unwrap();
            }
        }
        serde_json::from_str(&import.closed().unwrap().end.unwrap()).unwrap()
    }

    #[test]
    fn a_meeting_goes_from_one_app_to_another_by_a_file_through_the_bridge() {
        let (_one, phone_app, phone) = opened_by(1);
        let (_two, colleague_app, colleague) = opened_by(2);
        let meeting = recorded(&phone, &phone_app, sound(3_000, 5_000.0, 440.0));
        let code = phone.draw_code().unwrap().unwrap();
        let (file, end) = written(&phone.export_file(meeting.clone(), code.clone()).unwrap());
        assert_eq!(end, json!({"type": "written", "meetings": 1, "audios": 1}));
        let wrong = if code.starts_with('A') { code.replacen('A', "B", 1) } else { format!("A{}", &code[1..]) };
        assert_eq!(read(&colleague.import_file(wrong).unwrap(), &file), json!({"type": "refused", "why": "code"}));
        let end = read(&colleague.import_file(code.to_lowercase()).unwrap(), &file);
        assert_eq!(end["type"], "imported", "{end}");
        assert_eq!(end["meetings"], json!([meeting]));
        assert_eq!(colleague_app.last("changed")["meeting"]["id"], meeting.as_str());
        assert_eq!(
            colleague.sound(meeting.clone(), 0, 1_000).unwrap(),
            phone.sound(meeting.clone(), 0, 1_000).unwrap()
        );
        for invalid in ["", "K7Q2M", "K7Q2M-XR9PU"] {
            assert_eq!(colleague.import_file(invalid.into()).err(), Some(BridgeError::Invalid));
            assert_eq!(phone.export_file(meeting.clone(), invalid.into()).err(), Some(BridgeError::Invalid));
        }
        assert_eq!(phone.export_file("../x".into(), code).err(), Some(BridgeError::Invalid));
    }

    #[test]
    fn what_cannot_be_dialled_is_an_error_and_a_connection_over_says_nothing_more() {
        let (_folder, _app, bridge) = opened();
        assert_eq!(bridge.dial("not a key".into()).err(), Some(BridgeError::Invalid));
        assert_eq!(bridge.join("not a qr".into(), "Téléphone".into()).err(), Some(BridgeError::Invalid));
        // A key that nobody linked is told by the first turn, never by an error.
        let stranger = bridge.dial("7".repeat(64)).unwrap();
        let first = stranger.receive(Vec::new()).unwrap();
        assert_eq!(
            first.end.as_deref().map(serde_json::from_str::<Value>).and_then(Result::ok),
            Some(json!({"type": "refused", "why": "unknown"}))
        );
        assert!(first.send.is_empty() && !first.more);
        let after = stranger.receive(vec![1, 2, 3]).unwrap();
        assert!(after.end.is_none() && after.send.is_empty());
        let nobody = bridge.answer().unwrap();
        let cut = nobody.closed().unwrap();
        assert_eq!(
            cut.end.as_deref().map(serde_json::from_str::<Value>).and_then(Result::ok),
            Some(json!({"type": "cut", "opened": false}))
        );
    }

    // A panic of the core is an error of the app only if the app is told: the connection ends in the same call, and does
    // not hold the folder until the garbage collector comes.
    #[test]
    fn a_connection_that_panicked_is_told_broken_at_once_and_lets_the_session_go() {
        let (_folder, _app, bridge) = opened();
        let connection = bridge.answer().unwrap();
        assert_eq!(Arc::strong_count(&bridge.session), 2);
        let turn = connection.turned(|_| panic!("a fault of the core"));
        assert_eq!(turn.end.as_deref(), Some(BROKEN));
        assert!(turn.send.is_empty() && !turn.more);
        assert_eq!(Arc::strong_count(&bridge.session), 1, "no second call is needed to let go");
        let after = connection.receive(vec![1]).unwrap();
        assert!(after.end.is_none() && after.send.is_empty() && !after.more);
    }
}
