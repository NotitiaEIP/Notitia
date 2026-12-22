mod exchange;
mod file;
#[cfg(test)]
mod history;
mod message;
mod stream;

use std::mem;
use std::sync::Arc;

use serde::Serialize;

use crate::meeting::MeetingId;
use crate::opening::{End, Opening, Refused, Scanned};
use crate::secret::code::{Code, Cost};
use crate::secret::noise::{CLEAR_BYTES, Channel, PublicKey};
use crate::session::Session;
use exchange::Exchange;
pub use exchange::Report;
use file::{FileEnd, Parcel};
use message::{Messages, Outgoing};
use stream::{Stream, frame};

// A connection between two linked devices, from the first byte of the socket to the last (docs/adr/0020-lien-entre-appareils.md,
// rules 26 to 35), with no input nor output: the app gives it the bytes it read and writes the bytes it hands back.
// One synchronisation per connection, then the socket is closed, and the next is another connection.
//
//   layer 1  the socket        messages of two bytes of length, the opening's first and then the frames of the channel
//   layer 2  the channel       Noise: each frame sealed under its count, a stream of clear bytes cut anywhere
//   layer 3  the messages      four bytes of length, a type, a body (connection/message.rs)
//   what they say              an inventory, a request, the documents, the audio second by second (connection/exchange.rs)
//
// A file a meeting is sent in is a connection too (rule 40): its bytes are written to a file, or read from one, by the
// same loop of the app. Its layers 1 and 2 are its own (connection/file.rs), the messages and what they say the same.

// What an app is told when it cannot be told better: the text of a connection that broke.
pub const BROKEN: &str = r#"{"type":"refused","why":"broken"}"#;

// A turn hands back at most four frames, so that an app that reads a socket and writes it from one thread never holds
// more than that: the next ones are asked for when it has written these.
const FRAMES_PER_TURN: usize = 4;
const ROOM: usize = FRAMES_PER_TURN * CLEAR_BYTES;
// The most a connection keeps in memory for its socket: what a turn takes, and the window that was read after it.
#[cfg(test)]
const MOST_BUFFERED: usize = ROOM + 2 * CLEAR_BYTES;
// The most a turn hands to the socket: its frames, each with its length.
#[cfg(test)]
const MOST_SENT: usize = FRAMES_PER_TURN * (stream::LENGTH_BYTES + crate::secret::noise::FRAME_BYTES);

// The protocol broken by the other side, or by the bytes between: nothing more is said of it.
#[derive(Debug, PartialEq, Eq)]
struct Broken;

impl From<Broken> for Refused {
    fn from(_: Broken) -> Self {
        Refused::Broken
    }
}

// What a connection hands back for the bytes it was given.
#[derive(Default)]
pub struct Turn {
    // To write on the socket, in this order.
    pub send: Vec<u8>,
    // There is more to write: the app asks for it before it reads the socket again, with `receive(&[])`.
    pub more: bool,
    // The connection is over: the app writes `send`, closes its side of the socket, and drops the connection.
    pub end: Option<Over>,
}

// How a connection ended, as a value (docs/adr/0004-pont-json.md): text to the apps, which read it with their own
// types, and never a word of a meeting. Each end of a pairing says so (`"pairing": true`, absent otherwise): a computer
// that listens all the time tells the end of the QR it shows apart from the synchronisations of its devices.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Over {
    // Both devices hold what the other did: the documents received, the audio copied, and the values lost to one of them.
    Synced(Report),
    // The devices did not open, or one was refused on the way: told as a verdict, never as a failure.
    Refused {
        why: Refused,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pairing: bool,
    },
    // The socket closed before the end. What was received stays, and the part of an audio goes on at the next connection.
    // `opened` false: it was cut while the devices were still opening, which for a device that dials a key says that
    // the one aimed at is not there: it answers nobody it does not know.
    Cut {
        opened: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        pairing: bool,
    },
    // How a file was written or read, in its own words (connection/file.rs).
    #[serde(skip)]
    Filed(FileEnd),
}

impl Over {
    // As an app reads it: keys, counts and the names of values, never a word of a meeting.
    pub fn json(&self) -> String {
        let json = match self {
            Self::Filed(end) => serde_json::to_string(end),
            _ => serde_json::to_string(self),
        };
        json.unwrap_or_else(|_| BROKEN.to_owned())
    }
}

// Only a stage that still has something to do holds the session, and so the lock of the folder: a connection over is let
// go of when an app gets to it, which for a garbage collector is not now.
enum Stage {
    Opening { opening: Box<Opening>, session: Arc<Session> },
    Exchange { wire: Box<Wire>, exchange: Box<Exchange> },
    // A file: its envelope and its exchange, from its first byte to its last.
    File(Box<Parcel>),
    Over,
}

// The channel once open, and the messages cut from the clear stream it carries.
struct Wire {
    channel: Channel,
    incoming: Messages,
    outgoing: Outgoing,
}

pub struct Connection {
    opens: bool,
    // Known from the start by the one who opens, from the header by the one who answers: false for a stranger cut before.
    pairing: bool,
    stream: Stream,
    stage: Stage,
    // What it said before the app first spoke to it: the first messages of the one who opens, or why it cannot.
    first: Turn,
}

impl Connection {
    // To a device that is linked. A key this device does not know, or has forgotten, is refused at the first turn.
    pub(crate) fn dial(session: &Arc<Session>, key: PublicKey) -> Self {
        Self::opening(session, Opening::dial(session.library(), key), false)
    }

    // To the device of a QR just scanned.
    pub(crate) fn join(session: &Arc<Session>, scanned: &Scanned, name: &str) -> Self {
        Self::opening(session, Opening::join(session.library(), scanned, name), true)
    }

    // The side that listens: nothing to say until the first bytes come.
    pub(crate) fn answer(session: &Arc<Session>) -> Self {
        Self::with(session, Box::new(Opening::answer(session.library())), false)
    }

    // The file of these meetings, sealed under `code` at `cost`: its bytes come out turn after turn, the first one
    // paying for the key.
    pub(crate) fn export(session: &Arc<Session>, meetings: Vec<MeetingId>, code: Code, cost: Cost) -> Self {
        Self::file(Parcel::writing(session.clone(), meetings, code, cost))
    }

    // A file to read, which `code` opens: its bytes go in as a socket's would.
    pub(crate) fn import(session: &Arc<Session>, code: Code) -> Self {
        Self::file(Parcel::reading(session.clone(), code))
    }

    fn file(parcel: Parcel) -> Self {
        let stage = Stage::File(Box::new(parcel));
        Self { opens: true, pairing: false, stream: Stream::default(), stage, first: Turn::default() }
    }

    fn with(session: &Arc<Session>, opening: Box<Opening>, opens: bool) -> Self {
        let pairing = opening.pairing();
        let stage = Stage::Opening { opening, session: session.clone() };
        Self { opens, pairing, stream: Stream::default(), stage, first: Turn::default() }
    }

    fn opening(session: &Arc<Session>, opened: Result<(Opening, Vec<Vec<u8>>), Refused>, pairing: bool) -> Self {
        let (opening, messages) = match opened {
            Ok(opened) => opened,
            Err(why) => {
                let first = Turn { end: Some(Over::Refused { why, pairing }), ..Turn::default() };
                return Self { opens: true, pairing, stream: Stream::default(), stage: Stage::Over, first };
            }
        };
        let mut connection = Self::with(session, Box::new(opening), true);
        match messages.iter().map(|message| frame(message)).collect::<Result<Vec<_>, _>>() {
            Ok(framed) => connection.first.send = framed.concat(),
            Err(_) => connection.finish(Refused::Broken),
        }
        connection
    }

