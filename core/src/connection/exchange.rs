use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::mem;
use std::sync::Arc;

use serde::Serialize;

use super::message::{MOST_DOCUMENT_BYTES, Message, Opened, Outgoing};
use crate::audio::FRAMES_PER_SECOND;
use crate::audio::opus::{PACKET_BYTES, Packet};
use crate::library::Noted;
use crate::library::link::{Claim, Document, Inventory, Name, Settled, Want};
use crate::library::pairing::Standing;
use crate::meeting::MeetingId;
use crate::meeting::merge::Conflict;
use crate::opening::Refused;
use crate::secret::noise::{CLEAR_BYTES, PublicKey};
use crate::session::Session;

// What two linked devices do once their channel is open (docs/adr/0020-lien-entre-appareils.md, rule 28): one pass, in
// turns, so that only one of them sends in bulk at a time and neither can wait for the other to read.
//
//   the one who opened (O)                          the one who answered (R)
//   Inventory(O)                  ───────────►
//                                 ◄───────────      Inventory(R), Want(R)
//   Want(O), what R asked, Over   ───────────►
//                                 ◄───────────      what O asked, Over
//
// Each side asks for what it lacks, by its own rules, and serves what it reads from its disk when it serves: R serves
// after it merged what O sent.

// What a sender holds back for a turn of the app: the audio is read a window at a time, a frame or so.
const AUDIO_BYTES: usize = CLEAR_BYTES;

// A first look at what a synchronisation did, for the user to be told (US-103). Only counts, keys and the names of the
// values that disagreed: no word of a meeting (product rule 1).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub(super) peer: PublicKey,
    pub(super) documents: usize,
    pub(super) audios: usize,
    pub(super) conflicts: Vec<Told>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) pairing: bool,
}

// A value of a meeting, or of the settings or the devices, that two devices wrote and one of them lost.
#[derive(Serialize)]
pub(super) struct Told {
    // None for what is not a meeting's.
    pub meeting: Option<MeetingId>,
    #[serde(flatten)]
    pub conflict: Conflict,
}

// What a device asked for and has not got yet.
struct Taking {
    documents: BTreeSet<Name>,
    audio: BTreeMap<MeetingId, Pending>,
    // The audio the other is sending now.
    incoming: Option<Incoming>,
    owed: Owed,
}

struct Pending {
    from: u64,
    claim: Claim,
}

struct Incoming {
    claim: Claim,
    tracks: u8,
    frames: u64,
    // The second the next message is.
    next: u64,
    // False once this device gave up this audio: what comes of it is read and left.
    live: bool,
}

// What the other asked of this device, once it has said so.
enum Owed {
    // The one who opens asks, then serves: this device has nothing to serve.
    Nothing,
    // The one who answers has not heard it yet: the first message of the other.
    Awaited,
    Asked(Want),
}

enum Piece {
    Document(Name),
    Audio { meeting: MeetingId, from: u64 },
}

// An audio being sent: the seconds are read a window at a time, so it is never whole in memory.
struct Streaming {
    meeting: MeetingId,
    tracks: u8,
    next: u64,
    until: u64,
}

struct Serving {
    queue: VecDeque<Piece>,
    audio: Option<Streaming>,
    then: Then,
}

enum Then {
    // The other's turn comes.
    Take(Box<Taking>),
    Done,
}

enum State {
    // The one who opens, before its inventory.
    Offering,
    // The one who opens: the inventory and the request of the other come next.
    Asking { mine: Inventory, theirs: Option<Inventory> },
    // The one who answers: the inventory of the other comes first.
    Listening,
    Serving(Serving),
    Taking(Taking),
    Done,
}

pub(super) struct Exchange {
    session: Arc<Session>,
    state: State,
    report: Report,
}

impl Exchange {
    pub fn new(session: Arc<Session>, peer: PublicKey, opens: bool, pairing: bool) -> Self {
        let state = if opens { State::Offering } else { State::Listening };
        Self { session, state, report: Report { peer, documents: 0, audios: 0, conflicts: Vec::new(), pairing } }
    }

    // Whether this device has something more to say, now.
    pub fn has_more(&self) -> bool {
        matches!(self.state, State::Offering | State::Serving(_))
    }

    pub fn is_done(&self) -> bool {
        matches!(self.state, State::Done)
    }

    // The synchronisation is over: this device notes when, for the user to be told, and gives its report.
    pub fn finish(self) -> Report {
        self.session.library().note_synced(self.report.peer);
        self.report
    }

