use std::mem;
use std::sync::Arc;

use serde::Serialize;

use super::exchange::{Exchange, Told};
use super::message::{Messages, Outgoing};
use super::{FRAMES_PER_TURN, Over, Turn};
use crate::meeting::MeetingId;
use crate::secret::code::{Code, Cost};
use crate::secret::{SALT_BYTES, SEAL_BYTES, Seal, random};
use crate::session::Session;

// A meeting sent as a file (docs/adr/0020-lien-entre-appareils.md, rule 40): the messages of a connection one way, as a
// device would send them to another that asked for all of it, sealed under a key drawn from a code.
//
//   NTTFILE1             the mark, the version of the envelope: a newer one is told, never read
//   cost                 u32 big-endian each: kibibytes, passes and lanes of Argon2id, bounded before they are paid
//   salt                 32 bytes
//   pieces               u32 big-endian (the length of what follows, the high bit set on the last), then the clear
//                        bytes of at most 64 KiB sealed under the key, about the header, their rank and whether they
//                        are the last: a piece moved, dropped, cut off or added after the last is refused
//
// The clear bytes are the messages of the link (connection/message.rs): an inventory of the meetings, their documents,
// their audio second by second, then `Over`. The reader merges them as a device's (connection/exchange.rs).

const MARK: &[u8; 8] = b"NTTFILE1";
// What every version of the envelope begins with: a file that does not is no file of Notitia.
const BRAND: &[u8; 7] = b"NTTFILE";
const COST_BYTES: usize = 12;
const HEADER_BYTES: usize = MARK.len() + COST_BYTES + SALT_BYTES;
const LENGTH_BYTES: usize = 4;
const LAST: u32 = 1 << 31;
// The clear bytes of a piece.
const PIECE_BYTES: usize = 64 * 1024;
const PURPOSE: &str = "notitia file 1";

// How a file ended, as the app reads it: counts and identifiers of meetings, never a word of one (product rule 1).
#[derive(Serialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FileEnd {
    // Every byte of the file was handed out: `meetings` documents in it, and `audios` audio whole.
    Written { meetings: usize, audios: usize },
    Imported(Imported),
    Refused { why: FileRefused },
    // The app stopped writing before the end: what it wrote is no file.
    Cut,
}

// The meetings of the file this device now keeps, the audio it took whole, the values lost to it or by it, and the
// meetings a deletion made here keeps out.
#[derive(Serialize)]
#[cfg_attr(test, derive(Debug))]
pub struct Imported {
    pub(super) meetings: Vec<MeetingId>,
    pub(super) audios: usize,
    pub(super) conflicts: Vec<Told>,
    pub(super) deleted: Vec<MeetingId>,
}

impl FileEnd {
    pub(super) fn absent() -> Self {
        Self::Refused { why: FileRefused::Absent }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(rename_all = "camelCase")]
pub enum FileRefused {
    // The code does not open it: another code, or a first piece damaged, which nothing tells apart.
    Code,
    // Not a file of Notitia.
    Foreign,
    // Written by a newer app: this one is the one to update.
    Newer,
    // Damaged, cut short, or forged past its first piece.
    Broken,
    // This device cannot draw a key now: the system gave no randomness, or not the memory the code asks for.
    Locked,
    // Nothing to write: the meeting is gone, being recorded, or cannot be read.
    Absent,
}

pub(super) struct Parcel {
    stage: Stage,
}

enum Stage {
    // The key is drawn at the first turn, which the app makes on a thread of its own.
    Writing { session: Arc<Session>, meetings: Vec<MeetingId>, code: Code, cost: Cost },
    Sealing(Box<Sealing>),
    // The header is not whole yet.
    Reading { session: Arc<Session>, code: Code, input: Vec<u8> },
    Unsealing(Box<Unsealing>),
    Over,
}

struct Sealing {
    pieces: Pieces,
    exchange: Exchange,
    outgoing: Outgoing,
}

struct Unsealing {
    pieces: Pieces,
    exchange: Exchange,
    incoming: Messages,
    input: Vec<u8>,
}

// The key of a file and where it is in it.
struct Pieces {
    seal: Seal,
    header: Vec<u8>,
    rank: u64,
}

impl Pieces {
    // The header of the file, its rank and whether it is the last are sealed with each piece.
    fn about(&self, last: bool) -> Vec<u8> {
        [self.header.as_slice(), &self.rank.to_be_bytes(), &[u8::from(last)]].concat()
    }

    fn seal(&mut self, clear: &[u8], last: bool) -> Option<Vec<u8>> {
        let sealed = self.seal.seal(&self.about(last), clear).ok()?;
        let length = u32::try_from(sealed.len()).ok()? | if last { LAST } else { 0 };
        self.rank += 1;
        Some([length.to_be_bytes().as_slice(), &sealed].concat())
    }