    // The bytes the app read from the socket, whatever their number and wherever they are cut, or none, to take what is
    // left to send. Never fails: whatever goes wrong is the end of the connection, and `end` says how.
    pub fn receive(&mut self, bytes: &[u8]) -> Turn {
        if let Stage::File(parcel) = &mut self.stage {
            let turn = parcel.receive(bytes);
            if turn.end.is_some() {
                self.leave();
            }
            return turn;
        }
        let mut turn = mem::take(&mut self.first);
        if !matches!(self.stage, Stage::Over)
            && let Err(why) = self.advance(bytes, &mut turn)
        {
            // Nothing more of this connection is sent, but the verdict that closes the opening: it was made before.
            turn.send.clear();
            turn.more = false;
            turn.end = Some(self.refused(why));
            self.leave();
        }
        turn
    }

    // The socket closed. A connection that was not over was cut, and says whether the devices had opened.
    pub fn closed(&mut self) -> Turn {
        let mut turn = mem::take(&mut self.first);
        turn.send.clear();
        turn.more = false;
        let cut = match self.leave() {
            Stage::Over => None,
            Stage::File(mut parcel) => parcel.closed(),
            Stage::Opening { .. } => Some(Over::Cut { opened: false, pairing: self.pairing }),
            Stage::Exchange { .. } => Some(Over::Cut { opened: true, pairing: self.pairing }),
        };
        turn.end = turn.end.or(cut);
        turn
    }

    fn finish(&mut self, why: Refused) {
        self.first.end = Some(self.refused(why));
        self.leave();
    }

    fn refused(&self, why: Refused) -> Over {
        Over::Refused { why, pairing: self.pairing }
    }

    // Over: nothing is held any more, neither the session nor what the socket left half read.
    fn leave(&mut self) -> Stage {
        self.stream = Stream::default();
        mem::replace(&mut self.stage, Stage::Over)
    }

    fn advance(&mut self, bytes: &[u8], turn: &mut Turn) -> Result<(), Refused> {
        let mut input = bytes;
        while !matches!(self.stage, Stage::Over)
            && let Some(message) = self.stream.read(&mut input)?
        {
            self.read(&message, turn)?;
        }
        self.write(turn)
    }

    // One message of the socket: of the opening, or a frame of the channel.
    fn read(&mut self, message: &[u8], turn: &mut Turn) -> Result<(), Refused> {
        match &mut self.stage {
            Stage::Opening { opening, session } => {
                let step = opening.receive(message);
                self.pairing = opening.pairing();
                for message in &step.send {
                    turn.send.extend(frame(message)?);
                }
                match step.end {
                    None => {}
                    Some(End::Refused(why)) => {
                        turn.end = Some(Over::Refused { why, pairing: self.pairing });
                        self.leave();
                    }
                    Some(End::Opened { channel, peer }) => {
                        let exchange = Box::new(Exchange::linked(session.clone(), peer, self.opens, self.pairing));
                        let wire =
                            Box::new(Wire { channel, incoming: Messages::default(), outgoing: Outgoing::default() });
                        self.stage = Stage::Exchange { wire, exchange };
                    }
                }
            }
            Stage::Exchange { wire, exchange } => {
                let clear = wire.channel.open(message).map_err(|_| Refused::Broken)?;
                wire.incoming.push(&clear);
                while let Some(message) = wire.incoming.next()? {
                    exchange.receive(message, &mut wire.outgoing)?;
                }
            }
            Stage::File(_) | Stage::Over => {}
        }
        Ok(())
    }

    // What waits to be sent, up to a turn, and whether the synchronisation is over with it.
    fn write(&mut self, turn: &mut Turn) -> Result<(), Refused> {
        let Stage::Exchange { wire, exchange } = &mut self.stage else { return Ok(()) };
        exchange.send(&mut wire.outgoing, ROOM)?;
        for _ in 0..FRAMES_PER_TURN {
            let clear = wire.outgoing.take(CLEAR_BYTES);
            if clear.is_empty() {
                break;
            }
            let sealed = wire.channel.seal(clear).map_err(|_| Refused::Broken)?;
            turn.send.extend(frame(&sealed)?);
        }
        turn.more = wire.outgoing.waiting() > 0 || exchange.has_more();
        if !turn.more
            && exchange.is_done()
            && let Stage::Exchange { exchange, .. } = self.leave()
        {
            turn.end = Some(exchange.finish());
        }
        Ok(())
    }
}