    // What this device says, until `room` bytes are waiting or it has nothing more to say: a window of an audio at a
    // time, so no more than that is read from the disk ahead of what the app takes.
    pub fn send(&mut self, out: &mut Outgoing, room: usize) -> Result<(), Refused> {
        while out.waiting() < room && self.has_more() {
            self.state = match mem::replace(&mut self.state, State::Done) {
                State::Offering => self.offer(out)?,
                State::Serving(serving) => self.serve(serving, out)?,
                other => other,
            };
        }
        Ok(())
    }

    // A message of the other, in its turn: any other is a fault. What this device answers goes to `out`.
    pub fn receive(&mut self, message: Message, out: &mut Outgoing) -> Result<(), Refused> {
        self.state = match (mem::replace(&mut self.state, State::Done), message) {
            (State::Asking { mine, theirs: None }, Message::Inventory(theirs)) => {
                State::Asking { mine, theirs: Some(theirs) }
            }
            (State::Asking { mine, theirs: Some(theirs) }, Message::Want(owed)) => {
                let (want, taking) = self.ask(&theirs, &mine);
                out.say(&Message::Want(want))?;
                State::Serving(Serving::of(owed, Then::Take(Box::new(taking))))
            }
            (State::Listening, Message::Inventory(offered)) => {
                let mine = self.inventory();
                let (want, mut taking) = self.ask(&offered, &mine);
                taking.owed = Owed::Awaited;
                out.say(&Message::Inventory(mine))?;
                out.say(&Message::Want(want))?;
                State::Taking(taking)
            }
            (State::Taking(taking), message) => self.take(taking, message)?,
            _ => return Err(Refused::Broken),
        };
        Ok(())
    }

    fn inventory(&self) -> Inventory {
        let holding = self.session.holding();
        self.session.library().inventory(holding.as_ref(), MOST_DOCUMENT_BYTES)
    }

    fn offer(&mut self, out: &mut Outgoing) -> Result<State, Refused> {
        let mine = self.inventory();
        out.say(&Message::Inventory(mine.clone()))?;
        Ok(State::Asking { mine, theirs: None })
    }

    // What this device asks of what the other offers, and what it then waits for.
    fn ask(&self, offered: &Inventory, mine: &Inventory) -> (Want, Taking) {
        let holding = self.session.holding();
        let (want, mut claims) = self.session.library().wants(offered, mine, holding.as_ref());
        let audio = want.audio.iter().filter_map(|(meeting, from)| {
            Some((meeting.clone(), Pending { from: *from, claim: claims.remove(meeting)? }))
        });
        let taking =
            Taking { documents: want.documents.clone(), audio: audio.collect(), incoming: None, owed: Owed::Nothing };
        (want, taking)
    }

    // The other's status is read before each document is applied and each piece served: a device forgotten meanwhile,
    // by the user or by what it sent, has nothing more from this one.
    fn trusted(&self) -> Result<(), Refused> {
        match self.session.library().standing(&self.report.peer) {
            Standing::Linked => Ok(()),
            Standing::Forgotten => Err(Refused::Forgotten),
            Standing::Unknown => Err(Refused::Unknown),
            Standing::Locked => Err(Refused::Locked),
        }
    }

    fn take(&mut self, mut taking: Taking, message: Message) -> Result<State, Refused> {
        match message {
            Message::Want(want) if matches!(taking.owed, Owed::Awaited) => taking.owed = Owed::Asked(want),
            // Nothing is sent before the other has said what it asks.
            _ if matches!(taking.owed, Owed::Awaited) => return Err(Refused::Broken),
            Message::Document { name, bytes } => self.take_document(&mut taking, &name, &bytes)?,
            Message::Audio(opened) => self.take_audio(&mut taking, opened)?,
            Message::Second(body) => self.take_second(&mut taking, &body)?,
            Message::AudioEnd => self.take_end(&mut taking)?,
            Message::Over(noted) if taking.incoming.is_none() => {
                self.take_noted(noted)?;
                return match taking.owed {
                    Owed::Nothing => Ok(State::Done),
                    Owed::Asked(want) => Ok(State::Serving(Serving::of(want, Then::Done))),
                    Owed::Awaited => Err(Refused::Broken),
                };
            }
            Message::Over(_) | Message::Inventory(_) | Message::Want(_) => return Err(Refused::Broken),
        }
        Ok(State::Taking(taking))
    }