    // The next piece whole, its clear bytes and whether it is the last, None while it is not whole. The first piece
    // that does not open says the code is not this file's.
    fn open(&mut self, input: &mut Vec<u8>) -> Result<Option<(Vec<u8>, bool)>, FileRefused> {
        let Some((length, rest)) = input.split_first_chunk::<LENGTH_BYTES>() else { return Ok(None) };
        let word = u32::from_be_bytes(*length);
        let (last, length) = (word & LAST != 0, (word & !LAST) as usize);
        if !(SEAL_BYTES..=SEAL_BYTES + PIECE_BYTES).contains(&length) {
            return Err(FileRefused::Broken);
        }
        let Some(sealed) = rest.get(..length) else { return Ok(None) };
        let refused = if self.rank == 0 { FileRefused::Code } else { FileRefused::Broken };
        let clear = self.seal.open(&self.about(last), sealed).map_err(|_| refused)?;
        input.drain(..LENGTH_BYTES + length);
        self.rank += 1;
        Ok(Some((clear, last)))
    }
}

impl Parcel {
    pub fn writing(session: Arc<Session>, meetings: Vec<MeetingId>, code: Code, cost: Cost) -> Self {
        Self { stage: Stage::Writing { session, meetings, code, cost } }
    }

    pub fn reading(session: Arc<Session>, code: Code) -> Self {
        Self { stage: Stage::Reading { session, code, input: Vec::new() } }
    }

    // As a connection: the bytes of the file read, none while it is written. Never fails: whatever goes wrong is the
    // end of the file, and `end` says how.
    pub fn receive(&mut self, bytes: &[u8]) -> Turn {
        let mut turn = Turn::default();
        let ended = match mem::replace(&mut self.stage, Stage::Over) {
            Stage::Writing { session, meetings, code, cost } => self.begin(session, meetings, &code, cost, &mut turn),
            Stage::Sealing(sealing) => self.write(sealing, &mut turn),
            Stage::Reading { session, code, mut input } => {
                input.extend_from_slice(bytes);
                self.open(session, code, input)
            }
            Stage::Unsealing(mut unsealing) => {
                unsealing.input.extend_from_slice(bytes);
                self.read(unsealing)
            }
            Stage::Over => None,
        };
        if let Some(end) = ended {
            turn.more = false;
            turn.end = Some(end);
        }
        turn
    }

    // The app stopped: a file not written to its end is no file, one not read to its last piece is broken. None when
    // it had ended.
    pub fn closed(&mut self) -> Option<Over> {
        let why = match mem::replace(&mut self.stage, Stage::Over) {
            Stage::Writing { .. } | Stage::Sealing(_) => return Some(Over::Filed(FileEnd::Cut)),
            Stage::Reading { input, .. } if input.starts_with(BRAND) => FileRefused::Broken,
            Stage::Reading { .. } => FileRefused::Foreign,
            Stage::Unsealing(_) => FileRefused::Broken,
            Stage::Over => return None,
        };
        Some(refused(why))
    }

    fn begin(
        &mut self,
        session: Arc<Session>,
        meetings: Vec<MeetingId>,
        code: &Code,
        cost: Cost,
        turn: &mut Turn,
    ) -> Option<Over> {
        let Ok(salt) = random::<SALT_BYTES>() else { return Some(refused(FileRefused::Locked)) };
        let header = [MARK.as_slice(), &cost_bytes(cost), &salt].concat();
        let Ok(seal) = code.key(&salt, cost).and_then(|key| key.derive(PURPOSE, &salt)) else {
            return Some(refused(FileRefused::Locked));
        };
        turn.send.extend_from_slice(&header);
        let pieces = Pieces { seal, header, rank: 0 };
        let sealing = Sealing { pieces, exchange: Exchange::writing(session, meetings), outgoing: Outgoing::default() };
        self.write(Box::new(sealing), turn)
    }

    // At most a turn of pieces: the exchange reads from the disk only what they hold.
    fn write(&mut self, mut sealing: Box<Sealing>, turn: &mut Turn) -> Option<Over> {
        let Sealing { pieces, exchange, outgoing } = sealing.as_mut();
        if exchange.send(outgoing, FRAMES_PER_TURN * PIECE_BYTES).is_err() {
            return Some(refused(FileRefused::Broken));
        }
        for _ in 0..FRAMES_PER_TURN {
            let last = exchange.is_done() && outgoing.waiting() <= PIECE_BYTES;
            let clear = outgoing.take(PIECE_BYTES);
            if clear.is_empty() && !last {
                break;
            }
            let Some(piece) = pieces.seal(clear, last) else { return Some(refused(FileRefused::Locked)) };
            turn.send.extend_from_slice(&piece);
            if last {
                let Sealing { exchange, .. } = *sealing;
                return Some(exchange.finish());
            }
        }
        turn.more = true;
        self.stage = Stage::Sealing(sealing);
        None
    }