// An app hands a connection to a thread of its own, and it holds a session on every thread.
const _: () = {
    const fn sendable<T: Send + 'static>() {}
    sendable::<Connection>();
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;

    use serde_json::Value;

    use super::exchange::{Exchange, Report, Told};
    use super::history::{Duo, Peer, START, connect, linked_key, pair, recorded};
    use super::message::{Message, Messages, Outgoing};
    use super::*;
    use crate::library::Choice;
    use crate::library::link::{Inventory, Name, Want};
    use crate::library::testing;
    use crate::meeting::merge::Conflict;
    use crate::meeting::testing::id;
    use crate::meeting::{Change, Edit, KeepAudio, Meeting};
    use crate::opening::Refused;
    use crate::recorder::Command;
    use crate::secret::noise::PublicKey;
    use crate::session::Request;
    use crate::testing::{Draw, each_damaged};

    const FOR_THE_APPS: &str = include_str!("../tests/fixtures/bridge/connection.json");

    #[test]
    fn the_ends_are_written_as_the_apps_read_them() {
        let fixture: Value = serde_json::from_str(FOR_THE_APPS).unwrap();
        let told = |meeting: Option<&str>, what: &str, kept: &str, lost: &str| Told {
            meeting: meeting.map(id),
            conflict: Conflict { what: what.into(), kept: kept.into(), lost: lost.into() },
        };
        let synced = Over::Synced(Report {
            peer: PublicKey::parse("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a").unwrap(),
            documents: 3,
            audios: 1,
            conflicts: vec![
                told(Some("recorded-1"), "title", "phone-2", "computer-1"),
                told(None, "devices", "computer-1", "phone-2"),
            ],
            pairing: false,
        });
        let json = |over: &Over| serde_json::from_str::<Value>(&over.json()).unwrap();
        assert_eq!(json(&synced), fixture["synced"]);
        // Every reason, in the order of the enum: a reason more is a line more here, and in the apps.
        let whys = [
            Refused::Newer,
            Refused::Older,
            Refused::Forgotten,
            Refused::Unknown,
            Refused::Expired,
            Refused::Broken,
            Refused::Locked,
        ];
        for why in whys {
            let (Refused::Newer
            | Refused::Older
            | Refused::Forgotten
            | Refused::Unknown
            | Refused::Expired
            | Refused::Broken
            | Refused::Locked) = why;
        }
        let refused: Vec<Value> = whys.iter().map(|why| json(&Over::Refused { why: *why, pairing: false })).collect();
        assert_eq!(Value::from(refused), fixture["refused"]);
        let cut: Vec<Value> =
            [false, true].iter().map(|opened| json(&Over::Cut { opened: *opened, pairing: false })).collect();
        assert_eq!(Value::from(cut), fixture["cut"]);
        assert_eq!(serde_json::from_str::<Value>(BROKEN).unwrap(), fixture["broken"]);
        let paired = Over::Synced(Report {
            peer: PublicKey::parse("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a").unwrap(),
            documents: 0,
            audios: 0,
            conflicts: Vec::new(),
            pairing: true,
        });
        let pairing =
            [paired, Over::Refused { why: Refused::Expired, pairing: true }, Over::Cut { opened: true, pairing: true }];
        assert_eq!(Value::from(pairing.iter().map(json).collect::<Vec<_>>()), fixture["pairing"]);
    }

    // What an app reads of how a connection ended.
    fn said(over: &Over) -> Value {
        serde_json::from_str(&over.json()).unwrap()
    }

    fn synced(over: &Over) -> Value {
        let said = said(over);
        assert_eq!(said["type"], "synced", "{said}");
        said
    }

    // The phone recorded a meeting and its audio, the computer another, with two tracks.
    fn phone_and_computer() -> (Peer, Peer) {
        let (one, two) = (id("recorded-1"), id("recorded-2"));
        let phone = Peer::new(1, START, &[recorded("recorded-1", 1)], &[(&one, 3, 1)]);
        let computer = Peer::new(2, START, &[recorded("recorded-2", 2)], &[(&two, 2, 2)]);
        (phone, computer)
    }

    #[test]
    fn two_devices_that_never_met_are_linked_and_hold_the_same_in_one_connection() {
        let (phone, computer) = phone_and_computer();
        let duo = pair(&phone, &computer);
        let [from_phone, from_computer] = duo.ended();
        let (a, b) = (synced(from_phone), synced(from_computer));
        assert_eq!((&a["audios"], &b["audios"]), (&Value::from(1), &Value::from(1)));
        assert_eq!(phone.inventory(), computer.inventory());
        assert_eq!(phone.inventory().audio.len(), 2);
        for meeting in ["recorded-1", "recorded-2"] {
            assert!(phone.has_audio(meeting) && computer.has_audio(meeting), "{meeting}");
        }
        assert!(duo.largest <= MOST_SENT);
        // Each knows the other by its key, and the app is told.
        let devices = phone.told.last("devices").unwrap();
        assert_eq!(devices["devices"][0]["name"], "Ordinateur");
        assert_eq!(computer.told.last("devices").unwrap()["devices"][0]["name"], "Téléphone");
        assert!(linked_key(&phone, &computer).len() == 64);
    }

    // Linked once, then each changed a value: the connections that follow have something to say.
    fn linked_and_apart() -> (Peer, Peer) {
        let (phone, computer) = phone_and_computer();
        pair(&phone, &computer);
        (phone, computer)
    }

    fn rename(peer: &Peer, meeting: &str, title: &str) {
        let edit = Edit::Rename { title: title.into() };
        peer.session.apply(Request::Meetings(Change::Edit { meeting: id(meeting), edit }));
    }

    fn counts(over: &Over) -> (u64, u64) {
        let said = synced(over);
        (said["documents"].as_u64().unwrap(), said["audios"].as_u64().unwrap())
    }

    // The lines of the meetings with conflicts, as the last conflicts event named them.
    fn noted(peer: &Peer) -> Value {
        peer.told.last("conflicts").unwrap()["meetings"].clone()
    }

    fn dismiss(peer: &Peer, meeting: &str) {
        let asked = format!(r#"{{"type":"dismissConflicts","meeting":"{meeting}"}}"#);
        peer.session.apply(Request::read(&asked).unwrap());
    }

    // What the user is told of a sync once it is over, on each device: when it synced, and the values of a meeting
    // both wrote, until the user has read them. Never the settings' nor the devices'.
    #[test]
    fn what_a_sync_left_is_noted_on_each_device_until_the_user_reads_it() {
        let (phone, computer) = linked_and_apart();
        let synced_at = |peer: &Peer| peer.told.last("devices").unwrap()["devices"][0]["syncedAt"].clone();
        assert_eq!(
            (synced_at(&phone), synced_at(&computer)),
            ("2026-12-02T10:00:00Z".into(), "2026-12-02T10:00:00Z".into())
        );
        assert_eq!(noted(&phone), serde_json::json!([]));
        rename(&phone, "recorded-1", "Revue");
        *computer.hour.lock().unwrap() = START + time::Duration::minutes(5);
        rename(&computer, "recorded-1", "Point produit");
        phone.session.apply(Request::Settings(Choice { keep_audio: Some(KeepAudio::Week) }));
        computer.session.apply(Request::Settings(Choice { keep_audio: Some(KeepAudio::UntilHeard) }));
        *phone.hour.lock().unwrap() = START + time::Duration::minutes(10);
        let duo = connect(&phone, &computer);
        // The computer merged first, and saw both; it told the phone the title, which the phone could not see. The
        // settings are no meeting's.
        let what = |over: &Over| {
            let told = synced(over)["conflicts"].clone();
            told.as_array().unwrap().iter().map(|one| one["what"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        let [from_phone, from_computer] = duo.ended();
        assert_eq!(
            (what(from_phone), what(from_computer)),
            (vec!["title".to_owned()], vec!["keepAudio".into(), "title".into()])
        );
        // Each names the other by the name its owner gave it when they were linked.
        let title = |kept: Value, lost: Value| {
            let shown = serde_json::json!([{"what": "title", "kept": "device-2", "lost": "device-1"}]);
            let line = serde_json::json!({"subject": {"of": "title"}, "kept": kept, "lost": lost, "shown": shown});
            serde_json::json!([{"meeting": "recorded-1", "lines": [line]}])
        };
        let here = serde_json::json!({"is": "here"});
        let on_phone = title(serde_json::json!({"is": "linked", "name": "Ordinateur"}), here.clone());
        let on_computer = title(here, serde_json::json!({"is": "linked", "name": "Téléphone"}));
        assert_eq!(noted(&phone), on_phone);
        assert_eq!(noted(&computer), on_computer);
        assert_eq!(
            (synced_at(&phone), synced_at(&computer)),
            ("2026-12-02T10:10:00Z".into(), "2026-12-02T10:05:00Z".into())
        );
        drop(duo);
        // Kept sealed across a launch, and never offered to another device.
        let phone = phone.relaunched();
        assert_eq!(noted(&phone), on_phone);
        assert_eq!(synced_at(&phone), "2026-12-02T10:10:00Z");
        let file = fs::read(phone.path("synced")).unwrap();
        assert!(!file.windows(b"recorded-1".len()).any(|bytes| bytes == b"recorded-1"), "sealed");
        assert_eq!(phone.inventory(), computer.inventory());
        dismiss(&phone, "recorded-1");
        assert_eq!(noted(&phone), serde_json::json!([]));
        assert_eq!(noted(&computer), on_computer, "on this device only");
        assert_eq!(noted(&phone.relaunched()), serde_json::json!([]));
    }

    // The names of the sides are read when they are told: a device forgotten since is another device, at once.
    #[test]
    fn a_device_forgotten_after_a_sync_is_another_in_the_conflicts_it_named() {
        let (phone, computer) = linked_and_apart();
        rename(&phone, "recorded-1", "Revue");
        rename(&computer, "recorded-1", "Point produit");
        connect(&phone, &computer);
        let kept = |peer: &Peer| noted(peer)[0]["lines"][0]["kept"].clone();
        assert_eq!(kept(&phone), serde_json::json!({"is": "linked", "name": "Ordinateur"}));
        let told = phone.told.count("conflicts");
        phone.session.apply(Request::ForgetDevice(PublicKey::parse(&linked_key(&phone, &computer)).unwrap()));
        assert_eq!(kept(&phone), serde_json::json!({"is": "another"}));
        assert_eq!(phone.told.count("conflicts"), told + 1, "told once, as the devices change");
    }

    // The conflicts a meeting received brings are told after the meeting: no line names a text the app was not told.
    #[test]
    fn the_conflicts_of_a_meeting_received_are_told_after_it() {
        let (phone, computer) = linked_and_apart();
        rename(&computer, "recorded-1", "Point produit");
        *phone.hour.lock().unwrap() = START + time::Duration::minutes(5);
        rename(&phone, "recorded-1", "Revue");
        // The computer merges what the phone sends: it takes the later title, and notes the one it lost.
        let before = computer.told.kinds().len();
        connect(&phone, &computer);
        let kinds = computer.told.kinds().split_off(before);
        let at = |kind: &str| kinds.iter().position(|told| *told == format!("\"{kind}\"")).unwrap();
        assert!(at("changed") < at("conflicts"), "{kinds:?}");
    }

    // Who is who as the app of a device holds it, from every people event it was told, in order.
    fn people_held(peer: &Peer) -> Value {
        let mut held = serde_json::json!({"colours": {}, "meetings": {}});
        for change in peer.told.all("people") {
            if change["whole"] == true {
                held = serde_json::json!({"colours": {}, "meetings": {}});
            }
            if let Some(colours) = change.get("colours") {
                held["colours"] = colours.clone();
            }
            for gone in change["gone"].as_array().into_iter().flatten() {
                held["meetings"].as_object_mut().unwrap().remove(gone.as_str().unwrap());
            }
            for (id, named) in change["meetings"].as_object().unwrap() {
                held["meetings"][id] = named.clone();
            }
        }
        held
    }

    fn naming(meeting: &str, days_before: i64, speakers: &[&str]) -> Meeting {
        let speakers = speakers.iter().map(|name| (*name).to_owned()).collect();
        // Long enough to cross several turns: a sync cut on the way has received some meetings and not others.
        let title = Some("Revue ".repeat(15_000));
        Meeting { started_at: START - time::Duration::days(days_before), speakers, title, ..recorded(meeting, 2) }
    }

    // A first sync tells each meeting with its people, never the whole table again, and makes the table once at its
    // end: what the phone holds then is the table it makes at its next launch. A sync cut on the way too.
    #[test]
    fn a_sync_tells_who_is_who_meeting_by_meeting_and_the_table_once_at_its_end() {
        let brought = [
            naming("recorded-3", 1, &["Zoé", "Adam"]),
            naming("recorded-4", 3, &["Adam", "Inès"]),
            naming("recorded-5", 2, &["Lucas"]),
        ];
        for cut in [false, true] {
            let (phone, computer) = (Peer::new(1, START, &[], &[]), Peer::new(2, START, &brought, &[]));
            let before = phone.told.count("people");
            if cut {
                let text = computer.session.invite("Ordinateur", "127.0.0.1:4242").unwrap();
                let mut duo = Duo::new(phone.session.join(&text, "Téléphone").unwrap(), computer.session.answer());
                // Cut once two meetings received are told with their people, the older second, so that the table made
                // whole moves their colours: the third never comes.
                while phone.told.count("people") < before + 2 {
                    let end = usize::from(!duo.can_act(0));
                    duo.act(end, 64);
                }
                // The socket closes under the phone: the table is made then, not when the app lets its connection go.
                let during = phone.told.count("people");
                duo.sides[0].connection.closed();
                assert_eq!(phone.told.count("people"), during + 1, "made once the connection is cut");
                drop(duo);
            } else {
                pair(&phone, &computer);
            }
            let told = phone.told.all("people").split_off(before);
            assert!(told.iter().all(|change| change.get("whole").is_none()), "{told:?}");
            assert!(told.len() <= brought.len() + 1, "{told:?}");
            // Made whole only at the end: before, each says the meeting it came with, though an older one moves colours.
            let meanwhile = &told[..told.len() - 1];
            assert!(meanwhile.iter().all(|change| change["meetings"].as_object().unwrap().len() == 1), "{told:?}");
            let held = people_held(&phone);
            let relaunched = phone.relaunched();
            assert_eq!(held, people_held(&relaunched), "cut: {cut}");
        }
    }

    #[test]
    fn a_meeting_deleted_here_or_by_a_trace_takes_its_conflicts_with_it() {
        let (phone, computer) = linked_and_apart();
        rename(&phone, "recorded-1", "Revue");
        rename(&computer, "recorded-1", "Point produit");
        connect(&phone, &computer);
        assert_eq!(noted(&phone)[0]["lines"].as_array().unwrap().len(), 1);
        computer.session.apply(Request::Meetings(Change::Delete { meetings: vec![id("recorded-1")] }));
        assert_eq!(noted(&computer), serde_json::json!([]));
        // A copy renamed meanwhile loses to the deletion: no meeting is left to tell it in.
        rename(&phone, "recorded-1", "Revue de sprint");
        connect(&phone, &computer);
        assert_eq!(noted(&computer), serde_json::json!([]));
        assert!(!phone.meetings().contains(&id("recorded-1")));
        assert_eq!(noted(&phone), serde_json::json!([]));
        assert_eq!(noted(&phone.relaunched()), serde_json::json!([]));
    }

    // The meetings told as arrived, with where each came from.
    fn arrivals(peer: &Peer) -> Vec<(Value, Value)> {
        let changed = peer.told.all("changed").into_iter();
        changed
            .filter(|event| event.get("arrived").is_some())
            .map(|event| (event["meeting"]["id"].clone(), event["arrived"].clone()))
            .collect()
    }

    fn unopened(peer: &Peer) -> Value {
        peer.told.last("unopened").unwrap()["meetings"].clone()
    }

    // The first sync with a device copies its history, which is no news. A meeting new since arrives once, told
    // before it is unopened, and stays unopened, relaunch or not, until the user opens it (US-105).
    #[test]
    fn only_a_meeting_new_since_the_first_sync_arrives_and_stays_unopened_until_it_is_opened() {
        let (phone, computer) = linked_and_apart();
        assert_eq!((arrivals(&phone), arrivals(&computer)), (Vec::new(), Vec::new()));
        assert_eq!((unopened(&phone), unopened(&computer)), (serde_json::json!([]), serde_json::json!([])));
        testing::write(computer.folder.path(), 2, &Peer::called(2), &[recorded("recorded-3", 2)]);
        let computer = computer.relaunched();
        connect(&phone, &computer);
        let key = linked_key(&phone, &computer);
        let from_computer = serde_json::json!({"type": "link", "key": key});
        assert_eq!(arrivals(&phone), [(Value::from("recorded-3"), from_computer)]);
        assert_eq!(unopened(&phone), serde_json::json!(["recorded-3"]));
        assert_eq!(arrivals(&computer), Vec::new(), "nothing was new to the computer");
        rename(&computer, "recorded-3", "Point produit");
        connect(&phone, &computer);
        assert_eq!(arrivals(&phone).len(), 1, "a meeting arrives once, whatever changes after");
        let phone = phone.relaunched();
        assert_eq!(unopened(&phone), serde_json::json!(["recorded-3"]));
        let opened =
            |peer: &Peer| peer.session.apply(Request::read(r#"{"type":"opened","meeting":"recorded-3"}"#).unwrap());
        opened(&phone);
        assert_eq!(unopened(&phone), serde_json::json!([]));
        let told = phone.told.count("unopened");
        opened(&phone);
        assert_eq!(phone.told.count("unopened"), told, "opened again, nothing to tell");
    }

    #[test]
    fn a_device_forgotten_takes_its_last_sync_with_it() {
        let (phone, computer) = linked_and_apart();
        let key = linked_key(&phone, &computer);
        phone.session.apply(Request::read(&format!(r#"{{"type":"forgetDevice","key":"{key}"}}"#)).unwrap());
        let phone = phone.relaunched();
        let file = crate::library::testing::synced_file(phone.folder.path(), 1);
        assert_eq!(file.get("devices"), None, "nothing kept of a device forgotten");
    }

    fn reached(peer: &Peer, key: &str, address: &str) {
        let asked = format!(r#"{{"type":"reached","key":"{key}","address":"{address}"}}"#);
        peer.session.apply(Request::read(&asked).unwrap());
    }

    // Where the app that dials reached the other last (rule 37): kept with its last sync, sealed and on this device
    // alone, through the syncs that follow and a launch, for a linked device only, and gone with it.
    #[test]
    fn where_a_device_was_reached_is_kept_with_its_last_sync_until_it_is_forgotten() {
        let (phone, computer) = linked_and_apart();
        let key = linked_key(&phone, &computer);
        let address = |peer: &Peer| peer.told.last("devices").unwrap()["devices"][0]["address"].clone();
        assert_eq!(address(&phone), Value::Null, "nothing until the app says");
        reached(&phone, &key, "192.168.1.20:4242");
        assert_eq!(address(&phone), "192.168.1.20:4242");
        let told = phone.told.count("devices");
        reached(&phone, &key, "192.168.1.20:4242");
        reached(&phone, &"ab".repeat(32), "192.168.1.30:4242");
        assert_eq!(phone.told.count("devices"), told, "the same address, or a key never linked, changes nothing");
        connect(&phone, &computer);
        assert_eq!(address(&phone), "192.168.1.20:4242", "a sync keeps it");
        assert_eq!(address(&computer), Value::Null, "the other is never told");
        let phone = phone.relaunched();
        assert_eq!(address(&phone), "192.168.1.20:4242");
        let file = fs::read(phone.path("synced")).unwrap();
        assert!(!file.windows(b"192.168".len()).any(|bytes| bytes == b"192.168"), "sealed");
        phone.session.apply(Request::read(&format!(r#"{{"type":"forgetDevice","key":"{key}"}}"#)).unwrap());
        reached(&phone, &key, "192.168.1.20:4242");
        let file = crate::library::testing::synced_file(phone.relaunched().folder.path(), 1);
        assert_eq!(file.get("devices"), None, "forgotten, nothing is kept of it");
    }

    // Whether the user syncs with a linked device by hand (rule 41): told with that device, sealed and kept on this one
    // alone, through a sync and a launch, never sent to the other, and gone with the device.
    #[test]
    fn syncing_by_hand_is_a_choice_of_this_device_alone_for_each_linked_device() {
        let by_hand = |peer: &Peer| peer.told.last("devices").unwrap()["devices"][0]["syncByHand"].clone();
        let choose = |peer: &Peer, key: &str, on: bool| {
            peer.session.apply(Request::read(&format!(r#"{{"type":"syncByHand","key":"{key}","on":{on}}}"#)).unwrap());
        };
        let (phone, computer) = linked_and_apart();
        let key = linked_key(&phone, &computer);
        assert_eq!(by_hand(&phone), Value::Null, "on its own until the user chooses");
        choose(&phone, &key, true);
        assert_eq!(by_hand(&phone), true);
        let told = phone.told.count("devices");
        choose(&phone, &key, true);
        choose(&phone, &"ab".repeat(32), true);
        assert_eq!(phone.told.count("devices"), told, "the same choice, or a key never linked, tells nothing");
        connect(&phone, &computer);
        assert_eq!(by_hand(&phone), true, "a sync keeps it");
        assert_eq!(by_hand(&computer), Value::Null, "the other is never told");
        let file = fs::read(phone.path("synced")).unwrap();
        assert!(!file.windows(b"syncByHand".len()).any(|bytes| bytes == b"syncByHand"), "sealed");
        let phone = phone.relaunched();
        assert_eq!(by_hand(&phone), true);
        choose(&phone, &key, false);
        assert_eq!(by_hand(&phone), Value::Null);
        choose(&phone, &key, true);
        phone.session.apply(Request::read(&format!(r#"{{"type":"forgetDevice","key":"{key}"}}"#)).unwrap());
        let file = crate::library::testing::synced_file(phone.relaunched().folder.path(), 1);
        assert_eq!(file.get("syncByHand"), None, "forgotten, nothing is kept of it");
    }

    // A newer app keeps more of a device than this one knows: a sync here keeps it, with the address.
    #[test]
    fn a_sync_keeps_what_a_newer_app_kept_of_the_device() {
        let (phone, computer) = linked_and_apart();
        let key = linked_key(&phone, &computer);
        reached(&phone, &key, "192.168.1.20:4242");
        let mut file = crate::library::testing::synced_file(phone.folder.path(), 1);
        file["devices"][&key]["hint"] = "kept".into();
        crate::library::testing::keep_synced_file(phone.folder.path(), 1, file);
        let phone = phone.relaunched();
        *phone.hour.lock().unwrap() = START + time::Duration::minutes(10);
        connect(&phone, &computer);
        let kept = &crate::library::testing::synced_file(phone.folder.path(), 1)["devices"][&key];
        assert_eq!(
            (&kept["syncedAt"], &kept["address"], &kept["hint"]),
            (&Value::from("2026-12-02T10:10:00Z"), &Value::from("192.168.1.20:4242"), &Value::from("kept"))
        );
    }

    #[test]
    fn a_connection_between_devices_that_are_equal_sends_no_document_and_no_audio() {
        let (phone, computer) = linked_and_apart();
        let duo = connect(&phone, &computer);
        let [from_phone, from_computer] = duo.ended();
        assert_eq!((counts(from_phone), counts(from_computer)), ((0, 0), (0, 0)));
        // The two inventories and the ends: a few hundred bytes, and the one frame of each.
        assert!(duo.largest < 2_000, "{} bytes", duo.largest);
        rename(&computer, "recorded-2", "Revue");
        let duo = connect(&computer, &phone);
        let [_, from_phone] = duo.ended();
        assert_eq!(counts(from_phone), (1, 0), "only what differs goes");
        assert_eq!(phone.inventory(), computer.inventory());
    }

    #[test]
    fn five_minutes_of_two_tracks_never_come_in_a_turn_of_more_than_four_frames() {
        let (one, two) = (id("recorded-1"), id("recorded-2"));
        let phone = Peer::new(1, START, &[recorded("recorded-1", 1)], &[(&one, 300, 2)]);
        let computer = Peer::new(2, START, &[recorded("recorded-2", 2)], &[(&two, 2, 1)]);
        let duo = pair(&computer, &phone);
        assert_eq!(counts(duo.ended()[0]).1, 1);
        assert!(duo.largest <= MOST_SENT, "{} bytes", duo.largest);
        assert!(duo.buffered <= MOST_BUFFERED, "{} bytes in memory", duo.buffered);
        assert!(duo.largest > MOST_SENT - 4 * 200, "a turn is as full as it may be: {} bytes", duo.largest);
        assert_eq!(computer.audio("recorded-1", 2), phone.audio("recorded-1", 2));
        assert_eq!(computer.audio("recorded-1", 2).len(), 300);
        assert!(!computer.has_part("recorded-1"));
        let (a, b) =
            (fs::read(computer.path("recorded-1.audio")).unwrap(), fs::read(phone.path("recorded-1.audio")).unwrap());
        assert_eq!(a.len(), b.len());
        assert_ne!(a, b, "sealed again under the key of this device, with a salt of its own");
    }

    #[test]
    fn a_key_that_is_not_known_is_refused_by_the_first_turn_and_no_text_is_a_connection() {
        let (phone, _) = phone_and_computer();
        assert!(phone.session.dial("not a key").is_none());
        assert!(phone.session.join("not a qr", "x").is_none());
        let stranger = "7".repeat(64);
        let mut connection = phone.session.dial(&stranger).unwrap();
        let turn = connection.receive(&[]);
        assert_eq!(said(&turn.end.unwrap()), serde_json::json!({"type": "refused", "why": "unknown"}));
        assert!(turn.send.is_empty() && !turn.more);
        assert!(connection.receive(&[1, 2, 3]).end.is_none(), "a connection over says nothing more");
    }

    // An app drops a connection when the garbage collector comes, not when it is over: a core reopened meanwhile would
    // be Busy for as long.
    #[test]
    fn a_connection_over_holds_nothing_of_the_session() {
        let (phone, computer) = linked_and_apart();
        let synced = connect(&phone, &computer);
        let refused = phone.session.dial(&"7".repeat(64)).unwrap();
        let mut cut = phone.session.dial(&linked_key(&phone, &computer)).unwrap();
        assert!(cut.receive(&[]).end.is_none());
        assert!(matches!(cut.closed().end, Some(Over::Cut { opened: false, .. })));
        let mut opened = phone.session.answer();
        assert!(opened.closed().end.is_some());
        let phone = phone.relaunched();
        assert!(phone.meetings().contains(&id("recorded-1")));
        drop((synced, refused, cut, opened));
    }

    #[test]
    fn a_device_forgotten_is_refused_by_the_first_turn_from_both_ends() {
        let (phone, computer) = linked_and_apart();
        let key = linked_key(&phone, &computer);
        phone.session.apply(Request::read(&format!(r#"{{"type":"forgetDevice","key":"{key}"}}"#)).unwrap());
        assert_eq!(phone.told.last("devices").unwrap()["devices"], serde_json::json!([]));
        let refused = phone.session.dial(&key).unwrap().receive(&[]).end.unwrap();
        assert_eq!(said(&refused), serde_json::json!({"type": "refused", "why": "forgotten"}));
        // The other, which does not know it yet, is told by the one it dials.
        let key = linked_key(&computer, &phone);
        let mut duo = Duo::new(computer.session.dial(&key).unwrap(), phone.session.answer());
        duo.run();
        assert_eq!(said(duo.ended()[0]), serde_json::json!({"type": "refused", "why": "forgotten"}));
    }

    #[test]
    fn a_socket_that_closes_says_whether_the_devices_had_opened() {
        let cut = |opened| serde_json::json!({"type": "cut", "opened": opened});
        let (phone, computer) = linked_and_apart();
        let key = linked_key(&phone, &computer);
        let mut opening = Duo::new(phone.session.dial(&key).unwrap(), computer.session.answer());
        opening.act(0, usize::MAX);
        opening.cut(0);
        opening.run();
        assert_eq!(opening.ended().map(said), [cut(false), cut(false)]);

        // Cut in the middle of an audio: opened, and what was received is still there.
        let long = id("recorded-3");
        let far = Peer::new(3, START, &[recorded("recorded-3", 3)], &[]);
        let near = Peer::new(4, START, &[], &[]);
        pair(&near, &far);
        far.record(&long, 300, 2);
        let mut opened = Duo::new(near.session.dial(&linked_key(&near, &far)).unwrap(), far.session.answer());
        while !near.has_part("recorded-3") {
            assert!(!opened.is_over());
            opened.step();
        }
        opened.cut(0);
        opened.run();
        assert_eq!(opened.ended().map(said), [cut(true), cut(true)]);
        assert!(near.has_part("recorded-3") && !near.has_audio("recorded-3"));
    }

    // A computer listens all the time: the end of the QR it shows must stand apart from the synchronisations of its
    // devices, and a stranger stays out of both.
    #[test]
    fn the_ends_of_a_pairing_say_so_and_no_other_does() {
        let pairing = |over: &Over| said(over).get("pairing").cloned();
        let (phone, computer) = (Peer::new(1, START, &[], &[]), Peer::new(2, START, &[], &[]));
        assert_eq!(
            pair(&phone, &computer).ended().map(pairing),
            [Some(serde_json::json!(true)), Some(serde_json::json!(true))]
        );
        assert_eq!(connect(&phone, &computer).ended().map(pairing), [None, None]);

        // A QR used up is refused at its header, which said it was a pairing: the one who scans hears nothing.
        let text = computer.session.invite("Ordinateur", "127.0.0.1:4242").unwrap();
        Duo::new(phone.session.join(&text, "Téléphone").unwrap(), computer.session.answer()).run();
        let mut again = Duo::new(phone.session.join(&text, "Téléphone").unwrap(), computer.session.answer());
        again.run();
        let ended = [
            serde_json::json!({"type": "cut", "opened": false, "pairing": true}),
            serde_json::json!({"type": "refused", "why": "expired", "pairing": true}),
        ];
        assert_eq!(again.ended().map(said), ended);

        // Refused before a word, the one who scans knows it was a pairing all the same.
        let own = phone.session.invite("Téléphone", "127.0.0.1:4242").unwrap();
        let refused = phone.session.join(&own, "Téléphone").unwrap().receive(&[]).end.unwrap();
        assert_eq!(said(&refused), serde_json::json!({"type": "refused", "why": "broken", "pairing": true}));

        // A stranger who says nothing, or a header that is none: no pairing to tell.
        assert_eq!(
            said(&computer.session.answer().closed().end.unwrap()),
            serde_json::json!({"type": "cut", "opened": false})
        );
        let broken = computer.session.answer().receive(&[0, 9, b'N', b'T', b'T', b'L', b'I', b'N', b'K', b'2', b'X']);
        assert_eq!(said(&broken.end.unwrap()), serde_json::json!({"type": "refused", "why": "broken"}));
    }

    #[test]
    fn a_cut_transfer_resumes_where_it_was_and_the_result_is_whole() {
        let long = id("recorded-3");
        let (far, near, control) = (
            Peer::new(3, START, &[recorded("recorded-3", 3)], &[]),
            Peer::new(4, START, &[], &[]),
            Peer::new(5, START, &[], &[]),
        );
        pair(&near, &far);
        pair(&control, &far);
        far.record(&long, 300, 2);
        let whole = connect(&control, &far).sent[1];

        let mut first = Duo::new(near.session.dial(&linked_key(&near, &far)).unwrap(), far.session.answer());
        while !near.has_part("recorded-3") {
            first.step();
        }
        // A few turns more, so that a good part of the audio is kept.
        (0..3).for_each(|_| first.step());
        first.cut(0);
        first.run();
        assert!(near.has_part("recorded-3"));

        let second = connect(&near, &far);
        assert!(second.sent[1] < whole, "{} bytes after the cut, {whole} for the whole", second.sent[1]);
        // What was on its way when the socket went is the most that is sent twice, and the inventories once more.
        assert!(
            first.sent[1] + second.sent[1] <= whole + MOST_SENT + whole / 100,
            "{} + {} against {whole}",
            first.sent[1],
            second.sent[1]
        );
        assert!(near.has_audio("recorded-3") && !near.has_part("recorded-3"));
        assert_eq!(near.audio("recorded-3", 2), far.audio("recorded-3", 2));
        assert_eq!(counts(second.ended()[0]).1, 1);
    }

    #[test]
    fn two_connections_to_one_device_write_the_same_audio_once_and_it_comes_whole() {
        let long = id("recorded-3");
        let (far, near) = (Peer::new(3, START, &[recorded("recorded-3", 3)], &[]), Peer::new(4, START, &[], &[]));
        pair(&near, &far);
        far.record(&long, 120, 2);
        let key = linked_key(&near, &far);
        let mut duos: Vec<Duo> =
            (0..2).map(|_| Duo::new(near.session.dial(&key).unwrap(), far.session.answer())).collect();
        while duos.iter().any(|duo| !duo.is_over()) {
            for duo in duos.iter_mut().filter(|duo| !duo.is_over()) {
                duo.step();
            }
        }
        let audios: u64 = duos.iter().map(|duo| counts(duo.ended()[0]).1).sum();
        assert_eq!(audios, 1, "one asked for it, the other was told to wait");
        assert!(near.has_audio("recorded-3") && !near.has_part("recorded-3"));
        assert_eq!(near.audio("recorded-3", 2), far.audio("recorded-3", 2));
    }

    #[test]
    fn an_audio_erased_where_it_was_recorded_does_not_come_back_and_its_part_goes() {
        let long = id("recorded-3");
        let (far, near) = (Peer::new(3, START, &[recorded("recorded-3", 3)], &[]), Peer::new(4, START, &[], &[]));
        pair(&near, &far);
        far.record(&long, 300, 2);
        let mut cut = Duo::new(near.session.dial(&linked_key(&near, &far)).unwrap(), far.session.answer());
        while !near.has_part("recorded-3") {
            cut.step();
        }
        cut.cut(0);
        cut.run();
        assert!(near.has_part("recorded-3"));

        far.session.apply(Request::Settings(Choice { keep_audio: Some(KeepAudio::UntilHeard) }));
        far.tidy();
        assert!(!far.has_audio("recorded-3"));
        let duo = connect(&near, &far);
        assert_eq!(counts(duo.ended()[0]).1, 0);
        assert!(!near.has_part("recorded-3") && !near.has_audio("recorded-3"));
        assert!(near.session.meeting(&long).unwrap().audio_erased_at.is_some());
    }

    #[test]
    fn a_meeting_being_recorded_is_neither_offered_nor_served_until_it_stops() {
        let (phone, computer) = linked_and_apart();
        phone.session.apply(Request::Recorder(Command::Start { tracks: 1, offset_minutes: 0 }));
        phone.hears(3_000);
        let recording = phone.session.holding().expect("the meeting is held from its first sound");
        let name = recording.as_str().to_owned();
        assert!(!phone.inventory().documents.keys().any(|held| held.to_string().contains(&name)));
        assert!(!phone.inventory().audio.contains_key(&recording));

        connect(&computer, &phone);
        assert!(computer.session.meeting(&recording).is_err() && !computer.has_audio(&name));
        phone.session.apply(Request::Recorder(Command::Stop));
        phone.session.settled();
        connect(&computer, &phone);
        assert!(computer.session.meeting(&recording).is_ok() && computer.has_audio(&name));
    }

    #[test]
    fn a_device_forgotten_during_the_synchronisation_is_served_nothing_and_its_documents_are_refused() {
        let (phone, computer) = linked_and_apart();
        rename(&computer, "recorded-2", "Revue");
        let key = linked_key(&phone, &computer);
        let mut duo = Duo::new(phone.session.dial(&key).unwrap(), computer.session.answer());
        // Up to the first document on its way.
        while duo.sent[1] < 1_000 && !duo.is_over() {
            duo.step();
        }
        phone.session.apply(Request::ForgetDevice(PublicKey::parse(&key).unwrap()));
        duo.run();
        assert_eq!(said(duo.ended()[0])["type"], "refused");
        assert_eq!(said(duo.ended()[0])["why"], "forgotten");
        assert_eq!(phone.session.meeting(&id("recorded-2")).unwrap().title, None, "nothing applied after the oblivion");
    }

    // An app that is at fault must not make every device forget this one, nor a key nobody linked: only the user's choice
    // of a device linked here goes (ADR 0020, rule 33).
    #[test]
    fn forgetting_a_device_asks_for_one_linked_here_and_never_this_one() {
        let (phone, computer) = linked_and_apart();
        let own = PublicKey::parse(&phone.session.library().identity().unwrap().public().to_string()).unwrap();
        let stranger = PublicKey::parse(&"7".repeat(64)).unwrap();
        let before = (phone.inventory().documents[&Name::Devices], phone.told.last("devices"));
        for key in [own, stranger] {
            phone.session.apply(Request::ForgetDevice(key));
            assert_eq!((phone.inventory().documents[&Name::Devices], phone.told.last("devices")), before);
        }
        let key = PublicKey::parse(&linked_key(&phone, &computer)).unwrap();
        phone.session.apply(Request::ForgetDevice(key));
        assert_ne!(phone.inventory().documents[&Name::Devices], before.0);
        assert_eq!(phone.told.last("devices").unwrap()["devices"], serde_json::json!([]));
    }

    // The phone, listening, for the computer it knows.
    fn listening(phone: &Peer, computer: &Peer) -> Exchange {
        let key = PublicKey::parse(&linked_key(phone, computer)).unwrap();
        Exchange::linked(phone.session.clone(), key, false, false)
    }

    fn bytes_of(peer: &Peer, name: &Name) -> Vec<u8> {
        peer.session.library().document(name).unwrap().bytes().unwrap()
    }

    #[test]
    fn a_document_that_cannot_be_read_is_left_and_the_others_still_pass() {
        let (phone, computer) = linked_and_apart();
        rename(&computer, "recorded-2", "Revue");
        computer.session.apply(Request::Settings(Choice { keep_audio: Some(KeepAudio::Week) }));
        let mut exchange = listening(&phone, &computer);
        let mut out = Outgoing::default();
        let say = |exchange: &mut Exchange, out: &mut Outgoing, message| exchange.receive(message, out);
        say(&mut exchange, &mut out, Message::Inventory(computer.inventory())).unwrap();
        say(&mut exchange, &mut out, Message::Want(Want::default())).unwrap();
        let damaged = Message::Document { name: Name::Meeting(id("recorded-2")), bytes: br#"{"version":99}"#.to_vec() };
        say(&mut exchange, &mut out, damaged).unwrap();
        let settings = Message::Document { name: Name::Settings, bytes: bytes_of(&computer, &Name::Settings) };
        say(&mut exchange, &mut out, settings).unwrap();
        say(&mut exchange, &mut out, Message::Over(Vec::new())).unwrap();
        exchange.send(&mut out, ROOM).unwrap();
        assert!(exchange.is_done());
        assert_eq!(synced(&exchange.finish())["documents"], 1, "the settings were taken, the damaged meeting left");
        assert_eq!(phone.session.meeting(&id("recorded-2")).unwrap().title, None);
        // A document nobody asked for is a fault, whatever it holds.
        let mut exchange = listening(&phone, &computer);
        say(&mut exchange, &mut out, Message::Inventory(Inventory::default())).unwrap();
        say(&mut exchange, &mut out, Message::Want(Want::default())).unwrap();
        let unasked = Message::Document { name: Name::Settings, bytes: Vec::new() };
        assert_eq!(say(&mut exchange, &mut out, unasked), Err(Refused::Broken));
    }

    #[test]
    fn a_meeting_this_device_cannot_read_is_not_asked_and_the_others_still_pass() {
        let nine = id("recorded-9");
        let phone = Peer::with_files(1, &[recorded("recorded-1", 1)], &[("recorded-9.notitia", br#"{"version":99}"#)]);
        let computer = Peer::new(2, START, &[recorded("recorded-2", 2), recorded("recorded-9", 2)], &[]);
        pair(&phone, &computer);
        rename(&computer, "recorded-2", "Revue");
        let duo = connect(&phone, &computer);
        assert_eq!(counts(duo.ended()[0]), (1, 0));
        assert!(phone.session.meeting(&nine).is_err());
        assert_eq!(fs::read(phone.path("recorded-9.notitia")).unwrap(), br#"{"version":99}"#);
    }

    #[test]
    fn the_turn_that_opens_the_channel_carries_the_inventory_of_the_one_who_opens() {
        let (phone, computer) = linked_and_apart();
        let key = linked_key(&phone, &computer);
        let mut duo = Duo::new(phone.session.dial(&key).unwrap(), computer.session.answer());
        let opened = |duo: &Duo| matches!(duo.sides[0].connection.stage, Stage::Exchange { .. });
        while !opened(&duo) {
            let sent = duo.sent[0];
            duo.step();
            if opened(&duo) {
                assert!(duo.sent[0] > sent, "the turn that opens says something");
                assert!(!duo.sides[0].more, "and all it has to say: the inventory goes with it");
            }
        }
        duo.run();
        assert_eq!(counts(duo.ended()[0]), (0, 0));
    }

    #[test]
    fn a_device_forgotten_while_it_is_served_is_served_nothing_and_what_it_sends_is_refused() {
        let (phone, computer) = linked_and_apart();
        rename(&phone, "recorded-1", "Point");
        rename(&computer, "recorded-2", "Revue");
        let key = linked_key(&phone, &computer);
        let mut duo = Duo::new(phone.session.dial(&key).unwrap(), computer.session.answer());
        let exchanging =
            |duo: &Duo| duo.sides.iter().all(|side| matches!(side.connection.stage, Stage::Exchange { .. }));
        while !exchanging(&duo) {
            duo.step();
        }
        let forgotten = linked_key(&computer, &phone);
        computer.session.apply(Request::ForgetDevice(PublicKey::parse(&forgotten).unwrap()));
        duo.run();
        assert_eq!(said(duo.ended()[1]), serde_json::json!({"type": "refused", "why": "forgotten"}));
        assert_eq!(computer.session.meeting(&id("recorded-1")).unwrap().title, None, "what it sent was refused");
        assert_eq!(phone.session.meeting(&id("recorded-2")).unwrap().title, None, "and nothing more was served");
    }

    // A deletion and a copy edited elsewhere: the one holding the trace asks for the copy and learns what it said, the other
    // takes the trace, so that the two hold the same after one connection and not after two (ADR 0020, rule 28).
    #[test]
    fn a_deletion_and_a_copy_edited_elsewhere_are_equal_after_one_connection() {
        for deleter_opens in [true, false] {
            let (phone, computer) = linked_and_apart();
            computer.session.apply(Request::Meetings(Change::Delete { meetings: vec![id("recorded-2")] }));
            rename(&phone, "recorded-2", "Revue");
            let duo = if deleter_opens { connect(&computer, &phone) } else { connect(&phone, &computer) };
            assert!(duo.ended().into_iter().all(|over| said(over)["type"] == "synced"));
            assert_eq!(phone.inventory().documents, computer.inventory().documents, "deleter opens: {deleter_opens}");
            assert!(phone.session.meeting(&id("recorded-2")).is_err(), "the deletion wins over the copy");
            let lost: usize =
                duo.ended().into_iter().map(|over| said(over)["conflicts"].as_array().unwrap().len()).sum();
            assert!(lost > 0, "the copy told what the deletion had not seen");
        }
    }

    #[test]
    fn a_meeting_deleted_after_the_inventory_is_served_as_its_deletion() {
        let (phone, computer) = linked_and_apart();
        rename(&computer, "recorded-2", "Revue");
        let mut exchange = listening(&computer, &phone);
        let (mut out, mut messages) = (Outgoing::default(), Messages::default());
        let name = Name::Meeting(id("recorded-2"));
        let mut say = |exchange: &mut Exchange, message| exchange.receive(message, &mut out).unwrap();
        say(&mut exchange, Message::Inventory(phone.inventory()));
        say(&mut exchange, Message::Want(Want { documents: [name].into(), audio: BTreeMap::new() }));
        computer.session.apply(Request::Meetings(Change::Delete { meetings: vec![id("recorded-2")] }));
        say(&mut exchange, Message::Over(Vec::new()));
        exchange.send(&mut out, ROOM).unwrap();
        messages.push(out.take(ROOM));
        let mut sent = Vec::new();
        while let Some(message) = messages.next().unwrap() {
            sent.push(message);
        }
        let served = sent.iter().find_map(|message| match message {
            Message::Document { name, .. } => Some(name.clone()),
            _ => None,
        });
        assert_eq!(served, Some(Name::Deleted(id("recorded-2"))));
        // And the one that asked for the copy takes its deletion for it, and nothing else unasked.
        let mut taker = listening(&phone, &computer);
        let mut out = Outgoing::default();
        let mut hear = |message| taker.receive(message, &mut out);
        hear(Message::Inventory(computer.inventory())).unwrap();
        hear(Message::Want(Want::default())).unwrap();
        let deletion = Message::Document {
            name: Name::Deleted(id("recorded-2")),
            bytes: bytes_of(&computer, &Name::Deleted(id("recorded-2"))),
        };
        assert_eq!(hear(deletion), Ok(()));
    }

    // The messages of a whole synchronisation as the opener says it: what each state of an exchange reads, whole.
    fn conversation(computer: &Peer) -> Vec<u8> {
        let name = Name::Meeting(id("recorded-2"));
        let messages = [
            Message::Inventory(computer.inventory()),
            Message::Want(Want { documents: [name.clone()].into(), audio: BTreeMap::new() }),
            Message::Document { bytes: bytes_of(computer, &name), name },
            Message::Over(Vec::new()),
        ];
        messages.iter().flat_map(|message| message.encode().unwrap()).collect()
    }

    #[test]
    fn bytes_damaged_in_any_way_and_given_to_an_exchange_of_either_side_end_it_or_pass_never_panic() {
        let (phone, computer) = linked_and_apart();
        rename(&computer, "recorded-2", "Revue");
        let key = PublicKey::parse(&linked_key(&phone, &computer)).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let witness = fs::read(fixtures.join("exchange-v1.wire")).unwrap();
        let witness_v2 = fs::read(fixtures.join("exchange-v2.wire")).unwrap();
        let good = conversation(&computer);
        each_damaged(&[&witness, &witness_v2, &good], 300, |bytes| {
            for opens in [false, true] {
                let mut exchange = Exchange::linked(phone.session.clone(), key, opens, false);
                let (mut out, mut messages) = (Outgoing::default(), Messages::default());
                exchange.send(&mut out, ROOM).unwrap();
                messages.push(bytes);
                while let Ok(Some(message)) = messages.next() {
                    if exchange.receive(message, &mut out).is_err() || exchange.send(&mut out, ROOM).is_err() {
                        break;
                    }
                }
            }
        });
    }

    #[test]
    fn audio_is_neither_offered_nor_taken_past_30_days_by_the_clock_of_the_one_who_judges() {
        let (one, two) = (id("recorded-1"), id("recorded-2"));
        // The meetings began on 10 November: 30 days old on 10 December.
        let late = START + time::Duration::days(9);
        let phone = Peer::new(1, late, &[recorded("recorded-1", 1)], &[(&one, 3, 1)]);
        let computer = Peer::new(2, START, &[recorded("recorded-2", 2)], &[(&two, 2, 1)]);
        let duo = pair(&phone, &computer);
        assert_eq!(counts(duo.ended()[0]).1, 0);
        assert_eq!(counts(duo.ended()[1]).1, 0);
        // The phone refuses a copy it would erase at once, and does not offer what it will.
        assert!(!phone.has_audio("recorded-2") && !computer.has_audio("recorded-1"));
        assert_eq!(phone.inventory().documents, computer.inventory().documents);
    }

    #[test]
    fn no_bytes_given_to_a_connection_make_it_panic() {
        let (phone, computer) = linked_and_apart();
        let key = linked_key(&phone, &computer);
        let mut draw = Draw(7);
        for _ in 0..200 {
            let mut connections = [phone.session.dial(&key).unwrap(), phone.session.answer()];
            for connection in &mut connections {
                for _ in 0..5 {
                    let size = draw.below(80_000);
                    let bytes: Vec<u8> = (0..size).map(|_| draw.next() as u8).collect();
                    let turn = connection.receive(&bytes);
                    if turn.end.is_some() {
                        break;
                    }
                }
            }
        }
    }
}
