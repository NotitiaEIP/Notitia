use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::Broken;
use crate::library::Noted;
use crate::library::link::{Audio, Digest, Inventory, Name, Want};
use crate::meeting::MeetingId;

// What two linked devices say to each other once the channel is open (docs/adr/0020-lien-entre-appareils.md, rule 27):
// a stream of messages in clear, which the frames of the channel carry cut anywhere. Each is written as
//   u32 big-endian   the length of what follows: the type and the body
//   u8               the type
//   the body
// A version never reads another's: a type it does not know, or one out of its turn, ends the connection, and a new
// type asks for a new version of the header.

// A message is held whole while it is read: a document, the longest, is read in memory, and nothing longer is accepted.
pub(super) const LONGEST_MESSAGE: usize = 16 * 1024 * 1024;
// What a buffer of a stream keeps once it is empty: a document of megabytes is not held for the rest of the connection.
const KEPT_BYTES: usize = 1 << 20;
const LENGTH_BYTES: usize = 4;
const NAME_LENGTH_BYTES: usize = 2;
// The longest name of a document: its kind, a slash and a meeting identifier of 64 characters at most.
const LONGEST_NAME_BYTES: usize = "deleted/".len() + 64;
// What a document may hold for every one of them to be sent: the one place that says which are too long to be offered.
pub(super) const MOST_DOCUMENT_BYTES: usize = LONGEST_MESSAGE - 1 - NAME_LENGTH_BYTES - LONGEST_NAME_BYTES;

const INVENTORY: u8 = 1;
const WANT: u8 = 2;
const DOCUMENT: u8 = 3;
const AUDIO: u8 = 4;
const SECOND: u8 = 5;
const AUDIO_END: u8 = 6;
const OVER: u8 = 7;

// The head of an audio: what follows it, up to its end, is its seconds.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(super) struct Opened {
    pub meeting: MeetingId,
    pub tracks: u8,
    // Where it goes on from, in seconds: the first second that follows is this one.
    pub from: u64,
    pub frames: u64,
}

#[derive(PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub(super) enum Message {
    Inventory(Inventory),
    Want(Want),
    Document { name: Name, bytes: Vec<u8> },
    Audio(Opened),
    // The packets of a second: its place is the one after the last.
    Second(Vec<u8>),
    // Closes the audio that is open.
    AudioEnd,
    // Closes the turn of the one who sends, with the values of meetings it noted lost when it merged what it was sent:
    // the other, which merges after it, would never see them (rule 34). Empty, it is written as version 1 wrote it.
    Over(Vec<Noted>),
}

#[derive(Serialize, Deserialize)]
struct OverJson {
    conflicts: Vec<Noted>,
}

#[derive(Serialize, Deserialize)]
struct InventoryJson {
    documents: Vec<Listed>,
    audio: Vec<Lent>,
}

#[derive(Serialize, Deserialize)]
struct Listed {
    name: String,
    digest: String,
}

#[derive(Serialize, Deserialize)]
struct Lent {
    meeting: String,
    tracks: u8,
    frames: u64,
}

#[derive(Serialize, Deserialize)]
struct WantJson {
    documents: Vec<String>,
    audio: Vec<Resume>,
}

#[derive(Serialize, Deserialize)]
struct Resume {
    meeting: String,
    from: u64,
}

// What the other says of a name or of a meeting this version does not know is not for it to read: it is left out.
fn meeting_of(text: &str) -> Option<MeetingId> {
    MeetingId::new(text).ok()
}

impl Message {
    // None for a message too long to be sent, which the layers above never make.
    pub fn encode(&self) -> Option<Vec<u8>> {
        match self {
            Self::Inventory(inventory) => made(INVENTORY, &[&inventory_json(inventory)?]),
            Self::Want(want) => made(WANT, &[&want_json(want)?]),
            Self::Document { name, bytes } => {
                let name = name.to_string();
                let length = u16::try_from(name.len()).ok()?.to_be_bytes();
                made(DOCUMENT, &[&length, name.as_bytes(), bytes])
            }
            Self::Audio(opened) => made(AUDIO, &[&serde_json::to_vec(opened).ok()?]),
            Self::Second(packets) => made(SECOND, &[packets]),
            Self::AudioEnd => made(AUDIO_END, &[]),
            Self::Over(noted) if noted.is_empty() => made(OVER, &[]),
            Self::Over(noted) => made(OVER, &[&serde_json::to_vec(&OverJson { conflicts: noted.clone() }).ok()?]),
        }
    }

