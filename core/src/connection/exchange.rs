use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::mem;
use std::sync::Arc;

use serde::Serialize;

use super::Over;
use super::file::{FileEnd, Imported};
use super::message::{MOST_DOCUMENT_BYTES, Message, Opened, Outgoing};
use crate::audio::FRAMES_PER_SECOND;
use crate::audio::opus::{PACKET_BYTES, Packet};
use crate::library::link::{Claim, Document, Inventory, Name, Settled, Want};
use crate::library::pairing::Standing;
use crate::library::{Gathering, Noted, Origin};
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
//
// A file is the same exchange one way (rule 40): the device that writes it offers its meetings and serves all of them,
// as if asked, and the one that reads it asks by its own rules what the file offers, then takes it as from a device.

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
#[cfg_attr(test, derive(Debug))]
pub(super) struct Told {
    // None for what is not a meeting's.
    pub meeting: Option<MeetingId>,
    #[serde(flatten)]
    pub conflict: Conflict,
}

// Whom this device exchanges with.
pub(super) enum Peer {
    // A linked device, by the key it is linked under.
    Linked { key: PublicKey, pairing: bool },
    // A file this device writes, of these meetings.
    Writing(Vec<MeetingId>),
    // A file this device reads: the meetings it carries, once its inventory is read.
    Reading(Vec<MeetingId>),
}

// What a device asked for and has not got yet.
struct Taking {
    documents: BTreeSet<Name>,
    audio: BTreeMap<MeetingId, Pending>,
    // What a file carries that this device did not ask for: read and left. A device sends nothing it was not asked.
    passed: BTreeSet<Name>,
    passed_audio: BTreeSet<MeetingId>,
    // The audio the other is sending now.
    incoming: Option<Incoming>,
    owed: Owed,
}

struct Pending {
    from: u64,
    claim: Claim,
}

struct Incoming {
    // None for an audio a file carries that this device did not ask for.
    claim: Option<Claim>,
    tracks: u8,
    frames: u64,
    // The second the next message is.
    next: u64,
    // The first second written: a file always carries an audio from its start, and the part here may hold more.
    from: u64,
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
    peer: Peer,
    // The documents received, or written in a file.
    documents: usize,
    // The audio received whole, or written whole in a file.
    audios: usize,
    conflicts: Vec<Told>,
    // The meetings of a file a deletion here kept out.
    deleted: Vec<MeetingId>,
    // From the first document received to the end, whatever it is: who is who is made once for all of them.
    gathering: Option<Gathering>,
}

impl Exchange {
    pub fn linked(session: Arc<Session>, key: PublicKey, opens: bool, pairing: bool) -> Self {
        let state = if opens { State::Offering } else { State::Listening };
        Self::with(session, state, Peer::Linked { key, pairing })
    }

    // The file of these meetings: what it offers, then all of it.
    pub fn writing(session: Arc<Session>, meetings: Vec<MeetingId>) -> Self {
        Self::with(session, State::Offering, Peer::Writing(meetings))
    }

    pub fn reading(session: Arc<Session>) -> Self {
        Self::with(session, State::Listening, Peer::Reading(Vec::new()))
    }

    fn with(session: Arc<Session>, state: State, peer: Peer) -> Self {
        Self {
            session,
            state,
            peer,
            documents: 0,
            audios: 0,
            conflicts: Vec::new(),
            deleted: Vec::new(),
            gathering: None,
        }
    }

    fn is_file(&self) -> bool {
        !matches!(self.peer, Peer::Linked { .. })
    }

    // Whether this device has something more to say, now.
    pub fn has_more(&self) -> bool {
        matches!(self.state, State::Offering | State::Serving(_))
    }

    pub fn is_done(&self) -> bool {
        matches!(self.state, State::Done)
    }

    // The synchronisation is over: this device notes when, for the user to be told, and says how it went. A file
    // written with no meeting in it, deleted or begun since it was asked for, is no file to send.
    pub fn finish(self) -> Over {
        let Self { session, peer, documents, audios, conflicts, deleted, .. } = self;
        match peer {
            Peer::Linked { key, pairing } => {
                session.library().note_synced(key);
                Over::Synced(Report { peer: key, documents, audios, conflicts, pairing })
            }
            Peer::Writing(_) if documents == 0 => Over::Filed(FileEnd::absent()),
            Peer::Writing(_) => Over::Filed(FileEnd::Written { meetings: documents, audios }),
            Peer::Reading(carried) => {
                let meetings = carried.into_iter().filter(|id| session.library().keeps(id)).collect();
                Over::Filed(FileEnd::Imported(Imported { meetings, audios, conflicts, deleted }))
            }
        }
    }