    // A document that was not asked for ends the connection; one that cannot be read, or that this device refuses, is
    // left, and the others go on (rule 33): an app that is newer must not stop the sync of the older.
    fn take_document(&mut self, taking: &mut Taking, name: &Name, bytes: &[u8]) -> Result<(), Refused> {
        // The deletion of a meeting asked for is what was sent when it was deleted after the inventory.
        let asked = taking.documents.remove(name)
            || matches!(name, Name::Deleted(id) if taking.documents.remove(&Name::Meeting(id.clone())));
        if !asked {
            return Err(Refused::Broken);
        }
        self.trusted()?;
        let Some(document) = Document::read(name, bytes) else { return Ok(()) };
        if let Ok(received) = self.session.receive(document) {
            self.report.documents += 1;
            let meeting = name.meeting();
            let told = received.conflicts.into_iter().map(|conflict| Told { meeting: meeting.cloned(), conflict });
            let filed = received.filed.into_iter().map(|(meeting, conflict)| Told { meeting: Some(meeting), conflict });
            self.report.conflicts.extend(told.chain(filed));
        }
        Ok(())
    }

    // What the other noted when it merged what this device sent, which this device, merging after it, cannot see: noted
    // here too, and told to the app with the rest. A value that is no name of one is left.
    fn take_noted(&mut self, noted: Vec<Noted>) -> Result<(), Refused> {
        if noted.is_empty() {
            return Ok(());
        }
        self.trusted()?;
        for Noted { meeting, conflict } in noted.into_iter().filter(Noted::is_sound) {
            self.session.library().note_told_conflicts(&meeting, std::slice::from_ref(&conflict));
            self.report.conflicts.push(Told { meeting: Some(meeting), conflict });
        }
        Ok(())
    }

    // The values of meetings this device lost or kept when it merged what the other sent: the other is told them, as it
    // merges after this one and would not see them. Those of the settings and the devices are no meeting's to show.
    fn noted(&self) -> Vec<Noted> {
        let noted = self
            .report
            .conflicts
            .iter()
            .filter_map(|told| Some(Noted { meeting: told.meeting.clone()?, conflict: told.conflict.clone() }));
        noted.collect()
    }

    fn take_audio(&mut self, taking: &mut Taking, opened: Opened) -> Result<(), Refused> {
        let pending = taking.audio.remove(&opened.meeting).filter(|pending| pending.from == opened.from);
        let Some(pending) = pending.filter(|_| taking.incoming.is_none() && opened.tracks > 0) else {
            return Err(Refused::Broken);
        };
        self.trusted()?;
        let holding = self.session.holding();
        let live = self.session.library().intake(&pending.claim, holding.as_ref());
        taking.incoming = Some(Incoming {
            claim: pending.claim,
            tracks: opened.tracks,
            frames: opened.frames,
            next: opened.from,
            live,
        });
        Ok(())
    }

    fn take_second(&self, taking: &mut Taking, body: &[u8]) -> Result<(), Refused> {
        let incoming = taking.incoming.as_mut().ok_or(Refused::Broken)?;
        let packets = packets_of(body, incoming.tracks)?;
        if incoming.live {
            let (claim, tracks, next, frames) = (&incoming.claim, incoming.tracks, incoming.next, incoming.frames);
            incoming.live = self.session.library().take_second(claim, tracks, next, &packets, frames).is_ok();
        }
        incoming.next += 1;
        Ok(())
    }

    fn take_end(&mut self, taking: &mut Taking) -> Result<(), Refused> {
        let incoming = taking.incoming.take().ok_or(Refused::Broken)?;
        if incoming.live {
            let holding = self.session.holding();
            let settled =
                self.session.library().settle_part(&incoming.claim, incoming.tracks, incoming.frames, holding.as_ref());
            self.report.audios += usize::from(settled == Settled::Whole);
        }
        Ok(())
    }

    // One piece of what the other asked, or its window of audio, or the end of the turn.
    fn serve(&mut self, mut serving: Serving, out: &mut Outgoing) -> Result<State, Refused> {
        if let Some(audio) = serving.audio.take() {
            serving.audio = self.stream(audio, out)?;
            return Ok(State::Serving(serving));
        }
        match serving.queue.pop_front() {
            Some(Piece::Document(name)) => self.serve_document(name, out)?,
            Some(Piece::Audio { meeting, from }) => serving.audio = self.open_audio(meeting, from, out)?,
            None => {
                out.say(&Message::Over(self.noted()))?;
                return Ok(match serving.then {
                    Then::Take(taking) => State::Taking(*taking),
                    Then::Done => State::Done,
                });
            }
        }
        Ok(State::Serving(serving))
    }