    fn decode(kind: u8, body: &[u8]) -> Result<Self, Broken> {
        let empty = |message: Self| body.is_empty().then_some(message).ok_or(Broken);
        match kind {
            INVENTORY => serde_json::from_slice(body).map(inventory_of).map_err(|_| Broken)?,
            WANT => serde_json::from_slice(body).map(want_of).map_err(|_| Broken),
            DOCUMENT => {
                let (length, rest) = body.split_first_chunk::<NAME_LENGTH_BYTES>().ok_or(Broken)?;
                let (name, bytes) = rest.split_at_checked(usize::from(u16::from_be_bytes(*length))).ok_or(Broken)?;
                let name = std::str::from_utf8(name).ok().and_then(Name::parse).ok_or(Broken)?;
                Ok(Self::Document { name, bytes: bytes.to_vec() })
            }
            AUDIO => serde_json::from_slice(body).map(Self::Audio).map_err(|_| Broken),
            SECOND => Ok(Self::Second(body.to_vec())),
            AUDIO_END => empty(Self::AudioEnd),
            OVER if body.is_empty() => Ok(Self::Over(Vec::new())),
            OVER => serde_json::from_slice(body).map(|over: OverJson| Self::Over(over.conflicts)).map_err(|_| Broken),
            _ => Err(Broken),
        }
    }
}

// The length, the type, and the parts of the body one after the other: what is held is not copied twice.
fn made(kind: u8, parts: &[&[u8]]) -> Option<Vec<u8>> {
    let length = 1 + parts.iter().map(|part| part.len()).sum::<usize>();
    if length > LONGEST_MESSAGE {
        return None;
    }
    let mut message = Vec::with_capacity(LENGTH_BYTES + length);
    message.extend_from_slice(&u32::try_from(length).ok()?.to_be_bytes());
    message.push(kind);
    parts.iter().for_each(|part| message.extend_from_slice(part));
    Some(message)
}

fn inventory_json(inventory: &Inventory) -> Option<Vec<u8>> {
    let documents = inventory
        .documents
        .iter()
        .map(|(name, digest)| Listed { name: name.to_string(), digest: digest.to_string() })
        .collect();
    let audio = inventory
        .audio
        .iter()
        .map(|(meeting, audio)| Lent {
            meeting: meeting.as_str().to_owned(),
            tracks: audio.tracks,
            frames: audio.frames,
        })
        .collect();
    serde_json::to_vec(&InventoryJson { documents, audio }).ok()
}

// A name or a meeting this version does not know is left out (rule 33): the other's are for a newer one. A fingerprint
// that is not one is a fault of the other side.
fn inventory_of(json: InventoryJson) -> Result<Message, Broken> {
    let mut documents = BTreeMap::new();
    for Listed { name, digest } in json.documents {
        let Some(name) = Name::parse(&name) else { continue };
        documents.insert(name, Digest::parse(&digest).ok_or(Broken)?);
    }
    let audio = json
        .audio
        .into_iter()
        .filter_map(|lent| Some((meeting_of(&lent.meeting)?, Audio { tracks: lent.tracks, frames: lent.frames })));
    Ok(Message::Inventory(Inventory { documents, audio: audio.collect() }))
}

fn want_json(want: &Want) -> Option<Vec<u8>> {
    let documents = want.documents.iter().map(Name::to_string).collect();
    let audio =
        want.audio.iter().map(|(meeting, from)| Resume { meeting: meeting.as_str().to_owned(), from: *from }).collect();
    serde_json::to_vec(&WantJson { documents, audio }).ok()
}

fn want_of(json: WantJson) -> Message {
    let documents = json.documents.iter().filter_map(|name| Name::parse(name)).collect();
    let audio = json.audio.into_iter().filter_map(|resume| Some((meeting_of(&resume.meeting)?, resume.from)));
    Message::Want(Want { documents, audio: audio.collect() })
}

// The messages of a stream of clear bytes, which arrives in frames and is cut anywhere.
#[derive(Default)]
pub(super) struct Messages {
    buffer: Vec<u8>,
    // Where the next message starts: what is before it is read.
    read: usize,
}