    // Where what this device takes comes from. A file being written sends and takes nothing.
    fn origin(&self) -> Origin {
        match &self.peer {
            Peer::Linked { key, .. } => Origin::Link { key: *key },
            Peer::Writing(_) | Peer::Reading(_) => Origin::File,
        }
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
            (State::Listening, Message::Inventory(offered)) if self.is_file() => self.open_file(&offered)?,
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
        if let Peer::Writing(meetings) = &self.peer {
            let carried = self.carried(meetings);
            out.say(&Message::Inventory(carried.clone()))?;
            let all = Want { documents: carried.documents.into_keys().collect(), audio: zeroed(carried.audio) };
            return Ok(State::Serving(Serving::of(all, Then::Done)));
        }
        let mine = self.inventory();
        out.say(&Message::Inventory(mine.clone()))?;
        Ok(State::Asking { mine, theirs: None })
    }

    // What a file of these meetings offers: each as the link would offer it, with its audio when it may be lent.
    fn carried(&self, meetings: &[MeetingId]) -> Inventory {
        let holding = self.session.holding();
        let library = self.session.library();
        let names = meetings.iter().cloned().map(Name::Meeting);
        let documents = library.listed(names, holding.as_ref(), MOST_DOCUMENT_BYTES);
        let audio = library.lent(&documents, holding.as_ref());
        Inventory { documents, audio }
    }

    // A file carries meetings and their audio, never the documents of a device: the settings, the devices, the filing
    // and the deletions of the one who wrote it are not the reader's (T-125). What this device asks of it is asked as
    // of a linked device, against what it holds of those meetings alone.
    fn open_file(&mut self, offered: &Inventory) -> Result<State, Refused> {
        let mut carried = Vec::new();
        for name in offered.documents.keys() {
            let Name::Meeting(id) = name else { return Err(Refused::Broken) };
            carried.push(id.clone());
        }
        if offered.audio.keys().any(|id| !offered.documents.contains_key(&Name::Meeting(id.clone()))) {
            return Err(Refused::Broken);
        }
        let holding = self.session.holding();
        let names = offered.documents.keys().cloned();
        let mine = Inventory {
            documents: self.session.library().listed(names, holding.as_ref(), MOST_DOCUMENT_BYTES),
            audio: BTreeMap::new(),
        };
        let (want, mut taking) = self.ask(offered, &mine);
        taking.passed = offered.documents.keys().filter(|name| !want.documents.contains(*name)).cloned().collect();
        taking.passed_audio = offered.audio.keys().filter(|id| !want.audio.contains_key(*id)).cloned().collect();
        self.peer = Peer::Reading(carried);
        Ok(State::Taking(taking))
    }

    // What this device asks of what the other offers, and what it then waits for.
    fn ask(&self, offered: &Inventory, mine: &Inventory) -> (Want, Taking) {
        let holding = self.session.holding();
        let (want, mut claims) = self.session.library().wants(offered, mine, holding.as_ref());
        let audio = want.audio.iter().filter_map(|(meeting, from)| {
            Some((meeting.clone(), Pending { from: *from, claim: claims.remove(meeting)? }))
        });
        let taking = Taking {
            documents: want.documents.clone(),
            audio: audio.collect(),
            passed: BTreeSet::new(),
            passed_audio: BTreeSet::new(),
            incoming: None,
            owed: Owed::Nothing,
        };
        (want, taking)
    }