    // Read again from the disk as it is now: one that cannot be read, that is too long for a message, or that is being
    // recorded since the inventory is left is not sent. A meeting deleted since is sent as its deletion, which the other
    // takes for the copy it asked for.
    fn serve_document(&self, name: Name, out: &mut Outgoing) -> Result<(), Refused> {
        self.trusted()?;
        let recording = matches!(&name, Name::Meeting(id) if self.session.holding().as_ref() == Some(id));
        if recording {
            return Ok(());
        }
        let library = self.session.library();
        let document = library.document(&name).or_else(|| match &name {
            Name::Meeting(id) => library.document(&Name::Deleted(id.clone())),
            _ => None,
        });
        match document.and_then(|document| Some((document.name(), document.bytes()?))) {
            Some((name, bytes)) if bytes.len() <= MOST_DOCUMENT_BYTES => {
                Ok(out.say(&Message::Document { name, bytes })?)
            }
            _ => Ok(()),
        }
    }

    // Checked again as for the offer: an audio erased or taken since is not sent.
    fn open_audio(&self, meeting: MeetingId, from: u64, out: &mut Outgoing) -> Result<Option<Streaming>, Refused> {
        self.trusted()?;
        let holding = self.session.holding();
        let Some(lent) = self.session.library().lend(&meeting, holding.as_ref()) else { return Ok(None) };
        let until = lent.frames.div_ceil(FRAMES_PER_SECOND as u64);
        out.say(&Message::Audio(Opened { meeting: meeting.clone(), tracks: lent.tracks, from, frames: lent.frames }))?;
        Ok(Some(Streaming { meeting, tracks: lent.tracks, next: from, until }))
    }

    // A window of seconds. An audio that cannot be read on is ended where it is: what was sent is kept for the next
    // connection to go on from.
    fn stream(&self, mut audio: Streaming, out: &mut Outgoing) -> Result<Option<Streaming>, Refused> {
        let count = window(audio.tracks).min(audio.until.saturating_sub(audio.next));
        let library = self.session.library();
        let seconds = library.window(&audio.meeting, audio.tracks, audio.next, count).unwrap_or_default();
        for packets in &seconds {
            out.say(&Message::Second(packets.as_flattened().to_vec()))?;
        }
        audio.next += seconds.len() as u64;
        if seconds.is_empty() || audio.next >= audio.until {
            out.say(&Message::AudioEnd)?;
            return Ok(None);
        }
        Ok(Some(audio))
    }
}

impl Serving {
    // The devices before the settings, the deletions before the copies, the meetings before their audio: what the trust
    // rests on first, and nothing is received before what refuses it.
    fn of(want: Want, then: Then) -> Self {
        let rank = |name: &Name| match name {
            Name::Devices => 0,
            Name::Settings => 1,
            Name::Organisation => 2,
            Name::Deleted(_) => 3,
            Name::Meeting(_) => 4,
        };
        let mut documents: Vec<Name> = want.documents.into_iter().collect();
        documents.sort_by_key(rank);
        let audio = want.audio.into_iter().map(|(meeting, from)| Piece::Audio { meeting, from });
        let queue = documents.into_iter().map(Piece::Document).chain(audio).collect();
        Self { queue, audio: None, then }
    }
}

// The seconds a window holds: what a frame of the channel carries of them, one at least.
fn window(tracks: u8) -> u64 {
    let second = usize::from(tracks) * FRAMES_PER_SECOND * PACKET_BYTES;
    (AUDIO_BYTES / second.max(1)).max(1) as u64
}

// The packets of a second: each track has the same count of frames, from one to a second of them.
fn packets_of(body: &[u8], tracks: u8) -> Result<Vec<Packet>, Refused> {
    let (packets, rest) = body.as_chunks::<PACKET_BYTES>();
    let tracks = usize::from(tracks);
    let sound = rest.is_empty()
        && !packets.is_empty()
        && tracks > 0
        && packets.len().is_multiple_of(tracks)
        && packets.len() / tracks <= FRAMES_PER_SECOND;
    sound.then(|| packets.to_vec()).ok_or(Refused::Broken)
}