impl Messages {
    pub fn push(&mut self, clear: &[u8]) {
        self.buffer.drain(..self.read);
        self.read = 0;
        if self.buffer.is_empty() {
            self.buffer.shrink_to(KEPT_BYTES);
        }
        self.buffer.extend_from_slice(clear);
    }

    // Whether every byte pushed is read: a file ends on its last message.
    pub fn is_empty(&self) -> bool {
        self.read == self.buffer.len()
    }

    // The next message whole, None while it is not. A length that no message has is refused as soon as it is read: the
    // other side is made to wait for no memory.
    pub fn next(&mut self) -> Result<Option<Message>, Broken> {
        let Some((length, rest)) = self.buffer[self.read..].split_first_chunk::<LENGTH_BYTES>() else {
            return Ok(None);
        };
        let length = usize::try_from(u32::from_be_bytes(*length)).map_err(|_| Broken)?;
        if length == 0 || length > LONGEST_MESSAGE {
            return Err(Broken);
        }
        let Some(([kind], body)) = rest.get(..length).map(|message| message.split_at(1)) else { return Ok(None) };
        let message = Message::decode(*kind, body)?;
        self.read += LENGTH_BYTES + length;
        Ok(Some(message))
    }
}

// The messages to send, as a stream of clear bytes: the frames of the channel are cut from it as the app takes them.
#[derive(Default)]
pub(super) struct Outgoing {
    bytes: Vec<u8>,
    // Where the next frame starts: what is before it is sent.
    sent: usize,
}

impl Outgoing {
    pub fn say(&mut self, message: &Message) -> Result<(), Broken> {
        let message = message.encode().ok_or(Broken)?;
        if self.waiting() == 0 {
            self.bytes.clear();
            self.sent = 0;
            self.bytes.shrink_to(KEPT_BYTES);
        }
        self.bytes.extend_from_slice(&message);
        Ok(())
    }

    // What is said and not sent yet.
    pub fn waiting(&self) -> usize {
        self.bytes.len() - self.sent
    }

    // The next `most` bytes at most.
    pub fn take(&mut self, most: usize) -> &[u8] {
        let end = (self.sent + most).min(self.bytes.len());
        let taken = &self.bytes[self.sent..end];
        self.sent = end;
        taken
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;
    use crate::meeting::merge::Conflict;
    use crate::meeting::testing::id;
    use crate::secret::noise::CLEAR_BYTES;
    use crate::testing::each_damaged;

    // One of each, as the witness holds them. A second of one frame of a track, of the packets 0, 1, 2...
    fn examples() -> Vec<Message> {
        let inventory = Inventory {
            documents: BTreeMap::from([
                (Name::Meeting(id("recorded-1")), Digest::of(b"the meeting")),
                (Name::Deleted(id("recorded-2")), Digest::of(b"its trace")),
                (Name::Settings, Digest::of(b"the settings")),
                (Name::Devices, Digest::of(b"the devices")),
            ]),
            audio: BTreeMap::from([(id("recorded-1"), Audio { tracks: 1, frames: 9_000 })]),
        };
        let want = Want {
            documents: [Name::Meeting(id("recorded-1")), Name::Settings].into(),
            audio: BTreeMap::from([(id("recorded-1"), 12)]),
        };
        let opened = Opened { meeting: id("recorded-1"), tracks: 1, from: 12, frames: 9_000 };
        vec![
            Message::Inventory(inventory),
            Message::Want(want),
            Message::Document { name: Name::Settings, bytes: br#"{"version":1}"#.to_vec() },
            Message::Audio(opened),
            Message::Second((0..60).collect()),
            Message::AudioEnd,
            Message::Over(Vec::new()),
        ]
    }

    // As version 2 adds to them: the last `Over` of a connection, with a value of a meeting its sender noted lost.
    fn examples_v2() -> Vec<Message> {
        let mut examples = examples();
        examples.push(Message::Over(noted()));
        examples
    }

    fn noted() -> Vec<Noted> {
        let conflict = Conflict { what: "title".into(), kept: "device-2".into(), lost: "device-1".into() };
        vec![Noted { meeting: id("recorded-1"), conflict }]
    }

    fn witness() -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exchange-v1.wire");
        fs::read(path).unwrap()
    }

    fn witness_v2() -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exchange-v2.wire");
        fs::read(path).unwrap()
    }