    // The header, once whole: a file of another kind or of a newer app is told before the code costs anything, and a
    // cost no phone affords is refused before it is paid.
    fn open(&mut self, session: Arc<Session>, code: Code, input: Vec<u8>) -> Option<Over> {
        let brand = input.len().min(BRAND.len());
        if input[..brand] != BRAND[..brand] {
            return Some(refused(FileRefused::Foreign));
        }
        match input.get(BRAND.len()) {
            Some(version) if version == &MARK[BRAND.len()] => {}
            Some(version) if version.is_ascii_digit() && *version > MARK[BRAND.len()] => {
                return Some(refused(FileRefused::Newer));
            }
            Some(_) => return Some(refused(FileRefused::Foreign)),
            None => {}
        }
        if input.len() < HEADER_BYTES {
            self.stage = Stage::Reading { session, code, input };
            return None;
        }
        let (header, rest) = input.split_at(HEADER_BYTES);
        let (costed, salt) = header[MARK.len()..].split_at(COST_BYTES);
        let Some(cost) = cost_of(costed).filter(|cost| cost.affordable()) else {
            return Some(refused(FileRefused::Broken));
        };
        let Ok(salt) = <[u8; SALT_BYTES]>::try_from(salt) else { return Some(refused(FileRefused::Broken)) };
        let Ok(seal) = code.key(&salt, cost).and_then(|key| key.derive(PURPOSE, &salt)) else {
            return Some(refused(FileRefused::Locked));
        };
        let pieces = Pieces { seal, header: header.to_vec(), rank: 0 };
        let exchange = Exchange::reading(session);
        let input = rest.to_vec();
        self.read(Box::new(Unsealing { pieces, exchange, incoming: Messages::default(), input }))
    }