    // The other's status is read before each document is applied and each piece served: a device forgotten meanwhile,
    // by the user or by what it sent, has nothing more from this one. A file is trusted as far as its code: what it
    // carries is merged as a linked device's would be, and nothing of this device goes into it unasked.
    fn trusted(&self) -> Result<(), Refused> {
        let Peer::Linked { key, .. } = &self.peer else { return Ok(()) };
        match self.session.library().standing(key) {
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
            // A file has no turn of its own: the one who wrote it merged nothing.
            Message::Over(noted) if self.is_file() && !noted.is_empty() => return Err(Refused::Broken),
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
    // left, and the others go on (rule 33): an app that is newer must not stop the sync of the older. What a file
    // carries unasked is left as well.
    fn take_document(&mut self, taking: &mut Taking, name: &Name, bytes: &[u8]) -> Result<(), Refused> {
        // The deletion of a meeting asked for is what was sent when it was deleted after the inventory. A file never
        // carries one.
        let asked = taking.documents.remove(name)
            || matches!(name, Name::Deleted(id) if !self.is_file() && taking.documents.remove(&Name::Meeting(id.clone())));
        if !asked {
            return if taking.passed.remove(name) { Ok(()) } else { Err(Refused::Broken) };
        }
        self.trusted()?;
        let Some(document) = Document::read(name, bytes) else { return Ok(()) };
        self.gathering.get_or_insert_with(|| self.session.library().gather());
        if let Ok(received) = self.session.receive(document, &self.origin()) {
            self.documents += 1;
            let meeting = name.meeting();
            if received.deleted
                && let Some(id) = meeting.filter(|_| self.is_file())
            {
                self.deleted.push(id.clone());
            }
            let told = received.conflicts.into_iter().map(|conflict| Told { meeting: meeting.cloned(), conflict });
            let filed = received.filed.into_iter().map(|(meeting, conflict)| Told { meeting: Some(meeting), conflict });
            self.conflicts.extend(told.chain(filed));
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
            self.conflicts.push(Told { meeting: Some(meeting), conflict });
        }
        Ok(())
    }

    // The values of meetings this device lost or kept when it merged what the other sent: the other is told them, as it
    // merges after this one and would not see them. Those of the settings and the devices are no meeting's to show.
    fn noted(&self) -> Vec<Noted> {
        let noted = self
            .conflicts
            .iter()
            .filter_map(|told| Some(Noted { meeting: told.meeting.clone()?, conflict: told.conflict.clone() }));
        noted.collect()
    }

    // A device goes on from where the part here stops; a file always carries an audio from its start, and the seconds
    // the part already holds are passed over.
    fn take_audio(&mut self, taking: &mut Taking, opened: Opened) -> Result<(), Refused> {
        if taking.incoming.is_some() || opened.tracks == 0 {
            return Err(Refused::Broken);
        }
        let file = self.is_file();
        let (tracks, frames, next) = (opened.tracks, opened.frames, opened.from);
        let incoming = match taking.audio.remove(&opened.meeting) {
            Some(pending) if opened.from == if file { 0 } else { pending.from } => {
                self.trusted()?;
                let holding = self.session.holding();
                let live = self.session.library().intake(&pending.claim, holding.as_ref());
                Incoming { claim: Some(pending.claim), tracks, frames, next, from: pending.from, live }
            }
            None if file && opened.from == 0 && taking.passed_audio.remove(&opened.meeting) => {
                Incoming { claim: None, tracks, frames, next, from: 0, live: false }
            }
            _ => return Err(Refused::Broken),
        };
        taking.incoming = Some(incoming);
        Ok(())
    }

    fn take_second(&self, taking: &mut Taking, body: &[u8]) -> Result<(), Refused> {
        let incoming = taking.incoming.as_mut().ok_or(Refused::Broken)?;
        let packets = packets_of(body, incoming.tracks)?;
        if incoming.live
            && incoming.next >= incoming.from
            && let Some(claim) = &incoming.claim
        {
            let (tracks, next, frames) = (incoming.tracks, incoming.next, incoming.frames);
            incoming.live = self.session.library().take_second(claim, tracks, next, &packets, frames).is_ok();
        }
        incoming.next += 1;
        Ok(())
    }

    fn take_end(&mut self, taking: &mut Taking) -> Result<(), Refused> {
        let incoming = taking.incoming.take().ok_or(Refused::Broken)?;
        if incoming.live
            && let Some(claim) = &incoming.claim
        {
            let holding = self.session.holding();
            let settled = self.session.library().settle_part(claim, incoming.tracks, incoming.frames, holding.as_ref());
            self.audios += usize::from(settled == Settled::Whole);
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
    // recorded since the inventory is left is not sent. A meeting deleted since is sent to a device as its deletion,
    // which the other takes for the copy it asked for, and left out of a file.
    fn serve_document(&mut self, name: Name, out: &mut Outgoing) -> Result<(), Refused> {
        self.trusted()?;
        let recording = matches!(&name, Name::Meeting(id) if self.session.holding().as_ref() == Some(id));
        if recording {
            return Ok(());
        }
        let library = self.session.library();
        let document = library.document(&name).or_else(|| match &name {
            Name::Meeting(id) if !self.is_file() => library.document(&Name::Deleted(id.clone())),
            _ => None,
        });
        match document.and_then(|document| Some((document.name(), document.bytes()?))) {
            Some((name, bytes)) if bytes.len() <= MOST_DOCUMENT_BYTES => {
                out.say(&Message::Document { name, bytes })?;
                self.documents += usize::from(self.is_file());
                Ok(())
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
    // connection to go on from. A file counts the audio it holds whole.
    fn stream(&mut self, mut audio: Streaming, out: &mut Outgoing) -> Result<Option<Streaming>, Refused> {
        let count = window(audio.tracks).min(audio.until.saturating_sub(audio.next));
        let library = self.session.library();
        let seconds = library.window(&audio.meeting, audio.tracks, audio.next, count).unwrap_or_default();
        for packets in &seconds {
            out.say(&Message::Second(packets.as_flattened().to_vec()))?;
        }
        audio.next += seconds.len() as u64;
        if seconds.is_empty() || audio.next >= audio.until {
            out.say(&Message::AudioEnd)?;
            self.audios += usize::from(self.is_file() && audio.next >= audio.until);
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

// Every audio from its start: what a file asks of itself.
fn zeroed(audio: BTreeMap<MeetingId, crate::library::link::Audio>) -> BTreeMap<MeetingId, u64> {
    audio.into_keys().map(|meeting| (meeting, 0)).collect()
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