    fn encoded(messages: &[Message]) -> Vec<u8> {
        messages.iter().flat_map(|message| message.encode().unwrap()).collect()
    }

    // What `Messages` reads of `bytes`, given `chunk` at a time.
    fn read(bytes: &[u8], chunk: usize) -> Result<Vec<Message>, Broken> {
        let mut messages = Messages::default();
        let mut read = Vec::new();
        for piece in bytes.chunks(chunk.max(1)) {
            messages.push(piece);
            while let Some(message) = messages.next()? {
                read.push(message);
            }
        }
        Ok(read)
    }

    // Run once, by hand, to make the witness, which no version ever changes (src/testing.rs pins it):
    // cargo test -p notitia write_the_witness -- --ignored --exact connection::message::tests::write_the_witness
    #[test]
    #[ignore = "writes the witness of the format, once"]
    fn write_the_witness() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exchange-v1.wire");
        fs::write(path, encoded(&examples())).unwrap();
    }

    #[test]
    #[ignore = "writes the witness of version 2, once"]
    fn write_the_witness_of_version_2() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exchange-v2.wire");
        fs::write(path, encoded(&examples_v2())).unwrap();
    }

    // Version 1 is still written to the byte: an `Over` that carries nothing is the one it knew.
    #[test]
    fn the_witness_of_version_2_adds_an_over_that_carries_what_its_sender_noted() {
        let witness = witness_v2();
        assert_eq!(witness, encoded(&examples_v2()));
        assert_eq!(read(&witness, 7).unwrap(), examples_v2());
        assert!(witness.starts_with(&self::witness()), "what version 1 wrote, written the same");
        let body = &Message::Over(noted()).encode().unwrap()[LENGTH_BYTES + 1..];
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(body).unwrap(),
            serde_json::json!({"conflicts": [{"meeting": "recorded-1", "what": "title", "kept": "device-2", "lost": "device-1"}]})
        );
        for broken in [&b"{"[..], b"[]", br#"{"conflicts":[{"meeting":"../x","what":"title","kept":"a","lost":"b"}]}"#]
        {
            assert_eq!(Message::decode(OVER, broken), Err(Broken), "{broken:?}");
        }
    }

    #[test]
    fn the_witness_holds_one_message_of_each_type_and_is_read_and_written_to_the_byte() {
        let witness = witness();
        assert_eq!(witness, encoded(&examples()));
        assert_eq!(read(&witness, witness.len()).unwrap(), examples());
        // The types and their order are the ones of rule 27.
        let kinds: Vec<u8> = examples().iter().map(|message| message.encode().unwrap()[LENGTH_BYTES]).collect();
        assert_eq!(kinds, [1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn a_length_is_four_bytes_big_endian_and_counts_the_type_and_the_body() {
        assert_eq!(Message::Over(Vec::new()).encode().unwrap(), [0, 0, 0, 1, OVER]);
        let second = Message::Second(vec![9; 300]).encode().unwrap();
        assert_eq!(second[..5], [0, 0, 1, 45, SECOND]);
    }

    #[test]
    fn messages_come_back_whole_whatever_the_frames_cut() {
        let witness = witness();
        for chunk in [1, 2, 5, 61, 1_000, witness.len()] {
            assert_eq!(read(&witness, chunk).unwrap(), examples(), "chunk of {chunk}");
        }
    }

    #[test]
    fn what_a_newer_version_adds_to_the_json_is_ignored_and_what_it_names_is_left_out() {
        let json = br#"{"documents":[{"name":"history","digest":"00000000000000000000000000000000","more":1},
            {"name":"settings","digest":"ba7816bf8f01cfea414140de5dae2223"},
            {"name":"meeting/../x","digest":"ba7816bf8f01cfea414140de5dae2223"}],
            "audio":[{"meeting":"recorded-1","tracks":2,"frames":5,"codec":"x"},{"meeting":"../x","tracks":1,"frames":1}],
            "future":true}"#;
        let message = Message::decode(INVENTORY, json).unwrap();
        let Message::Inventory(inventory) = message else { panic!("not an inventory") };
        assert_eq!(inventory.documents.keys().collect::<Vec<_>>(), [&Name::Settings]);
        assert_eq!(inventory.audio, BTreeMap::from([(id("recorded-1"), Audio { tracks: 2, frames: 5 })]));
        let want = br#"{"documents":["history","devices"],"audio":[{"meeting":"recorded-1","from":3,"x":1}],"y":0}"#;
        let Message::Want(want) = Message::decode(WANT, want).unwrap() else { panic!("not a want") };
        assert_eq!(want.documents, [Name::Devices].into());
        assert_eq!(want.audio, BTreeMap::from([(id("recorded-1"), 3)]));
    }

    #[test]
    fn a_fingerprint_that_is_not_one_ends_the_connection() {
        let json = br#"{"documents":[{"name":"settings","digest":"ZZ"}],"audio":[]}"#;
        assert_eq!(Message::decode(INVENTORY, json), Err(Broken));
    }

    #[test]
    fn a_type_unknown_a_body_that_is_not_read_or_not_empty_ends_the_connection() {
        for (kind, body) in [
            (0, &b""[..]),
            (8, b""),
            (INVENTORY, b"{"),
            (WANT, b"[]"),
            (AUDIO, br#"{"meeting":"recorded-1"}"#),
            (AUDIO_END, b"x"),
            (OVER, b"x"),
            (DOCUMENT, b""),
            (DOCUMENT, b"\0"),
            // A name that says more bytes than the message holds, one that names nothing, one that is not text.
            (DOCUMENT, b"\0\x09settings"),
            (DOCUMENT, b"\0\x07history{}"),
            (DOCUMENT, b"\0\x02\xff\xfe{}"),
        ] {
            assert_eq!(Message::decode(kind, body), Err(Broken), "type {kind}: {}", body.escape_ascii());
        }
    }

    #[test]
    fn a_length_no_message_has_is_refused_before_any_memory_is_made_for_it() {
        for length in [0u32, LONGEST_MESSAGE as u32 + 1, u32::MAX] {
            let mut messages = Messages::default();
            messages.push(&length.to_be_bytes());
            assert_eq!(messages.next(), Err(Broken), "length {length}");
            assert!(messages.buffer.capacity() < 64);
        }
        // The longest there is waits for the rest of its bytes.
        let mut messages = Messages::default();
        messages.push(&(LONGEST_MESSAGE as u32).to_be_bytes());
        messages.push(&[SECOND]);
        assert_eq!(messages.next(), Ok(None));
    }

    #[test]
    fn a_document_that_fits_every_name_is_sent_and_a_longer_one_is_not() {
        let longest = id(&"a".repeat(64));
        let name = Name::Deleted(longest);
        let fits = Message::Document { name: name.clone(), bytes: vec![0; MOST_DOCUMENT_BYTES] };
        assert_eq!(fits.encode().map(|message| message.len()), Some(LENGTH_BYTES + LONGEST_MESSAGE));
        assert!(Message::Document { name, bytes: vec![0; MOST_DOCUMENT_BYTES + 1] }.encode().is_none());
    }

    #[test]
    fn what_is_read_is_written_back_as_it_was() {
        let witness = witness();
        let again = encoded(&read(&witness, 7).unwrap());
        assert_eq!(again, witness);
    }

    #[test]
    fn bytes_damaged_in_any_way_are_messages_or_refused_never_a_panic() {
        let (witness, witness_v2) = (witness(), witness_v2());
        each_damaged(&[&witness, &witness_v2], 3_000, |bytes| {
            let _ = read(bytes, 1 + bytes.len() % 97);
        });
    }

    #[test]
    fn a_buffer_that_held_a_long_document_does_not_keep_its_room_for_the_rest() {
        let name = Name::Meeting(id("recorded-1"));
        let document = Message::Document { name, bytes: vec![7; 4 << 20] };
        let mut messages = Messages::default();
        for chunk in document.encode().unwrap().chunks(CLEAR_BYTES) {
            messages.push(chunk);
        }
        assert_eq!(messages.next(), Ok(Some(document)));
        messages.push(&Message::Over(Vec::new()).encode().unwrap());
        assert_eq!(messages.next(), Ok(Some(Message::Over(Vec::new()))));
        assert!(messages.buffer.capacity() <= KEPT_BYTES + CLEAR_BYTES, "{} bytes kept", messages.buffer.capacity());
    }
}