    // Each piece whole, its messages merged as they come. The last ends the file, with its exchange: what follows it is
    // no part of the file.
    fn read(&mut self, mut unsealing: Box<Unsealing>) -> Option<Over> {
        let Unsealing { pieces, exchange, incoming, input } = unsealing.as_mut();
        loop {
            let (clear, last) = match pieces.open(input) {
                Ok(Some(piece)) => piece,
                Ok(None) => break,
                Err(why) => return Some(refused(why)),
            };
            incoming.push(&clear);
            if read_messages(exchange, incoming).is_err() {
                return Some(refused(FileRefused::Broken));
            }
            if last {
                if !exchange.is_done() || !incoming.is_empty() {
                    return Some(refused(FileRefused::Broken));
                }
                let Unsealing { exchange, .. } = *unsealing;
                return Some(exchange.finish());
            }
        }
        self.stage = Stage::Unsealing(unsealing);
        None
    }
}

// What a reader says goes nowhere: it says nothing, but the exchange writes to something.
fn read_messages(exchange: &mut Exchange, incoming: &mut Messages) -> Result<(), ()> {
    let mut unsaid = Outgoing::default();
    while let Some(message) = incoming.next().map_err(|_| ())? {
        exchange.receive(message, &mut unsaid).map_err(|_| ())?;
    }
    Ok(())
}

fn refused(why: FileRefused) -> Over {
    Over::Filed(FileEnd::Refused { why })
}

fn cost_bytes(cost: Cost) -> [u8; COST_BYTES] {
    let mut bytes = [0; COST_BYTES];
    bytes[..4].copy_from_slice(&cost.memory_kib.to_be_bytes());
    bytes[4..8].copy_from_slice(&cost.passes.to_be_bytes());
    bytes[8..].copy_from_slice(&cost.lanes.to_be_bytes());
    bytes
}

fn cost_of(bytes: &[u8]) -> Option<Cost> {
    let word = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    Some(Cost { memory_kib: word(0)?, passes: word(4)?, lanes: word(8)? })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;

    use serde_json::{Value, json};
    use time::Duration;

    use super::*;
    use crate::connection::Connection;
    use crate::connection::history::{Peer, START, recorded};
    use crate::connection::message::Message;
    use crate::library::link::{Audio, Digest, Inventory, Name};
    use crate::library::testing::packets;
    use crate::meeting::merge::Conflict;
    use crate::meeting::testing::id;
    use crate::meeting::{Change, Edit};
    use crate::secret::code::testing::CHEAP;
    use crate::session::Request;
    use crate::testing::each_damaged;

    const CODE: &str = "K7Q2M-XR9PD";
    const FOR_THE_APPS: &str = include_str!("../../tests/fixtures/bridge/file.json");
    // A meeting and its two seconds of audio, written once under CODE at the CHEAP cost and never again: any later app
    // reads a file an older one wrote.
    const WITNESS: &str = "tests/fixtures/file-v1.notitia";
    // Enough for a reader to hold the largest piece and the bytes read after it.
    const READ: usize = 65_537;

    fn said(over: &Over) -> Value {
        serde_json::from_str(&over.json()).unwrap()
    }

    // The phone recorded a meeting and a minute and a half of audio: a file of five pieces.
    fn phone() -> Peer {
        Peer::new(1, START, &[recorded("recorded-1", 1)], &[(&id("recorded-1"), 90, 1)])
    }

    // A colleague's phone, never linked to the first.
    fn colleague() -> Peer {
        Peer::new(2, START, &[], &[])
    }

    // Every byte of a file of these meetings, and how writing it ended.
    fn written(from: &Peer, meetings: &[&str]) -> (Vec<u8>, Value) {
        let meetings = meetings.iter().map(|meeting| id(meeting)).collect();
        let mut connection = Connection::export(&from.session, meetings, Code::read(CODE).unwrap(), CHEAP);
        let mut file = Vec::new();
        for _ in 0..1_000 {
            let turn = connection.receive(&[]);
            assert!(turn.send.len() <= HEADER_BYTES + FRAMES_PER_TURN * (LENGTH_BYTES + SEAL_BYTES + PIECE_BYTES));
            file.extend(turn.send);
            if let Some(end) = turn.end {
                assert!(!turn.more);
                return (file, said(&end));
            }
            assert!(turn.more, "the writer never waits for the app");
        }
        panic!("a file is written in a bounded number of turns");
    }

    fn file(from: &Peer) -> Vec<u8> {
        let (file, end) = written(from, &["recorded-1"]);
        assert_eq!(end, json!({"type": "written", "meetings": 1, "audios": 1}));
        file
    }

    // How reading `file` under `code` ended, handed `chunk` bytes at a time.
    fn read_with(into: &Peer, file: &[u8], code: &str, chunk: usize) -> Value {
        let mut connection = Connection::import(&into.session, Code::read(code).unwrap());
        for piece in file.chunks(chunk.max(1)) {
            let turn = connection.receive(piece);
            assert!(turn.send.is_empty() && !turn.more, "a reader says nothing");
            if let Some(end) = turn.end {
                return said(&end);
            }
        }
        said(&connection.closed().end.unwrap())
    }

    fn read(into: &Peer, file: &[u8]) -> Value {
        read_with(into, file, CODE, READ)
    }

    fn imported(meetings: &[&str], audios: usize) -> Value {
        json!({"type": "imported", "meetings": meetings, "audios": audios, "conflicts": [], "deleted": []})
    }

    fn refused(why: &str) -> Value {
        json!({"type": "refused", "why": why})
    }

    // As the link sends it: the same bytes on both devices once they hold the same.
    fn document(peer: &Peer, meeting: &str) -> Option<Vec<u8>> {
        peer.session.library().document(&Name::Meeting(id(meeting)))?.bytes()
    }

    // The header, then each piece with its length.
    fn pieces(file: &[u8]) -> (Vec<u8>, Vec<Vec<u8>>) {
        let (header, mut rest) = file.split_at(HEADER_BYTES);
        let mut pieces = Vec::new();
        while let Some((length, _)) = rest.split_first_chunk::<LENGTH_BYTES>() {
            let (piece, after) = rest.split_at(LENGTH_BYTES + (u32::from_be_bytes(*length) & !LAST) as usize);
            pieces.push(piece.to_vec());
            rest = after;
        }
        (header.to_vec(), pieces)
    }

    // What the file says, in clear.
    fn messages(file: &[u8]) -> Vec<Message> {
        let (header, sealed) = file.split_at(HEADER_BYTES);
        let salt = <[u8; SALT_BYTES]>::try_from(&header[MARK.len() + COST_BYTES..]).unwrap();
        let seal = Code::read(CODE).unwrap().key(&salt, CHEAP).unwrap().derive(PURPOSE, &salt).unwrap();
        let mut pieces = Pieces { seal, header: header.to_vec(), rank: 0 };
        let (mut input, mut messages, mut read) = (sealed.to_vec(), Messages::default(), Vec::new());
        while let Some((clear, _)) = pieces.open(&mut input).unwrap() {
            messages.push(&clear);
            while let Some(message) = messages.next().unwrap() {
                read.push(message);
            }
        }
        read
    }

    // A file that says these messages, sealed as a writer seals it: what no writer of ours would write.
    fn forged(said: &[Message]) -> Vec<u8> {
        let salt = [5; SALT_BYTES];
        let header = [MARK.as_slice(), &cost_bytes(CHEAP), &salt].concat();
        let seal = Code::read(CODE).unwrap().key(&salt, CHEAP).unwrap().derive(PURPOSE, &salt).unwrap();
        let mut pieces = Pieces { seal, header: header.clone(), rank: 0 };
        let clear: Vec<u8> = said.iter().flat_map(|message| message.encode().unwrap()).collect();
        let chunks: Vec<&[u8]> = clear.chunks(PIECE_BYTES).collect();
        let sealed =
            chunks.iter().enumerate().flat_map(|(at, chunk)| pieces.seal(chunk, at + 1 == chunks.len()).unwrap());
        [header, sealed.collect()].concat()
    }

    fn rename(peer: &Peer, meeting: &str, title: &str) {
        let edit = Edit::Rename { title: title.into() };
        peer.session.apply(Request::Meetings(Change::Edit { meeting: id(meeting), edit }));
    }

    #[test]
    fn a_meeting_and_its_audio_reach_a_device_that_was_never_linked() {
        let (phone, colleague) = (phone(), colleague());
        let file = file(&phone);
        assert!(file.starts_with(MARK));
        assert_eq!(read(&colleague, &file), imported(&["recorded-1"], 1));
        assert_eq!(document(&colleague, "recorded-1"), document(&phone, "recorded-1"));
        assert_eq!(colleague.audio("recorded-1", 1), phone.audio("recorded-1", 1));
        assert!(!colleague.folder_has_part());
        // Nothing of the meeting is in clear, and the colleague knows nobody for it.
        assert!(!file.windows(b"Bonjour".len()).any(|window| window == b"Bonjour"));
        assert!(colleague.told.last("devices").is_none_or(|told| told["devices"] == json!([])));
        // Told as arrived from a file, then unopened (US-105).
        let changed = colleague.told.last("changed").unwrap();
        assert_eq!((&changed["meeting"]["id"], &changed["arrived"]), (&json!("recorded-1"), &json!({"type": "file"})));
        assert_eq!(colleague.told.last("unopened").unwrap()["meetings"], json!(["recorded-1"]));
    }

    // The meeting, its audio from the start, and nothing of the device that wrote it: no settings, no devices, no
    // filing, no deletion.
    #[test]
    fn a_file_says_what_a_device_would_send_of_one_meeting_and_nothing_else() {
        let phone = phone();
        let said = messages(&file(&phone));
        let meeting = Name::Meeting(id("recorded-1"));
        let bytes = document(&phone, "recorded-1").unwrap();
        let inventory = Inventory {
            documents: BTreeMap::from([(meeting.clone(), Digest::of(&bytes))]),
            audio: BTreeMap::from([(id("recorded-1"), Audio { tracks: 1, frames: 90 * 50 })]),
        };
        assert_eq!(said[0], Message::Inventory(inventory));
        assert_eq!(said[1], Message::Document { name: meeting, bytes });
        assert!(matches!(&said[2], Message::Audio(opened) if opened.from == 0 && opened.frames == 4_500));
        let seconds: Vec<&Message> = said[3..said.len() - 2].iter().collect();
        assert_eq!(seconds.len(), 90);
        assert!(seconds.iter().all(|second| matches!(second, Message::Second(_))));
        assert_eq!(said[said.len() - 2..], [Message::AudioEnd, Message::Over(Vec::new())]);
    }

    #[test]
    fn a_file_is_read_however_the_app_cuts_its_bytes() {
        let file = file(&phone());
        for chunk in [1, 997, PIECE_BYTES + 1, file.len()] {
            let colleague = colleague();
            assert_eq!(read_with(&colleague, &file, CODE, chunk), imported(&["recorded-1"], 1), "{chunk}");
        }
    }

    #[test]
    fn a_file_read_again_changes_nothing() {
        let (phone, colleague) = (phone(), colleague());
        let file = file(&phone);
        read(&colleague, &file);
        let (changed, kept) = (colleague.told.count("changed"), document(&colleague, "recorded-1"));
        assert_eq!(read(&colleague, &file), imported(&["recorded-1"], 0));
        assert_eq!(colleague.told.count("changed"), changed);
        assert_eq!(document(&colleague, "recorded-1"), kept);
        assert_eq!(colleague.meetings(), [id("recorded-1")]);
    }

    #[test]
    fn a_code_that_is_not_the_files_opens_nothing_and_writes_nothing() {
        let (phone, colleague) = (phone(), colleague());
        let file = file(&phone);
        assert_eq!(read_with(&colleague, &file, "K7Q2M-XR9PE", READ), refused("code"));
        assert!(colleague.meetings().is_empty() && !colleague.folder_has_part());
        assert_eq!(read_with(&colleague, &file, "k7q2m xr9pd", READ), imported(&["recorded-1"], 1));
    }

    #[test]
    fn pieces_moved_dropped_cut_or_changed_are_refused() {
        let phone = phone();
        let (header, pieces) = pieces(&file(&phone));
        assert_eq!(pieces.len(), 5);
        let joined = |pieces: &[Vec<u8>]| [header.clone(), pieces.concat()].concat();
        let mut swapped = pieces.clone();
        swapped.swap(1, 2);
        let mut unmarked = pieces.clone();
        unmarked[4][0] &= 0x7f;
        let other = self::pieces(&file(&phone)).1;
        let cases = [
            (joined(&swapped), "broken"),
            (joined(&[&pieces[..1], &pieces[2..]].concat()), "broken"),
            (joined(&pieces[..4]), "broken"),
            (joined(&unmarked), "broken"),
            // Another file under the same code has its own salt: its pieces open under its header alone.
            (joined(&[&other[..1], &pieces[1..]].concat()), "code"),
            (joined(&[&pieces[..1], &other[1..]].concat()), "broken"),
            (header.clone(), "broken"),
            (header[..HEADER_BYTES - 1].to_vec(), "broken"),
        ];
        for (file, why) in cases {
            let colleague = colleague();
            assert_eq!(read(&colleague, &file), refused(why));
            assert!(!colleague.has_audio("recorded-1"));
        }
        // What follows the last piece is no part of the file.
        let followed = [joined(&pieces), pieces[1].clone()].concat();
        assert_eq!(read(&colleague(), &followed), imported(&["recorded-1"], 1));
    }

    // Read by one device whatever the damage: never a panic, and never a meeting other than the one written.
    #[test]
    fn a_damaged_file_is_refused_never_a_panic() {
        let phone = phone();
        let file = file(&phone);
        let colleague = colleague();
        each_damaged(&[&file], 200, |damaged| {
            let end = read(&colleague, damaged);
            assert!(["refused", "imported"].contains(&end["type"].as_str().unwrap()), "{end}");
            for meeting in colleague.meetings() {
                assert_eq!(meeting, id("recorded-1"));
            }
        });
        if colleague.meetings().len() == 1 {
            assert_eq!(document(&colleague, "recorded-1"), document(&phone, "recorded-1"));
        }
    }

    #[test]
    fn what_is_not_a_file_of_this_app_is_told_before_any_code_is_tried() {
        let file = file(&phone());
        let newer = [b"NTTFILE2".as_slice(), &file[MARK.len()..]].concat();
        // A meeting as the app stores it shares the extension of a file sent: opened by mistake, it is told apart.
        let stored = include_bytes!("../../tests/fixtures/meeting-sealed-v1.notitia");
        let stored_v2 = include_bytes!("../../tests/fixtures/meeting-v2.notitia");
        let cases: [(&[u8], &str); 8] = [
            (stored, "foreign"),
            (stored_v2, "foreign"),
            (b"", "foreign"),
            (b"%PDF-1.7\n", "foreign"),
            (b"NTT", "foreign"),
            (b"NTTFILEX and more", "foreign"),
            (&newer, "newer"),
            (&file[..20], "broken"),
        ];
        for (bytes, why) in cases {
            assert_eq!(read(&colleague(), bytes), refused(why), "{}", bytes.escape_ascii());
        }
    }

    // A file forged to ask 4 GiB of the phone, or a cost Argon2 does not know, is refused at once.
    #[test]
    fn a_cost_no_phone_affords_is_refused_before_it_is_paid() {
        let file = file(&phone());
        for cost in [
            Cost { memory_kib: 4 * 1024 * 1024, ..CHEAP },
            Cost { memory_kib: u32::MAX, passes: u32::MAX, lanes: u32::MAX },
            Cost { passes: 0, ..CHEAP },
            Cost { memory_kib: 0, ..CHEAP },
        ] {
            let forged = [MARK.as_slice(), &cost_bytes(cost), &file[MARK.len() + COST_BYTES..]].concat();
            assert_eq!(read(&colleague(), &forged), refused("broken"), "{cost:?}");
        }
    }

    // What a device keeps to itself never comes in by a file, and a file says nothing it did not list.
    #[test]
    fn a_file_carries_meetings_and_their_audio_and_nothing_else() {
        let phone = phone();
        let meeting = Name::Meeting(id("recorded-1"));
        let bytes = document(&phone, "recorded-1").unwrap();
        let listed = |names: &[Name]| Inventory {
            documents: names.iter().map(|name| (name.clone(), Digest::of(b"any"))).collect(),
            audio: BTreeMap::new(),
        };
        let theirs = br#"{"version":1,"keepAudio":"week"}"#.to_vec();
        let conflict = Conflict { what: "title".into(), kept: "device-1".into(), lost: "device-2".into() };
        let noted = vec![crate::library::Noted { meeting: id("recorded-1"), conflict }];
        let without_meeting = Inventory {
            documents: BTreeMap::new(),
            audio: BTreeMap::from([(id("recorded-1"), Audio { tracks: 1, frames: 50 })]),
        };
        let forgeries = [
            vec![Message::Inventory(listed(&[Name::Settings])), Message::Over(Vec::new())],
            vec![Message::Inventory(listed(&[Name::Devices])), Message::Over(Vec::new())],
            vec![Message::Inventory(listed(&[Name::Organisation])), Message::Over(Vec::new())],
            vec![Message::Inventory(listed(&[Name::Deleted(id("recorded-1"))])), Message::Over(Vec::new())],
            vec![
                Message::Inventory(listed(std::slice::from_ref(&meeting))),
                Message::Document { name: Name::Settings, bytes: theirs },
                Message::Over(Vec::new()),
            ],
            vec![Message::Inventory(listed(&[])), Message::Document { name: meeting.clone(), bytes: bytes.clone() }],
            vec![Message::Inventory(listed(std::slice::from_ref(&meeting))), Message::Over(noted)],
            vec![Message::Inventory(without_meeting), Message::Over(Vec::new())],
            vec![Message::Inventory(listed(std::slice::from_ref(&meeting))), Message::Want(Default::default())],
            // Cut at its last message.
            vec![
                Message::Inventory(listed(std::slice::from_ref(&meeting))),
                Message::Document { name: meeting, bytes },
            ],
        ];
        for said in forgeries {
            let colleague = colleague();
            let settings = document_of(&colleague, &Name::Settings);
            assert_eq!(read(&colleague, &forged(&said)), refused("broken"), "{said:?}");
            assert_eq!(document_of(&colleague, &Name::Settings), settings);
        }
        // Said in the order a writer says it, the same messages are read.
        let fair = forged(&messages(&file(&phone)));
        assert_eq!(read(&colleague(), &fair), imported(&["recorded-1"], 1));
    }

    fn document_of(peer: &Peer, name: &Name) -> Option<Vec<u8>> {
        peer.session.library().document(name)?.bytes()
    }

    #[test]
    fn a_meeting_deleted_here_is_said_and_not_brought_back() {
        let (phone, colleague) = (phone(), colleague());
        let file = file(&phone);
        read(&colleague, &file);
        colleague.session.apply(Request::Meetings(Change::Delete { meetings: vec![id("recorded-1")] }));
        let end = read(&colleague, &file);
        assert_eq!(
            end,
            json!({"type": "imported", "meetings": [], "audios": 0, "conflicts": [], "deleted": ["recorded-1"]})
        );
        assert!(colleague.meetings().is_empty() && !colleague.has_audio("recorded-1"));
    }

    // Deleted after the inventory went out: a device would take its trace for the copy it asked, a file leaves it out.
    #[test]
    fn a_meeting_deleted_while_its_file_is_written_leaves_no_trace_in_it() {
        let phone = phone();
        let mut exchange = Exchange::writing(phone.session.clone(), vec![id("recorded-1")]);
        let mut out = Outgoing::default();
        exchange.send(&mut out, 1).unwrap();
        phone.session.apply(Request::Meetings(Change::Delete { meetings: vec![id("recorded-1")] }));
        exchange.send(&mut out, usize::MAX).unwrap();
        let mut sent = Messages::default();
        sent.push(out.take(usize::MAX));
        let mut documents = Vec::new();
        while let Some(message) = sent.next().unwrap() {
            if let Message::Document { name, .. } = message {
                documents.push(name);
            }
        }
        assert!(documents.is_empty(), "{documents:?}");
        assert_eq!(said(&exchange.finish()), refused("absent"));
    }

    // A length no piece has is refused as it is read: a reader never holds 2 GiB waiting for a piece that big.
    #[test]
    fn a_piece_longer_or_shorter_than_any_is_refused_at_its_length() {
        let file = file(&phone());
        for length in [u32::MAX >> 1, (SEAL_BYTES + PIECE_BYTES + 1) as u32, (SEAL_BYTES - 1) as u32, 0] {
            let forged = [&file[..HEADER_BYTES], length.to_be_bytes().as_slice(), &[0; 64]].concat();
            let colleague = colleague();
            let mut connection = Connection::import(&colleague.session, Code::read(CODE).unwrap());
            let end = connection.receive(&forged).end.expect("the length alone ends the file");
            assert_eq!(said(&end), refused("broken"), "{length}");
        }
    }

    // Each renamed the meeting without seeing the other's title: the reader keeps one and tells which it lost.
    #[test]
    fn values_written_on_both_sides_are_told_as_a_device_tells_them() {
        let (phone, colleague) = (phone(), colleague());
        read(&colleague, &file(&phone));
        rename(&colleague, "recorded-1", "Comité");
        rename(&phone, "recorded-1", "Bureau");
        let end = read(&colleague, &file(&phone));
        assert_eq!(end["conflicts"].as_array().unwrap().len(), 1, "{end}");
        assert_eq!(end["conflicts"][0]["meeting"], "recorded-1");
        assert_eq!(end["conflicts"][0]["what"], "title");
        let noted = colleague.told.last("conflicts").unwrap();
        assert_eq!(noted["meetings"][0]["meeting"], "recorded-1", "{noted}");
        // A colleague's phone, never linked: its side is another device.
        assert_eq!(noted["meetings"][0]["lines"][0]["lost"], json!({"is": "another"}), "{noted}");
    }

    // Stopped in the middle of its audio, then read again: the part goes on, and the audio is the writer's.
    #[test]
    fn a_file_read_partway_goes_on_from_where_it_stopped() {
        let (phone, colleague) = (phone(), colleague());
        let file = file(&phone);
        assert_eq!(read(&colleague, &file[..file.len() * 3 / 5]), refused("broken"));
        assert!(colleague.has_part("recorded-1") && !colleague.has_audio("recorded-1"));
        assert_eq!(read(&colleague, &file), imported(&["recorded-1"], 1));
        assert_eq!(colleague.audio("recorded-1", 1), phone.audio("recorded-1", 1));
        assert!(!colleague.folder_has_part());
    }

    #[test]
    fn an_audio_kept_long_enough_stays_behind_and_a_meeting_gone_writes_no_file() {
        let phone = phone();
        *phone.hour.lock().unwrap() = START + Duration::days(30);
        let (file, end) = written(&phone, &["recorded-1"]);
        assert_eq!(end, json!({"type": "written", "meetings": 1, "audios": 0}));
        let colleague = colleague();
        assert_eq!(read(&colleague, &file), imported(&["recorded-1"], 0));
        assert!(!colleague.has_audio("recorded-1"));
        assert_eq!(written(&phone, &["recorded-9"]).1, refused("absent"));
    }

    // The app stopped writing: no end of a file it can share.
    #[test]
    fn a_file_left_half_written_is_cut() {
        let phone = phone();
        let mut connection =
            Connection::export(&phone.session, vec![id("recorded-1")], Code::read(CODE).unwrap(), CHEAP);
        assert!(connection.receive(&[]).more);
        assert_eq!(said(&connection.closed().end.unwrap()), json!({"type": "cut"}));
        assert!(connection.closed().end.is_none());
    }

    #[test]
    fn the_ends_are_written_as_the_apps_read_them() {
        let fixture: Value = serde_json::from_str(FOR_THE_APPS).unwrap();
        let json = |end: FileEnd| said(&Over::Filed(end));
        assert_eq!(json(FileEnd::Written { meetings: 1, audios: 1 }), fixture["written"]);
        let conflict = Conflict { what: "title".into(), kept: "phone-2".into(), lost: "computer-1".into() };
        let imported = Imported {
            meetings: vec![id("recorded-1")],
            audios: 1,
            conflicts: vec![Told { meeting: Some(id("recorded-1")), conflict }],
            deleted: vec![id("recorded-2")],
        };
        assert_eq!(json(FileEnd::Imported(imported)), fixture["imported"]);
        // Every reason, in the order of the enum: a reason more is a line more here, and in the apps.
        let whys = [
            FileRefused::Code,
            FileRefused::Foreign,
            FileRefused::Newer,
            FileRefused::Broken,
            FileRefused::Locked,
            FileRefused::Absent,
        ];
        for why in whys {
            let (FileRefused::Code
            | FileRefused::Foreign
            | FileRefused::Newer
            | FileRefused::Broken
            | FileRefused::Locked
            | FileRefused::Absent) = why;
        }
        let refused: Vec<Value> = whys.iter().map(|why| json(FileEnd::Refused { why: *why })).collect();
        assert_eq!(Value::from(refused), fixture["refused"]);
        assert_eq!(json(FileEnd::Cut), fixture["cut"]);
    }

    // Run once, by hand, to make the witness, which no version ever changes (src/testing.rs pins it):
    // cargo test -p notitia write_the_witness_of_a_file -- --ignored
    #[test]
    #[ignore = "writes the witness of the format, once"]
    fn write_the_witness_of_a_file() {
        let phone = Peer::new(1, START, &[recorded("recorded-1", 1)], &[(&id("recorded-1"), 2, 1)]);
        let (file, _) = written(&phone, &["recorded-1"]);
        fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join(WITNESS), file).unwrap();
    }

    #[test]
    fn the_witness_of_version_1_is_read_as_it_was_written() {
        let witness = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(WITNESS)).unwrap();
        let colleague = colleague();
        assert_eq!(read(&colleague, &witness), imported(&["recorded-1"], 1));
        let meeting = colleague.session.meeting(&id("recorded-1")).unwrap();
        assert_eq!(meeting.recorded_on.as_deref(), Some("device-1"));
        assert_eq!(colleague.audio("recorded-1", 1), (0..2).map(|second| packets(second, 1)).collect::<Vec<_>>());
        assert!(witness.starts_with(MARK));
        assert_eq!(cost_of(&witness[MARK.len()..MARK.len() + COST_BYTES]), Some(CHEAP));
    }
}
