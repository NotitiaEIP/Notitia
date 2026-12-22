pub(crate) mod conflicts;
pub(crate) mod devices;
mod identity;
mod index;
pub(crate) mod link;
mod organisation;
pub(crate) mod pairing;
pub(crate) mod ranked;
mod sealed;
mod searches;
mod settings;
mod store;
mod synced;

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{fmt, io, mem};

use serde::Serialize;
use time::UtcDateTime;

use crate::audio::{self, AudioError};
use crate::meeting::merge::Conflict;
use crate::meeting::{
    self, ActionId, Change, Due, Erase, Here, KeepAudio, Meeting, MeetingId, MinutesState, Stamper, Trace,
    TranscriptLine, key,
};
use crate::people::{PeopleChange, Roster};
use crate::search::Suggestions;
use crate::secret::Key;
use crate::secret::noise::PublicKey;
use crate::stage::{Able, Stage, Stages, every_passage_failed};
pub use conflicts::{Line, MeetingLines, Side, Sides, Subject};
use organisation::Kept;
pub use organisation::{Filing, Organise, OrganiseError};
use pairing::{Invitation, Known, Own};
pub(crate) use ranked::lock;
use ranked::{Rank, Ranked};
pub use settings::Choice;
use settings::Settings;
use store::{Loaded, Store};
use synced::Notes;
pub use synced::{Address, Noted, Shown};

// Called on the thread that asked for the change, once the meetings have changed and before their file is written:
// a tick shows at once. It may read a meeting back. It must not ask for a change, which would wait for itself.
pub trait Listener: Send + Sync {
    fn on_event(&self, event: &Event);
}

// A meeting comes without its lines: the list, the actions and the reminders do not read them. Crosses the bridge
// as text, written here as it stands: tests/fixtures/bridge/events.json holds one of each kind, which every app
// reads in its own tests.
#[derive(Serialize)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
#[expect(clippy::large_enum_variant, reason = "an event lives for one call: a box would only add an allocation")]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Event {
    // Every meeting, the latest first: once the folder is read, and again when samples are lent. With the stage of
    // each that is not ready, absent for one that is (docs/adr/0025-etat-d-une-reunion.md).
    Listed {
        meetings: Vec<Meeting>,
        #[serde(skip_serializing_if = "BTreeMap::is_empty")]
        stages: BTreeMap<MeetingId, Stage>,
    },
    // New when the app does not know it yet. `at` is its place in the list once changed: no app sorts. `arrived` once,
    // when it came new from elsewhere, for the app to show it coming (US-105); absent for any other change. Its stage
    // goes with it, so that no app shows a meeting with the stage of another moment; absent when it is ready.
    Changed {
        meeting: Meeting,
        at: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        arrived: Option<Origin>,
        #[serde(skip_serializing_if = "Stage::is_ready")]
        stage: Stage,
    },
    Removed {
        meetings: Vec<MeetingId>,
    },
    // The meetings whose file is behind what the app shows. Empty once every one is written.
    Unsaved {
        meetings: Vec<MeetingId>,
    },
    // Every choice of the user, as the core applies it: once the meetings are listed, and again at each change.
    Settings {
        keep_audio: KeepAudio,
    },
    // The devices linked to this one, "My devices" without this device: at launch, and when one is linked, renamed or
    // forgotten. Empty while the list cannot be read: nobody is to be called then.
    Devices {
        devices: Vec<Linked>,
    },
    // The values of meetings that two devices wrote and this one kept of only one, until the user reads them, named
    // for the user: at launch, then when a conflict is noted or read, a device that names a side changes, or a meeting
    // whose action a line names changes (docs/adr/0020-lien-entre-appareils.md, rule 38).
    Conflicts {
        meetings: Vec<MeetingLines>,
    },
    // The meetings that came new from elsewhere and that the user has not opened here yet: at launch, and after the
    // change that brought one or the request that opened it. Kept on this device alone.
    Unopened {
        meetings: Vec<MeetingId>,
    },
    // How the user files the meetings: at launch, and at each change, made here or received.
    Organisation(Filing),
    // Who is who, as the apps colour people: the whole table before the meetings at launch, then what moved, before any
    // change of the meetings that moves a name or a colour and after a removal, so that no app shows a name without its
    // colour, and once at the end of a synchronisation or a file read (docs/adr/0024-personnes.md).
    People(PeopleChange),
    // The stage of every meeting that is not ready, once the engines of this device moved one: a meeting that changes
    // carries its own.
    Stages {
        meetings: BTreeMap<MeetingId, Stage>,
    },
}

// Where a document received comes from: a linked device, by its key, or a file read. Told as the meeting arrives, with
// nothing of the meeting: a key is all the app needs to name the device.
#[derive(Clone, Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Origin {
    Link { key: PublicKey },
    File,
}

#[cfg(test)]
impl Origin {
    // A device this one never synced with: nothing it sends is told as arrived.
    pub(crate) fn first_sync() -> Self {
        Self::Link { key: PublicKey::parse(&"5a".repeat(32)).unwrap() }
    }
}

// A device the user linked to this one: its key says which to call, which is all a connection needs.
#[derive(Clone, Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(rename_all = "camelCase")]
pub struct Linked {
    pub key: String,
    pub device: String,
    pub name: String,
    // When it last synced with this device. Absent until it has.
    #[serde(with = "meeting::instant::option", skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<UtcDateTime>,
    // Where the app that dials reached it last, as that app said. Absent until it has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    // This device syncs with it only when the user asks (rule 41). Absent while it syncs on its own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sync_by_hand: bool,
}

#[derive(Debug, PartialEq)]
pub enum LibraryError {
    NotFound,
    // The folder or the file of the meeting.
    Unreadable,
    // Another session, in this process or another, keeps the meetings of this folder.
    Busy,
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LibraryError::NotFound => "no meeting has this identifier",
            LibraryError::Unreadable => "the meetings cannot be read",
            LibraryError::Busy => "another session holds the meetings",
        })
    }
}

impl std::error::Error for LibraryError {}

// Where the lines of a meeting are. The rest of it is always in memory.
enum Transcript {
    // In its file, read when the meeting is opened. `unheard`: every passage of them failed, read before they left the
    // memory, so that its stage is told without opening the file. Lines change only in memory: it cannot go stale.
    Written { unheard: bool },
    // Ahead of the file, a recording say: held until a write succeeds.
    Unwritten(Vec<TranscriptLine>),
    // A sample: never written.
    Lent(Vec<TranscriptLine>),
}

struct Entry {
    // Without its lines.
    meeting: Meeting,
    transcript: Transcript,
}

struct Meetings {
    // The latest first.
    entries: Vec<Entry>,
    // The meetings deleted for good, here and on every linked device: each has its trace, read at launch by its name.
    traced: BTreeSet<MeetingId>,
    // Traces not written yet: each is, before the file of its meeting goes.
    traces: BTreeMap<MeetingId, Trace>,
    // Samples deleted, for as long as the app runs, never shared: they come back at the next launch. A meeting deleted
    // comes back neither with the samples lent again nor from the recorder.
    put_away: HashSet<MeetingId>,
}

pub(crate) type Clock = Box<dyn Fn() -> UtcDateTime + Send + Sync>;

// The time since the library opened, on a clock that never goes back, which the hour of the device may: the pace of a
// transcription is measured on it.
pub(crate) type Elapsed = Box<dyn Fn() -> Duration + Send + Sync>;

// What a change tells the app, and the meetings whose file must follow it.
#[derive(Default)]
struct Told {
    event: Option<Event>,
    files: Vec<MeetingId>,
    // The meeting it brought new from elsewhere: unopened, told after the change so that the app knows it already.
    arrived: Option<MeetingId>,
    // The values of a meeting received that lost, noted once the change is told: no line names a text the app has
    // not been told yet.
    conflicts: Option<(MeetingId, Vec<Conflict>)>,
}

impl Told {
    // The meeting it tells came new from `origin`.
    fn arrived(&mut self, origin: &Origin) {
        if let Some(Event::Changed { meeting, arrived, .. }) = &mut self.event {
            *arrived = Some(origin.clone());
            self.arrived = Some(meeting.id.clone());
        }
    }
}

// Held by a connection or a file read while it may receive meetings (Library::gather).
pub(crate) struct Gathering(Arc<Library>);

impl Drop for Gathering {
    fn drop(&mut self) {
        self.0.gathered();
    }
}

// The choices of the user, and whether their file is behind them: a full disk, say.
struct Chosen {
    settings: Settings,
    unwritten: bool,
}

// The meetings of a folder: the one place that holds them, changes them and writes them.
pub struct Library {
    // With the key of the app: without one, no meeting nor audio is written, and no audio is read.
    store: Store,
    // Two sessions on one folder would each keep the meetings in memory and write over each other's files, and the
    // guard of one would take the call of the other for a crash (docs/adr/0018-modeles-du-coeur.md, point 14).
    _held: Option<std::fs::File>,
    // Dates each value written here, with the identifier of this device.
    stamper: Stamper,
    listener: Arc<dyn Listener>,
    clock: Clock,
    elapsed: Elapsed,
    // The meetings whose file is behind. Held from a change to its file, so one change is made at a time: the
    // events and the files follow the order of the changes. Each lock below has its rank (ranked.rs), which says what
    // it may be taken under.
    behind: Ranked<BTreeSet<MeetingId>>,
    // Held only to read or to change a meeting, never across the disk or the listener: opening a meeting does not
    // wait for a write.
    meetings: Ranked<Meetings>,
    // Held from a choice to its file and its event, so two choices are written and told in the order they are made.
    settings: Ranked<Chosen>,
    // The key pair of this device, drawn at its first pairing.
    identity: Ranked<Own>,
    // "My devices", shared by the devices that are linked.
    devices: Ranked<Known>,
    // What the synchronisations left on this device.
    notes: Ranked<Notes>,
    // How the user files the meetings, shared by the devices that are linked.
    organisation: Ranked<Kept>,
    // Who is who, as the apps last heard it.
    people: Ranked<Roster>,
    // Where each meeting stands, as the apps last heard it.
    stages: Ranked<Stages>,
    // The QR being shown.
    invitation: Ranked<Option<Invitation>>,
    // Held from reading "My devices" to telling them, so that two changes are told in the order they were made.
    announcing: Ranked<()>,
    // The words offered last, with what they were counted from: a count reads every meeting. Held for an instant.
    suggested: Ranked<Option<(searches::Counted, Suggestions)>>,
    // The audios a connection is receiving, so that one writes each. Held for an instant; a claim lets its audio go
    // when it is dropped, which holds the registry on its own.
    receiving: Arc<Ranked<BTreeSet<MeetingId>>>,
}

impl Library {
    #[expect(clippy::disallowed_methods, reason = "the clocks of the core: every rule is handed them")]
    pub fn open(
        directory: impl Into<PathBuf>,
        key: Option<Key>,
        listener: Arc<dyn Listener>,
    ) -> Result<Self, LibraryError> {
        let opened = Instant::now();
        let elapsed = Box::new(move || opened.elapsed());
        Self::open_with_clocks(directory.into(), key, listener, Box::new(UtcDateTime::now), elapsed)
    }

    // The pace of a transcription stands still: a test that measures it hands its own clock.
    #[cfg(test)]
    pub(crate) fn open_at(
        directory: PathBuf,
        key: Option<Key>,
        listener: Arc<dyn Listener>,
        clock: Clock,
    ) -> Result<Self, LibraryError> {
        Self::open_with_clocks(directory, key, listener, clock, Box::new(|| Duration::ZERO))
    }

    pub(crate) fn open_with_clocks(
        directory: PathBuf,
        key: Option<Key>,
        listener: Arc<dyn Listener>,
        clock: Clock,
        elapsed: Elapsed,
    ) -> Result<Self, LibraryError> {
        let read = |_: io::Error| LibraryError::Unreadable;
        let store = Store::open(directory, key).map_err(read)?;
        // Before anything is written or a draft deleted: the drafts of another session are its writes under way.
        let held = store.hold().map_err(|_| LibraryError::Busy)?;
        let device = store.device().map_err(read)?;
        let now = clock();
        let Loaded { meetings: mut stored, unheard, index, clear, deleted, unfinished } =
            store.load(now).map_err(read)?;
        // First, before anything is repaired or told: a meeting from before the link is held by the device that has it.
        // In memory only, as the file is not written at launch: it gets the name with its next write.
        stored.iter_mut().for_each(|meeting| meeting.claimed(&device));
        // A file this app cannot read is not rewritten until the user chooses: a newer app may have written it.
        let settings = store.settings().unwrap_or_default();
        let known = Known::read(store.devices());
        let notes = Notes::read(store.synced());
        let organisation = Kept::read(store.organisation());
        // From where the files say the clock was: nothing else is kept of it, so a launch never sets it back.
        let stamper = Stamper::new(device);
        let ticks = stored.iter().flat_map(Meeting::ticks).chain(settings.marks.ticks()).chain(known.devices.ticks());
        let ticks = ticks.chain(organisation.organisation.ticks());
        stamper.saw(ticks, now);
        // A recording the app did not live to stop lasts as long as its audio, when it is its own: the audio of a copy
        // is partly received, and says nothing of how long it lasted. Only an audio whose size tells another length
        // than its meeting's is opened: a launch deciphers none of three hundred meetings whose minutes wait for a
        // model.
        let cut = |meeting: &&Meeting| {
            let seconds = store.audio(&meeting.id, false).ok().and_then(|file| audio::seconds(file).ok());
            seconds.is_some_and(|seconds| seconds != meeting.duration_ms.div_ceil(1_000))
        };
        let lasted: Vec<Change> = stored
            .iter()
            .filter(|meeting| meeting.minutes == MinutesState::Writing && meeting.audio_erased_at.is_none())
            .filter(|meeting| meeting.recorded_by(stamper.device()))
            .filter(cut)
            .filter_map(|meeting| {
                let duration_ms = open_audio(&store, &meeting.id).ok()?.duration_ms();
                Some(Change::Lasted { meeting: meeting.id.clone(), duration_ms })
            })
            .collect();
        let entries = stored.into_iter().map(|meeting| {
            let transcript = Transcript::Written { unheard: unheard.contains(&meeting.id) };
            Entry { meeting, transcript }
        });
        let mut meetings =
            Meetings { entries: entries.collect(), traced: deleted, traces: BTreeMap::new(), put_away: HashSet::new() };
        meetings.sort();
        let mut behind: BTreeSet<MeetingId> = lasted
            .into_iter()
            .filter_map(|change| meetings.apply(change, &Here { now, stamp: stamper.next(now) }))
            .flat_map(|(_, files)| files)
            .collect();
        // Written in clear before the files were sealed: sealed now, by the same path as any file behind. Without a key
        // they stay as they are, read and never written.
        if store.key().is_some() {
            behind.extend(clear);
        }
        behind.extend(unfinished);
        let listed = meetings.list();
        let mut people = Roster::default();
        if let Some(table) = people.listed(&listed) {
            listener.on_event(&Event::People(table));
        }
        let mut stages = Stages::new(stamper.device());
        let table = stages.listed(&listed, &unheard, elapsed());
        listener.on_event(&Event::Listed { meetings: listed, stages: table });
        listener.on_event(&Event::Settings { keep_audio: settings.keep_audio });
        // After the list: the first screen does not wait for a cache, nor for the meetings that lasted, to reach the
        // disk.
        if let Some(index) = index {
            store.keep(index);
        }
        let library = Self {
            store,
            _held: held,
            stamper,
            listener,
            clock,
            elapsed,
            behind: Ranked::new(Rank::Behind, behind),
            meetings: Ranked::new(Rank::Meetings, meetings),
            settings: Ranked::new(Rank::Settings, Chosen { settings, unwritten: false }),
            identity: Ranked::new(Rank::Identity, Own::Unread),
            devices: Ranked::new(Rank::Devices, known),
            notes: Ranked::new(Rank::Notes, notes),
            organisation: Ranked::new(Rank::Organisation, organisation),
            people: Ranked::new(Rank::People, people),
            stages: Ranked::new(Rank::Stages, stages),
            invitation: Ranked::new(Rank::Invitation, None),
            announcing: Ranked::new(Rank::Announcing, ()),
            suggested: Ranked::new(Rank::Suggested, None),
            receiving: Arc::new(Ranked::new(Rank::Receiving, BTreeSet::new())),
        };
        library.tell_devices();
        library.tell_notes();
        library.tell_filing();
        library.catch_up(&mut lock(&library.behind), &BTreeSet::new());
        Ok(library)
    }

    // The whole meeting, lines included.
    pub fn meeting(&self, id: &MeetingId) -> Result<Meeting, LibraryError> {
        self.whole(id).ok_or(LibraryError::NotFound)?.map_err(|_| LibraryError::Unreadable)
    }

    // Says nothing back: what changed, and a file that could not be written, come as events. A change that leaves
    // the meetings as they were tells nothing.
    pub fn apply(&self, change: Change) {
        self.change(change);
    }

    // Whether the meetings changed: the pipeline learns so that a window it heard was kept.
    pub(crate) fn change(&self, change: Change) -> bool {
        self.changing(|told| {
            let reads = lock(&self.meetings).reads_lines(&change, self.stamper.device()).cloned();
            if let Some(meeting) = reads {
                self.hold_lines(&meeting);
            }
            let now = self.now();
            let changed = lock(&self.meetings).apply(change, &Here { now, stamp: self.stamper.next(now) });
            let Some((event, files)) = changed else { return false };
            *told = Told { event: Some(event), files, ..Told::default() };
            true
        })
    }

    // One change at a time, made here or received: `make` changes the meetings and says in `told` what the app hears
    // of it and which files follow. Then the app is told, then the files are written.
    fn changing<T>(&self, make: impl FnOnce(&mut Told) -> T) -> T {
        let mut behind = lock(&self.behind);
        let were_behind = behind.clone();
        let mut told = Told::default();
        let made = make(&mut told);
        // Before the listener is told: one that panics leaves the files to the next change, never unwritten.
        behind.extend(told.files);
        // What the apps hear, in one order: who is who, then the change with the stages it moves, then what the notes
        // say of it.
        if let Some(mut event) = told.event {
            self.stage(&mut event);
            let people = self.people_after(&event).map(Event::People);
            // A name comes with its colour, and a meeting goes before the colours of its people.
            let order = match &event {
                Event::Removed { .. } => [Some(&event), people.as_ref()],
                _ => [people.as_ref(), Some(&event)],
            };
            order.into_iter().flatten().for_each(|told| self.listener.on_event(told));
            if let Event::Removed { meetings } = &event {
                self.forget_notes(meetings);
                self.forget_filed(meetings);
            }
            // Conflicts noted are told named from the meeting as it now is; without any, the lines it had may name an
            // action it changed.
            let noted = told.conflicts.is_some_and(|(meeting, conflicts)| self.note_conflicts(&meeting, &conflicts));
            if let (false, Event::Changed { meeting, .. }) = (noted, &event) {
                self.reread_conflicts(&meeting.id);
            }
        }
        if let Some(meeting) = told.arrived {
            self.note_unopened(meeting);
        }
        self.catch_up(&mut behind, &were_behind);
        made
    }

    // The stages that go with what `event` tells. Lines are read for minutes written alone, which every passage may have
    // left empty.
    fn stage(&self, event: &mut Event) {
        let now = (self.elapsed)();
        match event {
            Event::Listed { meetings, stages } => {
                let unheard = lock(&self.meetings).unheard();
                *stages = lock(&self.stages).listed(meetings, &unheard, now);
            }
            Event::Changed { meeting, stage, .. } => {
                let written = matches!(meeting.minutes, MinutesState::Written { .. });
                let unheard = written && lock(&self.meetings).unheard_of(&meeting.id);
                *stage = lock(&self.stages).changed(meeting, unheard, now);
            }
            Event::Removed { meetings } => lock(&self.stages).removed(meetings),
            Event::Unsaved { .. }
            | Event::Settings { .. }
            | Event::Devices { .. }
            | Event::Conflicts { .. }
            | Event::Unopened { .. }
            | Event::Organisation(_)
            | Event::People(_)
            | Event::Stages { .. } => {}
        }
    }

    // What the engines of this device can do changed: the stages it moves are told. Under `behind`, as a change: a window
    // heard meanwhile is told before with the engines of before, or after with these, never with stale ones after them.
    pub(crate) fn able(&self, able: Able) {
        let _changes = lock(&self.behind);
        let now = (self.elapsed)();
        let table = {
            let meetings = lock(&self.meetings);
            let all = meetings.entries.iter().map(|entry| (&entry.meeting, entry.unheard()));
            lock(&self.stages).able(able, all, now)
        };
        if let Some(meetings) = table {
            self.listener.on_event(&Event::Stages { meetings });
        }
    }

    // What moved of who is who once the meetings told by `event` have changed.
    fn people_after(&self, event: &Event) -> Option<PeopleChange> {
        let mut people = lock(&self.people);
        match event {
            Event::Listed { meetings, .. } => people.listed(meetings),
            Event::Changed { meeting, .. } => people.changed(meeting),
            Event::Removed { meetings } => people.removed(meetings),
            Event::Unsaved { .. }
            | Event::Settings { .. }
            | Event::Devices { .. }
            | Event::Conflicts { .. }
            | Event::Unopened { .. }
            | Event::Organisation(_)
            | Event::People(_)
            | Event::Stages { .. } => None,
        }
    }

    // Meetings are about to be received together, by a synchronisation or a file read: who is who is made once, when the
    // gathering is dropped, however the connection ends.
    pub(crate) fn gather(self: &Arc<Self>) -> Gathering {
        lock(&self.people).gather();
        Gathering(Arc::clone(self))
    }

    // Under `behind`, as a change: told in the order of the changes, never between a meeting and its people.
    fn gathered(&self) {
        let _changes = lock(&self.behind);
        let change = lock(&self.people).gathered();
        if let Some(change) = change {
            self.listener.on_event(&Event::People(change));
        }
    }

    // Heard lines are added to those of the file, never to a copy the pipeline read before: a line corrected meanwhile
    // stays corrected. They are brought into memory under `behind`, so no change comes between the read and the
    // adding, and only for a change that will take them. A file that cannot be read keeps them: nothing is added.
    fn hold_lines(&self, id: &MeetingId) {
        if let Ok(file) = self.store.read(id) {
            lock(&self.meetings).hold(id, file.transcript);
        }
    }

    // The files of the meetings just changed, and those left behind by an earlier failure, a full disk say, which
    // are tried again with each change.
    fn catch_up(&self, behind: &mut BTreeSet<MeetingId>, were_behind: &BTreeSet<MeetingId>) {
        behind.retain(|id| self.reconcile(id).is_err());
        if behind != were_behind {
            self.listener.on_event(&Event::Unsaved { meetings: behind.iter().cloned().collect() });
        }
    }

    // The audio of a meeting, to add sound to: made the first time, taken up where it stopped after that. A sample
    // has none, nor a meeting the library does not keep.
    pub fn record(&self, id: &MeetingId, tracks: usize) -> Result<audio::Writer, AudioError> {
        let key = self.store.key().ok_or(AudioError::Locked)?;
        // Held as a change holds it: a meeting deleted or erased meanwhile does not get an audio back.
        let _changes = lock(&self.behind);
        if !lock(&self.meetings).records(id) {
            return Err(AudioError::Absent);
        }
        audio::Writer::open(self.store.audio(id, true)?, key, tracks)
    }

    // What `which` makes of the meetings kept in a file that this device recorded: the only ones it hears, whose minutes
    // it writes and whose audio it marks erased.
    pub(crate) fn ours<T>(&self, which: impl Fn(&Meeting) -> Option<T>) -> Vec<T> {
        let device = self.stamper.device();
        self.kept(|kept| kept.recorded_by(device).then(|| which(kept)).flatten())
    }

    // What `read` makes of every meeting, samples included, in the order of the list. The meetings are held for the
    // length of the call alone: what is made of them is told after.
    pub(crate) fn view<T>(&self, read: impl FnOnce(&[&Meeting]) -> T) -> T {
        let meetings = lock(&self.meetings);
        let all: Vec<&Meeting> = meetings.entries.iter().map(|entry| &entry.meeting).collect();
        read(&all)
    }

    // What `which` makes of the meetings kept in a file, in the order of the list: the latest first.
    pub(crate) fn kept<T>(&self, which: impl Fn(&Meeting) -> Option<T>) -> Vec<T> {
        let meetings = lock(&self.meetings);
        let kept = meetings.entries.iter().filter(|entry| !matches!(entry.transcript, Transcript::Lent(_)));
        kept.filter_map(|entry| which(&entry.meeting)).collect()
    }

    // Gone once marked erased, though its file may wait to be deleted: nothing reads it again.
    pub fn audio(&self, id: &MeetingId) -> Result<audio::Reader, AudioError> {
        if lock(&self.meetings).erased(id) {
            return Err(AudioError::Absent);
        }
        open_audio(&self.store, id)
    }

    // The audio of the meetings kept as long as the user chose but that of `spared`, the one being recorded. Whether a
    // meeting changed.
    pub(crate) fn erase_audio(&self, spared: Option<&MeetingId>, let_go: impl FnOnce()) -> bool {
        let (now, keep, device) = (self.now(), self.keep_audio(), self.stamper.device());
        let due = |kept: &Meeting| meeting::erase(kept, device, now, keep);
        self.erase_where(|kept| if Some(&kept.id) == spared { None } else { due(kept) }, let_go)
    }

    // Asked by the user for this meeting alone, whatever the days they keep the audio. Whether the meeting changed.
    pub(crate) fn erase_audio_of(&self, id: &MeetingId, let_go: impl FnOnce()) -> bool {
        let device = self.stamper.device();
        self.erase_where(|kept| (&kept.id == id).then(|| meeting::erase_now(kept, device)), let_go)
    }

    // Once the pipeline has heard a meeting whole, on its own thread: it holds no audio open by then, and the recorder
    // never holds a meeting heard whole. Until heard, its audio goes now, its minutes written from its lines.
    pub(crate) fn erase_heard(&self, id: &MeetingId) -> bool {
        let (now, keep, device) = (self.now(), self.keep_audio(), self.stamper.device());
        let due = |kept: &Meeting| meeting::erase(kept, device, now, keep);
        self.erase_where(|kept| if &kept.id == id { due(kept) } else { None }, || {})
    }

    // The audio of the meetings `which` says is to go (product rule 5), its file deleted once `let_go` returns, when
    // nothing reads it any more:
    // - a meeting marked erased, here or on the device that recorded it, loses its file;
    // - a meeting recorded here and due as the user chose is marked first: killed in between, the next call finds it
    //   marked, its audio still there, and deletes it;
    // - a copy of a meeting recorded elsewhere loses its file at 30 days without a mark, which only the recorder puts.
    // A file that cannot be deleted stays, and the next call tries again. Nothing goes before its meeting is written,
    // mark or not: the next launch would otherwise find a meeting without its audio nor the day it went. The lack of
    // a key keeps it too.
    fn erase_where(&self, which: impl Fn(&Meeting) -> Option<Erase>, let_go: impl FnOnce()) -> bool {
        if !self.has_key() {
            return false;
        }
        let due = self.kept(|kept| {
            let erase = which(kept)?;
            // Listed without its lines: one that may never have been heard is read whole, which tells.
            Some((kept.id.clone(), erase, erase == Erase::Due(Due::Heard) && kept.never_heard()))
        });
        let heard = |id: &MeetingId| self.whole(id).is_some_and(|whole| whole.is_ok_and(|whole| !whole.never_heard()));
        // Never marked without an audio to erase, or the part of one a linked device was sending: the meetings of the Kotlin
        // app never had one.
        let erasing: Vec<(MeetingId, Erase)> = due
            .into_iter()
            .filter(|(id, _, unsure)| (self.store.has_audio(id) || self.store.has_part(id)) && (!unsure || heard(id)))
            .map(|(id, erase, _)| (id, erase))
            .collect();
        if erasing.is_empty() {
            return false;
        }
        // Each one marked, none skipped once one has changed.
        let mut changed = false;
        for (id, _) in erasing.iter().filter(|(_, erase)| matches!(erase, Erase::Due(_))) {
            changed |= self.change(Change::Erased { meeting: id.clone() });
        }
        let_go();
        // Held as a change holds it: no audio is made again in between, and no file is written meanwhile.
        let behind = lock(&self.behind);
        let gone: Vec<MeetingId> = erasing.into_iter().map(|(id, _)| id).filter(|id| !behind.contains(id)).collect();
        self.store.erase_audio(&gone);
        changed
    }

    // A choice the same as before changes nothing and tells nothing. Whether the audio is now kept less long: what
    // passes the new choice is then due at once.
    pub(crate) fn choose(&self, choice: Choice) -> bool {
        let mut chosen = lock(&self.settings);
        let before = chosen.settings.keep_audio;
        let Some(keep_audio) = choice.keep_audio.filter(|keep_audio| *keep_audio != before) else { return false };
        let mut settings = chosen.settings.clone();
        settings.keep_audio = keep_audio;
        settings.marks.wrote(key::KEEP_AUDIO, &self.stamper.next(self.now()));
        self.settle(&mut chosen, settings)
    }

    // The choices as they now stand, chosen here or received: written, and told when the app shows them otherwise.
    // Whether the audio is now kept less long.
    fn settle(&self, chosen: &mut Chosen, settings: Settings) -> bool {
        let before = chosen.settings.keep_audio;
        // Held for the session all the same, and written again at the next tidy-up.
        chosen.unwritten = self.store.keep_settings(&settings).is_err();
        chosen.settings = settings;
        let keep_audio = chosen.settings.keep_audio;
        if keep_audio != before {
            self.listener.on_event(&Event::Settings { keep_audio });
        }
        keep_audio < before
    }

    // The file of the choices, if it could not be written when they were made.
    pub(crate) fn keep_settings(&self) {
        let mut chosen = lock(&self.settings);
        if chosen.unwritten {
            chosen.unwritten = self.store.keep_settings(&chosen.settings).is_err();
        }
    }

    fn keep_audio(&self) -> KeepAudio {
        lock(&self.settings).settings.keep_audio
    }

    // The file of the guard of the calls of the core (pipeline/guard.rs): it holds no word of a meeting, so it is kept
    // in clear, without a key too.
    pub(crate) fn call(&self) -> Option<Vec<u8>> {
        self.store.call()
    }

    pub(crate) fn keep_call(&self, bytes: &[u8]) -> io::Result<()> {
        self.store.keep_call(bytes)
    }

    pub(crate) fn forget_call(&self) -> io::Result<()> {
        self.store.forget_call()
    }

    // Without it nothing is recorded: no audio reaches the disk in clear.
    pub(crate) fn has_key(&self) -> bool {
        self.store.key().is_some()
    }

    // Which device this is, as the meetings it records say.
    pub(crate) fn device(&self) -> &str {
        self.stamper.device()
    }

    // A recording is dated by the clock its changes are.
    pub(crate) fn now(&self) -> UtcDateTime {
        (self.clock)()
    }

    // The disk follows the memory: the file is written when the meeting is kept, removed when it is gone. Nothing
    // is replayed, so a write that failed can never overwrite a later one.
    fn reconcile(&self, id: &MeetingId) -> io::Result<()> {
        match self.whole(id) {
            Some(meeting) => {
                self.store.write(&meeting?)?;
                lock(&self.meetings).written(id);
                Ok(())
            }
            None => {
                // Its trace first: Store::keep_trace says why. Without a key nothing is sealed, nor needs to be: only a
                // meeting sealed leaves this device (Store::sealed).
                let trace = lock(&self.meetings).traces.remove(id);
                if let Some(trace) = trace.filter(|_| self.has_key())
                    && let Err(error) = self.store.keep_trace(id, &trace)
                {
                    lock(&self.meetings).traces.insert(id.clone(), trace);
                    return Err(error);
                }
                self.store.remove(id)
            }
        }
    }

    // None when the meeting is not kept. Lines that cannot be read are an error, never no line: the file is not
    // rewritten without them.
    fn whole(&self, id: &MeetingId) -> Option<io::Result<Meeting>> {
        let (meeting, held) = lock(&self.meetings).held(id)?;
        let lines = match held {
            Some(lines) => Ok(lines),
            None => self.store.read(id).map(|file| file.transcript),
        };
        Some(lines.map(|transcript| Meeting { transcript, ..meeting }))
    }
}

fn open_audio(store: &Store, id: &MeetingId) -> Result<audio::Reader, AudioError> {
    open_sealed(store, id).map(audio::Reader::new)
}

// The audio as it is on the disk, seconds of packets: what the link lends, and what a player decodes.
fn open_sealed(store: &Store, id: &MeetingId) -> Result<audio::sealed::Reader, AudioError> {
    let key = store.key().ok_or(AudioError::Locked)?;
    let file = store.audio(id, false).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => AudioError::Absent,
        _ => AudioError::Unreadable,
    })?;
    audio::sealed::Reader::open(file, key)
}

// Then by identifier: the order of the folder is the system's, not ours.
fn latest_first(a: &Meeting, b: &Meeting) -> Ordering {
    b.started_at.cmp(&a.started_at).then_with(|| a.id.cmp(&b.id))
}

impl Meetings {
    // What to tell, and the meetings whose file must follow. None when nothing changed.
    fn apply(&mut self, change: Change, here: &Here) -> Option<(Event, Vec<MeetingId>)> {
        match change {
            Change::Edit { meeting, edit } => {
                let (at, entry) = self.find(&meeting)?;
                edit.apply(&mut entry.meeting, here).then(|| entry.told(at))
            }
            Change::Delete { meetings } => {
                let (gone, kept): (Vec<Entry>, Vec<Entry>) =
                    mem::take(&mut self.entries).into_iter().partition(|entry| meetings.contains(&entry.meeting.id));
                self.entries = kept;
                for entry in gone.iter().filter(|entry| entry.file().is_some()) {
                    let id = &entry.meeting.id;
                    self.traces.insert(id.clone(), Trace::of(&entry.meeting, here.stamp.clone()));
                    self.traced.insert(id.clone());
                }
                let put_away = meetings.into_iter().filter(|id| !self.traced.contains(id));
                self.put_away.extend(put_away.collect::<Vec<_>>());
                let files = gone.iter().filter_map(Entry::file).collect();
                let meetings: Vec<MeetingId> = gone.into_iter().map(|entry| entry.meeting.id).collect();
                (!meetings.is_empty()).then_some((Event::Removed { meetings }, files))
            }
            Change::Begin { id, started_at, offset_minutes } => {
                if self.deleted(&id) || self.find(&id).is_some() {
                    return None;
                }
                let meeting = Meeting::begun(id, started_at, Some(offset_minutes), here);
                Some(self.insert(Entry { meeting, transcript: Transcript::Unwritten(Vec::new()) }))
            }
            Change::Lasted { meeting, duration_ms } => {
                let (at, entry) = self.recorded_here(&meeting, here)?;
                entry.meeting.lasted(duration_ms, here).then(|| entry.told(at))
            }
            Change::Heard { meeting, lines, from_ms, until_ms } => {
                let (at, entry) = self.recorded_here(&meeting, here)?;
                // In memory by now, unless the meeting is a sample or its file could not be read.
                let Transcript::Unwritten(held) = &mut entry.transcript else { return None };
                entry.meeting.heard(held, lines, from_ms, until_ms, here).then(|| entry.told(at))
            }
            Change::Drafted { meeting, minutes } => {
                let (at, entry) = self.recorded_here(&meeting, here)?;
                (entry.owes_minutes() && entry.meeting.drafted(minutes, here)).then(|| entry.told(at))
            }
            Change::Rehear { meeting } => {
                let (at, entry) = self.recorded_here(&meeting, here)?;
                (entry.owes_minutes() && entry.meeting.rehear(here)).then(|| entry.told(at))
            }
            Change::Rewrite { meeting } => {
                let (at, entry) = self.find(&meeting)?;
                // A sample has no writer.
                entry.file()?;
                entry.meeting.rewrite(here).then(|| entry.told(at))
            }
            Change::Erased { meeting } => {
                let (at, entry) = self.recorded_here(&meeting, here)?;
                entry.file()?;
                // Lines that could not be read leave its minutes owed, settled by the writer once they can.
                let heard = match &entry.transcript {
                    Transcript::Unwritten(lines) => Some(lines.as_slice()),
                    Transcript::Written { .. } | Transcript::Lent(_) => None,
                };
                entry.meeting.erased(heard, here).then(|| entry.told(at))
            }
            // The session's: it reaches the meetings as one Erased each, the meeting being recorded spared.
            Change::Tidy => None,
            Change::Lend { meetings } => {
                let known = self.entries.len();
                for mut meeting in meetings {
                    // The user's own meeting wins over a sample of the same name, and a sample deleted stays so.
                    if !self.deleted(&meeting.id) && self.entries.iter().all(|entry| entry.meeting.id != meeting.id) {
                        let lines = mem::take(&mut meeting.transcript);
                        self.entries.push(Entry { meeting, transcript: Transcript::Lent(lines) });
                    }
                }
                self.sort();
                let listed = Event::Listed { meetings: self.list(), stages: BTreeMap::new() };
                (self.entries.len() > known).then_some((listed, Vec::new()))
            }
        }
    }

    fn sort(&mut self) {
        self.entries.sort_by(|a, b| latest_first(&a.meeting, &b.meeting));
    }

    fn deleted(&self, id: &MeetingId) -> bool {
        self.traced.contains(id) || self.put_away.contains(id)
    }

    // None when the meeting is gone, or its minutes, written again since, no longer hold the action.
    fn action_text(&self, meeting: &MeetingId, action: &ActionId) -> Option<String> {
        let entry = self.entries.iter().find(|entry| &entry.meeting.id == meeting)?;
        let MinutesState::Written { minutes } = &entry.meeting.minutes else { return None };
        minutes.actions.iter().find(|written| &written.id == action).map(|written| written.text.clone())
    }

    fn find(&mut self, id: &MeetingId) -> Option<(usize, &mut Entry)> {
        self.entries.iter_mut().enumerate().find(|(_, entry)| &entry.meeting.id == id)
    }

    // What the recorder, the core's writer and the erasing of the audio change only of the meetings this device recorded:
    // a stray change of another cannot write a mark that would win over the one of the device that hears it.
    fn recorded_here(&mut self, id: &MeetingId, here: &Here) -> Option<(usize, &mut Entry)> {
        self.find(id).filter(|(_, entry)| entry.hears(here.stamp.device()))
    }

    // At its place in the list.
    fn insert(&mut self, entry: Entry) -> (Event, Vec<MeetingId>) {
        let at = self.entries.partition_point(|kept| latest_first(&kept.meeting, &entry.meeting).is_lt());
        let told = entry.told(at);
        self.entries.insert(at, entry);
        told
    }

    fn list(&self) -> Vec<Meeting> {
        self.entries.iter().map(|entry| entry.meeting.clone()).collect()
    }

    // The meeting and, when they are not in its file, its lines.
    fn held(&self, id: &MeetingId) -> Option<(Meeting, Option<Vec<TranscriptLine>>)> {
        let entry = self.entries.iter().find(|entry| &entry.meeting.id == id)?;
        let lines = match &entry.transcript {
            Transcript::Written { .. } => None,
            Transcript::Unwritten(lines) | Transcript::Lent(lines) => Some(lines.clone()),
        };
        Some((entry.meeting.clone(), lines))
    }

    // The meeting whose lines, only in its file, the change would add to or settle its minutes from: heard lines
    // at the edge it reached, or an erased audio that closes a transcript still heard.
    fn reads_lines<'a>(&self, change: &'a Change, device: &str) -> Option<&'a MeetingId> {
        let (id, edge) = match change {
            Change::Heard { meeting, from_ms, .. } => (meeting, Some(*from_ms)),
            Change::Erased { meeting } => (meeting, None),
            _ => return None,
        };
        let entry = self.entries.iter().find(|entry| &entry.meeting.id == id)?;
        let heard = entry.meeting.transcribed_ms?;
        let takes =
            edge.is_none_or(|edge| edge == heard) && entry.meeting.audio_erased_at.is_none() && entry.hears(device);
        (takes && matches!(entry.transcript, Transcript::Written { .. })).then_some(id)
    }

    // The lines of its file, held until they are written again with those added.
    fn hold(&mut self, id: &MeetingId, lines: Vec<TranscriptLine>) {
        let entry = self.entries.iter_mut().find(|entry| &entry.meeting.id == id);
        if let Some(Entry { transcript: transcript @ Transcript::Written { .. }, .. }) = entry {
            *transcript = Transcript::Unwritten(lines);
        }
    }

    // Kept in a file, its audio not erased.
    fn records(&self, id: &MeetingId) -> bool {
        let entry = self.entries.iter().find(|entry| &entry.meeting.id == id);
        entry.is_some_and(|entry| entry.file().is_some() && entry.meeting.audio_erased_at.is_none())
    }

    fn erased(&self, id: &MeetingId) -> bool {
        self.entries.iter().any(|entry| &entry.meeting.id == id && entry.meeting.audio_erased_at.is_some())
    }

    // Its lines are in the file now: they leave the memory.
    fn written(&mut self, id: &MeetingId) {
        let entry = self.entries.iter_mut().find(|entry| &entry.meeting.id == id);
        if let Some(Entry { transcript: transcript @ Transcript::Unwritten(_), .. }) = entry {
            let unheard = matches!(transcript, Transcript::Unwritten(lines) if every_passage_failed(lines));
            *transcript = Transcript::Written { unheard };
        }
    }

    // The meetings whose minutes are written and whose every passage failed.
    fn unheard(&self) -> HashSet<MeetingId> {
        let written = self.entries.iter().filter(|entry| matches!(entry.meeting.minutes, MinutesState::Written { .. }));
        written.filter(|entry| entry.unheard()).map(|entry| entry.meeting.id.clone()).collect()
    }

    fn unheard_of(&self, id: &MeetingId) -> bool {
        self.entries.iter().any(|entry| &entry.meeting.id == id && entry.unheard())
    }
}

impl Entry {
    // Whether `device` is the one that changes what it heard of this meeting: `apply` refuses the rest, and so lines
    // are read only for a change that will be taken.
    fn hears(&self, device: &str) -> bool {
        self.meeting.recorded_by(device)
    }

    // Its stage is the library's to give, once the change is made (Library::stage).
    fn told(&self, at: usize) -> (Event, Vec<MeetingId>) {
        let told = Event::Changed { meeting: self.meeting.clone(), at, arrived: None, stage: Stage::Ready };
        (told, Vec::from_iter(self.file()))
    }

    // Every passage of it failed: read in its lines where they are, kept from them once they left the memory.
    fn unheard(&self) -> bool {
        match &self.transcript {
            Transcript::Written { unheard } => *unheard,
            Transcript::Unwritten(lines) | Transcript::Lent(lines) => every_passage_failed(lines),
        }
    }

    // Heard whole, kept in a file, its minutes writing: what the core's writer may settle.
    fn owes_minutes(&self) -> bool {
        let meeting = &self.meeting;
        meeting.minutes == MinutesState::Writing && meeting.transcribed_ms.is_none() && self.file().is_some()
    }

    // The file to bring up to date after a change: none for a sample.
    fn file(&self) -> Option<MeetingId> {
        match self.transcript {
            Transcript::Lent(_) => None,
            Transcript::Written { .. } | Transcript::Unwritten(_) => Some(self.meeting.id.clone()),
        }
    }
}

// What the tests of the link prepare in a folder before any session opens it.
#[cfg(test)]
pub(crate) mod testing {
    use std::path::Path;

    use crate::audio::FRAMES_PER_SECOND;
    use crate::audio::opus::Packet;
    use crate::audio::sealed::Writer;
    use crate::secret::testing::key;

    use super::*;

    // The packets of the second `second`, a track's worth of frames for each track: made up, and not two seconds alike.
    pub fn packets(second: u64, tracks: usize) -> Vec<Packet> {
        let made = |at: usize| std::array::from_fn(|byte| (second as u8) ^ (at as u8).wrapping_mul(31) ^ byte as u8);
        (0..FRAMES_PER_SECOND * tracks).map(made).collect()
    }

    // The folder of a device as it left it: its name, and its meetings written sealed under its key.
    pub fn write(folder: &Path, key_byte: u8, device: &str, meetings: &[Meeting]) {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("device"), device).unwrap();
        let store = Store::open(folder.into(), Some(key(key_byte))).unwrap();
        meetings.iter().for_each(|meeting| store.write(meeting).unwrap());
    }

    // A sealed audio of that many seconds, as a recorder leaves it: made-up packets, and no sound at all.
    pub fn record(folder: &Path, key_byte: u8, meeting: &MeetingId, seconds: u64, tracks: usize) {
        let store = Store::open(folder.into(), Some(key(key_byte))).unwrap();
        let mut writer = Writer::open(store.audio(meeting, true).unwrap(), &key(key_byte), tracks).unwrap();
        (0..seconds).for_each(|second| writer.append(&packets(second, tracks)).unwrap());
    }

    // What the folder keeps of its syncs, as its file says it.
    pub fn synced_file(folder: &Path, key_byte: u8) -> serde_json::Value {
        let store = Store::open(folder.into(), Some(key(key_byte))).unwrap();
        let store::Found::Read(synced) = store.synced().unwrap() else { panic!("the notes are read") };
        serde_json::to_value(synced).unwrap()
    }

    // In place of what the folder keeps of its syncs, as a newer app could write it.
    pub fn keep_synced_file(folder: &Path, key_byte: u8, file: serde_json::Value) {
        let store = Store::open(folder.into(), Some(key(key_byte))).unwrap();
        store.keep_synced(&serde_json::from_value(file).unwrap()).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{self, AssertUnwindSafe};
    use std::sync::mpsc;
    use std::{fs, thread};

    use serde_json::Value;
    use tempfile::TempDir;
    use time::macros::{date, utc_datetime};

    use super::*;
    use std::sync::Mutex;

    use crate::audio::testing::chord;
    use crate::meeting::stamps::{keys, mark, marks, stamp};
    use crate::meeting::testing::{heard, id, line, meeting, written};
    use crate::meeting::{
        Action, ActionDraft, ActionId, ActionSource, Edit, Extra, Marks, Minutes, MinutesDraft, MinutesState,
    };
    use crate::secret::testing::key;

    const NOW: UtcDateTime = utc_datetime!(2026-11-11 8:00);
    const LONG_BEFORE: UtcDateTime = utc_datetime!(2026-11-10 8:00);
    const V1_BY_KOTLIN: &str = include_str!("../tests/fixtures/meeting-v1.notitia");
    const V2_BY_THE_CORE: &str = include_str!("../tests/fixtures/meeting-v2.notitia");
    // One event of each kind, as the apps read them.
    const FOR_THE_APPS: &str = include_str!("../tests/fixtures/bridge/events.json");
    // What a launch tells: who is who, the list, the choices of the user, the devices linked, the conflicts noted, the
    // meetings unopened, then how the meetings are filed.
    const AT_LAUNCH: usize = 7;

    // The side of the app, in a few lines: its list is rebuilt from the events alone, and never sorted.
    #[derive(Default)]
    struct App {
        folder: PathBuf,
        events: Mutex<Vec<Event>>,
        list: Mutex<Vec<Meeting>>,
        unsaved: Mutex<Vec<MeetingId>>,
        // The file of a meeting as it stood when its change was told.
        files_when_told: Mutex<Vec<Option<Meeting>>>,
        // Whether the folder had its index each time the list was told.
        index_when_listed: Mutex<Vec<bool>>,
        // Each choice as it was told.
        kept_audio: Mutex<Vec<KeepAudio>>,
    }

    impl Listener for App {
        fn on_event(&self, event: &Event) {
            self.events.lock().unwrap().push(event.clone());
            let mut list = self.list.lock().unwrap();
            match event {
                Event::Listed { meetings, .. } => {
                    self.index_when_listed.lock().unwrap().push(self.folder.join("index").exists());
                    list.clone_from(meetings);
                }
                Event::Changed { meeting, at, .. } => {
                    self.files_when_told.lock().unwrap().push(on_disk(&self.folder, &meeting.id));
                    list.retain(|known| known.id != meeting.id);
                    list.insert(*at, meeting.clone());
                }
                Event::Removed { meetings } => list.retain(|known| !meetings.contains(&known.id)),
                Event::Unsaved { meetings } => self.unsaved.lock().unwrap().clone_from(meetings),
                Event::Settings { keep_audio } => self.kept_audio.lock().unwrap().push(*keep_audio),
                Event::Devices { .. }
                | Event::Conflicts { .. }
                | Event::Unopened { .. }
                | Event::Organisation(_)
                | Event::People(_)
                | Event::Stages { .. } => {}
            }
        }
    }

    fn on_disk(folder: &std::path::Path, id: &MeetingId) -> Option<Meeting> {
        Store::open(folder.into(), Some(key(1))).unwrap().read(id).ok()
    }

    struct Phone {
        folder: TempDir,
        app: Arc<App>,
        library: Library,
    }

    fn phone(stored: &[Meeting]) -> Phone {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path().into(), Some(key(1))).unwrap();
        stored.iter().for_each(|meeting| store.write(meeting).unwrap());
        launch(folder)
    }

    // Its meetings written long before the launch: the next launch trusts what the index kept of them.
    fn settled(stored: &[Meeting]) -> (Phone, Store) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path().into(), Some(key(1))).unwrap();
        for meeting in stored {
            store.write(meeting).unwrap();
            store.date(&meeting.id, LONG_BEFORE);
        }
        (launch(folder), store)
    }

    fn launch(folder: TempDir) -> Phone {
        launch_at(folder, NOW)
    }

    fn launch_at(folder: TempDir, now: UtcDateTime) -> Phone {
        let app = Arc::new(App { folder: folder.path().into(), ..App::default() });
        let library = Library::open_at(folder.path().into(), Some(key(1)), app.clone(), Box::new(move || now)).unwrap();
        Phone { folder, app, library }
    }

    impl Phone {
        fn list(&self) -> Vec<Meeting> {
            self.app.list.lock().unwrap().clone()
        }

        fn ids(&self) -> Vec<String> {
            self.list().into_iter().map(|meeting| meeting.id.into()).collect()
        }

        fn unsaved(&self) -> Vec<MeetingId> {
            self.app.unsaved.lock().unwrap().clone()
        }

        fn told(&self) -> usize {
            self.app.events.lock().unwrap().len()
        }

        fn file(&self, meeting: &str) -> Option<Meeting> {
            on_disk(self.folder.path(), &id(meeting))
        }

        fn path(&self, name: &str) -> PathBuf {
            self.folder.path().join(name)
        }

        fn device(&self) -> String {
            fs::read_to_string(self.path("device")).unwrap()
        }

        // A meeting from before the link, as this device holds it: its own.
        fn ours(&self, meeting: Meeting) -> Meeting {
            Meeting { recorded_on: Some(self.device()), ..meeting }
        }

        fn kept_audio(&self) -> Vec<KeepAudio> {
            self.app.kept_audio.lock().unwrap().clone()
        }

        // Whether the audio is now kept less long.
        fn choose(&self, keep_audio: KeepAudio) -> bool {
            self.library.choose(Choice { keep_audio: Some(keep_audio) })
        }

        fn settings_file(&self) -> Option<Vec<u8>> {
            fs::read(self.path("settings")).ok()
        }

        // What the file of the settings holds, read as the next launch reads it.
        fn chosen_on_disk(&self) -> Option<Settings> {
            settings::decode(&self.settings_file()?)
        }

        fn edit(&self, meeting: &str, edit: Edit) {
            self.library.apply(Change::Edit { meeting: id(meeting), edit });
        }

        fn rename(&self, meeting: &str, title: &str) {
            self.edit(meeting, Edit::Rename { title: title.into() });
        }

        fn delete(&self, meetings: &[&str]) {
            self.library.apply(Change::Delete { meetings: meetings.iter().map(|meeting| id(meeting)).collect() });
        }

        // As the recorder begins a meeting at its first sound, after the stored ones.
        fn begin(&self, meeting: &str) {
            let started_at = utc_datetime!(2026-11-11 7:00);
            self.library.apply(Change::Begin { id: id(meeting), started_at, offset_minutes: 60 });
        }

        fn lasted(&self, meeting: &str, duration_ms: u64) {
            self.library.apply(Change::Lasted { meeting: id(meeting), duration_ms });
        }

        // As the pipeline adds what it heard of a window: whether the meetings took it.
        fn heard(&self, meeting: &str, texts: &[&str], from_ms: u64, until_ms: Option<u64>) -> bool {
            let lines = texts.iter().map(|text| line(from_ms, text)).collect();
            self.library.change(Change::Heard { meeting: id(meeting), lines, from_ms, until_ms })
        }

        // The app is killed, then opened again on the same folder.
        fn relaunched(self) -> Phone {
            self.relaunched_at(NOW)
        }

        fn relaunched_at(self, now: UtcDateTime) -> Phone {
            drop(self.library);
            launch_at(self.folder, now)
        }
    }

    fn one_action() -> MinutesDraft {
        let action = ActionDraft { text: "Préparer la démo".into(), owner: None, due: None, source: None };
        MinutesDraft::Written { summary: String::new(), decisions: Vec::new(), actions: vec![action] }
    }

    fn first() -> ActionId {
        ActionId::new("0").unwrap()
    }

    fn done(meeting: &Meeting) -> Vec<bool> {
        let MinutesState::Written { minutes } = &meeting.minutes else { panic!("not written") };
        minutes.actions.iter().map(|action| action.done).collect()
    }

    #[test]
    fn the_meetings_of_the_folder_are_listed_the_latest_first_without_their_lines() {
        let earlier = Meeting { started_at: utc_datetime!(2026-11-09 9:30), ..heard("recorded-1") };
        let phone = phone(&[meeting("recorded-3"), earlier, heard("recorded-2")]);
        assert_eq!(phone.ids(), ["recorded-2", "recorded-3", "recorded-1"]);
        assert!(phone.list().iter().all(|meeting| meeting.transcript.is_empty()));
    }

    #[test]
    fn minutes_owed_are_still_owed_after_a_launch() {
        // Heard whole, its minutes not written yet: the next writer takes them, whatever stopped the app.
        let owed = Meeting { minutes: MinutesState::Writing, ..heard("recorded-1") };
        let heard_on = Meeting { id: id("recorded-2"), transcribed_ms: Some(30_000), ..owed.clone() };
        let phone = phone(&[owed.clone(), heard_on.clone()]).relaunched();
        assert_eq!(phone.list(), [owed, heard_on].map(|meeting| Meeting { transcript: vec![], ..phone.ours(meeting) }));
    }

    #[test]
    fn the_list_is_told_before_the_index_is_written() {
        let phone = phone(&[meeting("recorded-1")]);
        assert_eq!(*phone.app.index_when_listed.lock().unwrap(), [false]);
        assert!(phone.path("index").exists());
    }

    #[test]
    fn a_meeting_is_listed_from_the_index_without_its_file_being_read() {
        let killed = Meeting { minutes: MinutesState::Writing, ..heard("recorded-1") };
        let (phone, store) = settled(std::slice::from_ref(&killed));
        let listed = phone.list();
        assert_eq!(listed[0].minutes, MinutesState::Writing);
        // Blanked, with the size and the date it had: reading it would lose the meeting.
        let size = fs::metadata(phone.path("recorded-1.notitia")).unwrap().len();
        fs::write(phone.path("recorded-1.notitia"), " ".repeat(usize::try_from(size).unwrap())).unwrap();
        store.date(&killed.id, LONG_BEFORE);
        assert_eq!(phone.relaunched().list(), listed);
    }

    #[test]
    fn a_change_made_by_the_app_overrules_the_index_at_the_next_launches() {
        let (phone, store) = settled(&[heard("recorded-1")]);
        phone.rename("recorded-1", "Point produit");
        // Dated as the file the index knows, so that its size alone tells the two apart.
        store.date(&id("recorded-1"), LONG_BEFORE);
        let shown = phone.list();
        let phone = phone.relaunched();
        assert_eq!(phone.list(), shown);
        assert_eq!(phone.relaunched().list(), shown);
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("taken"), "").unwrap();
        let opened = Library::open(folder.path().join("taken").join("meetings"), None, Arc::new(App::default()));
        assert_eq!(opened.err(), Some(LibraryError::Unreadable));
    }

    #[test]
    fn a_change_is_told_before_its_file_is_written_and_keeps_its_lines() {
        let phone = phone(&[heard("recorded-1")]);
        phone.rename("recorded-1", "  Point produit  ");
        let renamed = Meeting {
            title: Some("Point produit".into()),
            modified_at: NOW,
            device: phone.device(),
            marks: marks(&[(key::TITLE, mark(stamp(NOW, 0, &phone.device()), &[]))]),
            ..phone.ours(meeting("recorded-1"))
        };
        assert_eq!(phone.list(), std::slice::from_ref(&renamed));
        assert_eq!(*phone.app.files_when_told.lock().unwrap(), [Some(heard("recorded-1"))]);
        assert_eq!(phone.file("recorded-1"), Some(Meeting { transcript: heard("recorded-1").transcript, ..renamed }));
        assert_eq!(phone.told(), AT_LAUNCH + 1);
    }

    // Before the meetings that bring a name, so that no app shows a name without its colour; a tick moves no one.
    #[test]
    fn who_is_who_is_told_before_the_meetings_that_bring_a_name_and_only_then() {
        let phone = phone(&[meeting("recorded-1")]);
        let kinds = |phone: &Phone| -> Vec<String> {
            let events = phone.app.events.lock().unwrap();
            events
                .iter()
                .map(|event| serde_json::to_value(event).unwrap()["type"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(kinds(&phone)[..2], ["people", "listed"]);
        phone.edit("recorded-1", Edit::SetDone { action: first(), done: true });
        phone.edit("recorded-1", Edit::SetOwner { action: first(), owner: Some("Zoé".into()) });
        phone.edit("recorded-1", Edit::SetDone { action: first(), done: false });
        let sample = Meeting { speakers: vec!["Lucas".into()], ..heard("sample-1") };
        phone.library.apply(Change::Lend { meetings: vec![sample] });
        assert_eq!(kinds(&phone)[AT_LAUNCH..], ["changed", "people", "changed", "changed", "people", "listed"]);
        let last = phone.app.events.lock().unwrap().iter().rev().find_map(|event| match event {
            Event::People(people) => Some(serde_json::to_value(people).unwrap()),
            _ => None,
        });
        assert_eq!(last.unwrap()["colours"], serde_json::json!({"Lucas": 1, "Zoé": 0}));
        phone.delete(&["recorded-1"]);
        assert_eq!(kinds(&phone)[AT_LAUNCH + 6..], ["removed", "people"]);
    }

    // The trash keeps the meetings: whoever is in one keeps their colour, and the faces of every other meeting stay.
    #[test]
    fn a_meeting_put_in_the_trash_changes_no_colour() {
        let named = |name: &str, meeting: &str| Meeting { speakers: vec![name.into()], ..heard(meeting) };
        let phone = phone(&[named("Zoé", "recorded-1"), named("Adam", "recorded-2")]);
        phone.library.organise(Organise::Trash { meetings: vec![id("recorded-1")] }).unwrap();
        let events = phone.app.events.lock().unwrap();
        assert!(matches!(events[AT_LAUNCH..], [Event::Organisation(_)]));
    }

    #[test]
    fn a_change_that_changes_nothing_tells_and_writes_nothing() {
        let phone = phone(&[meeting("recorded-1")]);
        let written = fs::metadata(phone.path("recorded-1.notitia")).unwrap().modified().unwrap();
        phone.rename("recorded-1", "   ");
        phone.rename("recorded-7", "Point produit");
        phone.edit("recorded-1", Edit::SetDone { action: first(), done: false });
        phone.delete(&["recorded-7"]);
        phone.library.apply(Change::Lend { meetings: vec![heard("recorded-1")] });
        assert_eq!(phone.told(), AT_LAUNCH);
        assert_eq!(fs::metadata(phone.path("recorded-1.notitia")).unwrap().modified().unwrap(), written);
    }

    #[test]
    fn the_whole_meeting_is_read_with_its_lines() {
        let phone = phone(&[heard("recorded-1")]);
        assert_eq!(phone.library.meeting(&id("recorded-1")), Ok(phone.ours(heard("recorded-1"))));
        assert_eq!(phone.library.meeting(&id("recorded-7")), Err(LibraryError::NotFound));
        fs::write(phone.path("recorded-1.notitia"), "{\"version\":").unwrap();
        assert_eq!(phone.library.meeting(&id("recorded-1")), Err(LibraryError::Unreadable));
    }

    #[test]
    fn a_meeting_is_kept_as_it_is_recorded_and_heard_and_its_title_is_not_taken_back() {
        let phone = phone(&[meeting("recorded-1")]);
        phone.begin("recorded-9");
        assert!(phone.heard("recorded-9", &["Bonjour à tous."], 0, Some(30_000)));
        assert_eq!(phone.ids(), ["recorded-9", "recorded-1"]);
        assert_eq!(phone.file("recorded-9").unwrap().transcript.len(), 1);
        phone.rename("recorded-9", "Point produit");
        assert!(phone.heard("recorded-9", &["Je prépare la démo."], 30_000, None));
        assert!(drafted(&phone, "recorded-9", one_action()));
        let recorded = phone.file("recorded-9").unwrap();
        assert_eq!((recorded.title.as_deref(), recorded.transcript.len()), (Some("Point produit"), 2));
        assert_eq!((recorded.device.clone(), done(&recorded)), (phone.device(), vec![false]));
        let shown = phone.list();
        assert_eq!(phone.relaunched().list(), shown);
    }

    #[test]
    fn a_change_tells_the_place_of_its_meeting_in_the_list() {
        let earlier = Meeting { started_at: utc_datetime!(2026-11-09 9:30), ..meeting("recorded-1") };
        let phone = phone(&[earlier, meeting("recorded-3")]);
        // Begun when recorded-3 was: the identifier then decides.
        let started_at = meeting("recorded-3").started_at;
        phone.library.apply(Change::Begin { id: id("recorded-5"), started_at, offset_minutes: 60 });
        phone.rename("recorded-1", "Point produit");
        let place = |event: &Event| if let Event::Changed { at, .. } = event { Some(*at) } else { None };
        assert_eq!(phone.app.events.lock().unwrap().iter().filter_map(place).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(phone.ids(), ["recorded-3", "recorded-5", "recorded-1"]);
    }

    #[test]
    fn a_meeting_deleted_while_it_is_heard_does_not_come_back() {
        let phone = phone(&[]);
        phone.begin("recorded-9");
        assert!(phone.heard("recorded-9", &["Bonjour à tous."], 0, Some(30_000)));
        phone.delete(&["recorded-9"]);
        assert!(!phone.heard("recorded-9", &["Je prépare la démo."], 30_000, None));
        assert!(!drafted(&phone, "recorded-9", one_action()));
        assert!(!phone.library.change(Change::Rehear { meeting: id("recorded-9") }));
        phone.begin("recorded-9");
        assert_eq!(phone.list(), []);
        assert_eq!(phone.relaunched().list(), []);
    }

    #[test]
    fn a_meeting_begun_by_the_recorder_is_written_at_once_and_lasts_as_told() {
        let phone = phone(&[meeting("recorded-1")]);
        phone.begin("recorded-9");
        let begun = Meeting {
            started_at: utc_datetime!(2026-11-11 7:00),
            offset_minutes: Some(60),
            duration_ms: 0,
            transcribed_ms: Some(0),
            modified_at: NOW,
            device: phone.device(),
            recorded_on: Some(phone.device()),
            marks: marks(&[(key::RECORDING, mark(stamp(NOW, 0, &phone.device()), &[]))]),
            minutes: MinutesState::Writing,
            ..meeting("recorded-9")
        };
        assert_eq!((phone.list()[0].clone(), phone.file("recorded-9")), (begun.clone(), Some(begun)));
        phone.lasted("recorded-9", 10_000);
        let told = phone.told();
        phone.lasted("recorded-9", 10_000);
        phone.lasted("recorded-7", 10_000);
        phone.begin("recorded-9");
        assert_eq!(phone.told(), told);
        assert_eq!(phone.file("recorded-9").unwrap().duration_ms, 10_000);
        assert_eq!(phone.ids(), ["recorded-9", "recorded-1"]);
    }

    #[test]
    fn what_the_recording_device_writes_is_marked_and_the_minutes_only_when_they_change() {
        let phone = phone(&[]);
        let at = |count| mark(stamp(NOW, count, &phone.device()), &[]);
        phone.begin("recorded-9");
        phone.lasted("recorded-9", 30_000);
        // Heard whole, something said: its minutes stay owed as they were, so they are not marked.
        assert!(phone.heard("recorded-9", &["Bonjour à tous."], 0, None));
        assert_eq!(phone.list()[0].marks, marks(&[(key::RECORDING, at(2))]));
        assert!(drafted(&phone, "recorded-9", one_action()));
        phone.rename("recorded-9", "Point produit");
        let written = marks(&[(key::MINUTES, at(3)), (key::RECORDING, at(2)), (key::TITLE, at(4))]);
        assert_eq!(phone.list()[0].marks, written);
        assert_eq!(phone.relaunched().file("recorded-9").unwrap().marks, written);
    }

    #[test]
    fn the_clock_never_goes_back_from_one_launch_to_the_next() {
        let phone = phone(&[meeting("recorded-1"), meeting("recorded-2")]);
        let device = phone.device();
        let title = |count| marks(&[(key::TITLE, mark(stamp(NOW, count, &device), &[]))]);
        assert!(phone.choose(KeepAudio::Day));
        // An hour set back: the clock goes on from the choice kept in its file, then from the title.
        let earlier = NOW - time::Duration::HOUR;
        let phone = phone.relaunched_at(earlier);
        phone.rename("recorded-1", "Point produit");
        let phone = phone.relaunched_at(earlier);
        phone.rename("recorded-2", "Revue de sprint");
        assert_eq!(
            (phone.file("recorded-1").unwrap().marks, phone.file("recorded-2").unwrap().marks),
            (title(1), title(2))
        );
        // The hour shown to the app stays the hour of the device.
        assert_eq!(phone.file("recorded-2").unwrap().modified_at, earlier);
    }

    #[test]
    fn a_write_beats_a_value_marked_far_ahead_by_another_device_without_taking_the_clock_there() {
        let from_2099 = stamp(utc_datetime!(2099-01-01 0:00), 4, "computer-1");
        let titled = Meeting {
            title: Some("Revue".into()),
            marks: marks(&[(key::TITLE, mark(from_2099.clone(), &[]))]),
            ..meeting("recorded-1")
        };
        let phone = phone(&[titled, meeting("recorded-2")]);
        let device = phone.device();
        phone.rename("recorded-1", "Point produit");
        phone.rename("recorded-2", "Revue de sprint");
        let after = stamp(utc_datetime!(2099-01-01 0:00), 5, &device);
        let renamed = phone.file("recorded-1").unwrap();
        assert_eq!(renamed.marks, marks(&[(key::TITLE, mark(after, &[from_2099]))]));
        // A day ahead at most, from the file of 2099.
        let tomorrow = stamp(NOW + time::Duration::DAY, 2, &device);
        assert_eq!(phone.file("recorded-2").unwrap().marks, marks(&[(key::TITLE, mark(tomorrow, &[]))]));
    }

    #[test]
    fn minutes_owed_of_a_meeting_never_heard_are_heard_from_its_start_first() {
        // Left by an app before the core's: its minutes owed, or asked again, and not a line.
        let unheard = |name: &str, minutes| Meeting { minutes, ..meeting(name) };
        let phone = phone(&[
            unheard("recorded-1", MinutesState::Writing),
            unheard("recorded-2", MinutesState::Failed),
            Meeting { transcribed_ms: Some(30_000), ..unheard("recorded-3", MinutesState::Writing) },
            meeting("recorded-4"),
        ]);
        let sample = Meeting { minutes: MinutesState::Writing, ..meeting("sample-1") };
        phone.library.apply(Change::Lend { meetings: vec![sample] });
        let rehear = |meeting: &str| phone.library.change(Change::Rehear { meeting: id(meeting) });
        let told = phone.told();
        for meeting in ["recorded-2", "recorded-3", "recorded-4", "sample-1", "recorded-7"] {
            assert!(!rehear(meeting), "{meeting}");
        }
        assert_eq!(phone.told(), told);
        assert!(rehear("recorded-1"));
        let owed = phone.file("recorded-1").unwrap();
        assert_eq!(
            (owed.transcribed_ms, owed.minutes.clone(), owed.modified_at),
            (Some(0), MinutesState::Writing, NOW)
        );
        assert_eq!(keys(&owed.marks), [key::RECORDING]);
        assert_eq!(phone.list().iter().find(|kept| kept.id == id("recorded-1")), Some(&owed));
        // Heard from its start now: a late one changes nothing.
        assert!(!rehear("recorded-1"));
        assert!(phone.heard("recorded-1", &["Bonjour à tous."], 0, None));
        assert!(drafted(&phone, "recorded-1", one_action()));
    }

    #[test]
    fn heard_lines_are_added_after_those_of_the_file_from_the_edge_reached() {
        // Written by an app that held the meeting, its lines only in the file.
        let stored = Meeting { transcribed_ms: Some(0), minutes: MinutesState::Writing, ..heard("recorded-1") };
        let phone = phone(&[stored]);
        assert!(phone.heard("recorded-1", &["Je prépare la démo."], 0, Some(30_000)));
        let kept = phone.file("recorded-1").unwrap();
        assert_eq!(kept.transcript, [line(0, "Bonjour à tous."), line(0, "Je prépare la démo.")]);
        assert_eq!((kept.transcribed_ms, kept.modified_at), (Some(30_000), NOW));
        assert_eq!(phone.list()[0].transcribed_ms, Some(30_000));
        // The same window again, or one from another edge, is not added.
        let told = phone.told();
        assert!(!phone.heard("recorded-1", &["Je prépare la démo."], 0, Some(30_000)));
        assert!(!phone.heard("recorded-1", &["Plus tard."], 45_000, Some(61_000)));
        assert_eq!((phone.told(), phone.file("recorded-1")), (told, Some(kept)));
        let phone = phone.relaunched();
        assert!(phone.heard("recorded-1", &["Et la suite."], 30_000, None));
        let whole = phone.file("recorded-1").unwrap();
        assert_eq!(whole.transcript.len(), 3);
        // Whole, its minutes owed to the next writer.
        assert_eq!((whole.transcribed_ms, whole.minutes), (None, MinutesState::Writing));
        assert!(!phone.heard("recorded-1", &["Encore."], 30_000, None));
    }

    #[test]
    fn a_transcript_where_nothing_was_said_ends_with_empty_minutes() {
        let phone = phone(&[]);
        phone.begin("recorded-9");
        assert!(phone.library.change(Change::Heard {
            meeting: id("recorded-9"),
            lines: vec![TranscriptLine { at_ms: 0, text: None, speaker: None, extra: Extra::new() }],
            from_ms: 0,
            until_ms: None,
        }));
        let empty = Minutes { summary: String::new(), decisions: vec![], actions: vec![], extra: Extra::new() };
        assert_eq!(phone.file("recorded-9").unwrap().minutes, MinutesState::Written { minutes: empty });
    }

    fn drafted(phone: &Phone, meeting: &str, minutes: MinutesDraft) -> bool {
        phone.library.change(Change::Drafted { meeting: id(meeting), minutes })
    }

    #[test]
    fn minutes_drafted_settle_only_minutes_still_owed() {
        let owed = Meeting { minutes: MinutesState::Writing, ..heard("recorded-1") };
        let failed = Meeting { id: id("recorded-2"), minutes: MinutesState::Failed, ..owed.clone() };
        let heard_on = Meeting { id: id("recorded-3"), transcribed_ms: Some(30_000), ..owed.clone() };
        let phone = phone(&[owed, failed, heard_on, meeting("recorded-4")]);
        phone
            .library
            .apply(Change::Lend { meetings: vec![Meeting { minutes: MinutesState::Writing, ..heard("sample-1") }] });
        let told = phone.told();
        for meeting in ["recorded-2", "recorded-3", "recorded-4", "sample-1", "recorded-7"] {
            assert!(!drafted(&phone, meeting, one_action()), "{meeting}");
        }
        assert!(!drafted(&phone, "recorded-1", MinutesDraft::Writing));
        assert_eq!(phone.told(), told);
        assert!(drafted(&phone, "recorded-1", one_action()));
        let written = phone.file("recorded-1").unwrap();
        assert_eq!((written.modified_at, written.transcript.len()), (NOW, 1));
        assert_eq!(done(&written), [false]);
        // Once settled, a late draft takes nothing back.
        assert!(!drafted(&phone, "recorded-1", MinutesDraft::Failed));
    }

    #[test]
    fn minutes_that_ended_unwritten_are_owed_again_when_asked() {
        let ended = |name: &str, minutes| Meeting { id: id(name), minutes, ..heard("recorded-1") };
        let phone = phone(&[
            ended("recorded-1", MinutesState::Failed),
            ended("recorded-2", MinutesState::Unavailable),
            ended("recorded-3", MinutesState::Writing),
            meeting("recorded-4"),
            Meeting { transcribed_ms: Some(0), ..ended("recorded-5", MinutesState::Failed) },
        ]);
        phone
            .library
            .apply(Change::Lend { meetings: vec![Meeting { minutes: MinutesState::Failed, ..heard("sample-1") }] });
        let rewrite = |meeting: &str| phone.library.change(Change::Rewrite { meeting: id(meeting) });
        for meeting in ["recorded-3", "recorded-4", "recorded-5", "sample-1", "recorded-7"] {
            assert!(!rewrite(meeting), "{meeting}");
        }
        assert!(rewrite("recorded-1") && rewrite("recorded-2"));
        for meeting in ["recorded-1", "recorded-2"] {
            let owed = phone.file(meeting).unwrap();
            assert_eq!((owed.minutes, owed.modified_at, owed.transcript.len()), (MinutesState::Writing, NOW, 1));
            assert_eq!(keys(&owed.marks), [key::MINUTES]);
        }
    }

    #[test]
    fn heard_lines_stay_in_memory_until_their_file_is_written() {
        let phone = phone(&[]);
        phone.begin("recorded-9");
        fs::create_dir(phone.path("recorded-9.notitia.tmp")).unwrap();
        assert!(phone.heard("recorded-9", &["Bonjour à tous."], 0, Some(20_000)));
        assert!(phone.heard("recorded-9", &["Je prépare la démo."], 20_000, Some(40_000)));
        // Held in memory, a window already added is refused all the same.
        assert!(!phone.heard("recorded-9", &["Je prépare la démo."], 20_000, Some(40_000)));
        assert_eq!(phone.unsaved(), [id("recorded-9")]);
        assert_eq!(phone.library.meeting(&id("recorded-9")).unwrap().transcript.len(), 2);
        fs::remove_dir(phone.path("recorded-9.notitia.tmp")).unwrap();
        phone.lasted("recorded-9", 40_000);
        assert_eq!(phone.unsaved(), []);
        assert_eq!(phone.file("recorded-9"), phone.library.meeting(&id("recorded-9")).ok());
    }

    #[test]
    fn the_end_of_a_transcript_keeps_minutes_already_written() {
        let phone = phone(&[Meeting { transcribed_ms: Some(0), ..heard("recorded-1") }]);
        assert!(phone.heard("recorded-1", &[], 0, None));
        assert_eq!(phone.file("recorded-1").unwrap().minutes, heard("recorded-1").minutes);
    }

    #[test]
    fn heard_lines_never_reach_a_meeting_heard_whole_a_sample_or_a_deleted_one() {
        let phone = phone(&[heard("recorded-9")]);
        let sample = Meeting { transcribed_ms: Some(0), ..heard("sample-1") };
        phone.library.apply(Change::Lend { meetings: vec![sample] });
        phone.begin("recorded-8");
        phone.delete(&["recorded-8"]);
        for meeting in ["recorded-9", "sample-1", "recorded-8", "recorded-7"] {
            assert!(!phone.heard(meeting, &["Je prépare la démo."], 0, Some(30_000)), "{meeting}");
        }
        assert_eq!(phone.library.meeting(&id("recorded-9")).unwrap().transcript, [line(0, "Bonjour à tous.")]);
        assert_eq!(phone.library.meeting(&id("sample-1")).unwrap().transcript, heard("sample-1").transcript);
        assert_eq!((phone.file("recorded-8"), phone.file("sample-1")), (None, None));
        // What the pipeline is given to hear: neither a sample nor a meeting heard whole.
        let heard = |meeting: &Meeting| meeting.transcribed_ms.map(|_| meeting.id.clone());
        assert_eq!(phone.library.kept(heard), []);
        assert_eq!(phone.library.kept(|meeting| Some(meeting.id.clone())), [id("recorded-9")]);
    }

    #[test]
    fn heard_lines_are_not_added_to_a_file_that_cannot_be_read() {
        let phone = phone(&[Meeting { transcribed_ms: Some(0), ..heard("recorded-1") }]);
        fs::write(phone.path("recorded-1.notitia"), "{\"version\":").unwrap();
        assert!(!phone.heard("recorded-1", &["Je prépare la démo."], 0, Some(30_000)));
        assert_eq!(phone.list()[0].transcribed_ms, Some(0));
        assert_eq!(fs::read_to_string(phone.path("recorded-1.notitia")).unwrap(), "{\"version\":");
    }

    #[test]
    fn a_recording_cut_by_a_crash_lasts_as_long_as_its_audio_and_is_heard_on() {
        let phone = phone(&[meeting("recorded-1")]);
        phone.begin("recorded-9");
        let mut writer = phone.library.record(&id("recorded-9"), 1).unwrap();
        chord(130).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
        // Killed: the last 30 frames were only in memory.
        drop(writer);
        let phone = phone.relaunched();
        let kept = phone.file("recorded-9").unwrap();
        let expected = (2_000, Some(0), MinutesState::Writing);
        assert_eq!((kept.duration_ms, kept.transcribed_ms, kept.minutes.clone()), expected);
        assert_eq!(phone.list()[0], kept);
        assert_eq!(phone.list()[1], phone.ours(meeting("recorded-1")));
    }

    #[test]
    fn a_launch_opens_only_the_audio_whose_size_tells_another_length() {
        let phone = phone(&[]);
        for (meeting, says_ms) in [("recorded-1", 1_500), ("recorded-2", 900)] {
            phone.begin(meeting);
            phone.lasted(meeting, says_ms);
            // 1.4 s: two seconds, the last one short.
            let mut writer = phone.library.record(&id(meeting), 1).unwrap();
            chord(70).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
            writer.finish().unwrap();
        }
        let phone = phone.relaunched();
        let lasted = |meeting: &str| phone.file(meeting).unwrap().duration_ms;
        // Two seconds as its length says: not opened, though a reader would tell 1.4 s. One second says another.
        assert_eq!((lasted("recorded-1"), lasted("recorded-2")), (1_500, 1_400));
    }

    #[test]
    fn the_seconds_of_an_audio_are_told_by_its_size_alone() {
        let phone = phone(&[]);
        let seconds = |meeting: &str| {
            audio::seconds(Store::open(phone.folder.path().into(), None).unwrap().audio(&id(meeting), false).unwrap())
        };
        for (meeting, frames, held) in
            [("recorded-1", 0, 0), ("recorded-2", 50, 1), ("recorded-3", 51, 2), ("recorded-4", 130, 3)]
        {
            phone.begin(meeting);
            let mut writer = phone.library.record(&id(meeting), 1).unwrap();
            chord(frames).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
            writer.finish().unwrap();
            assert_eq!(seconds(meeting), Ok(held), "{meeting}");
        }
        // A header no version made, or no header at all.
        let path = phone.path("recorded-4.audio");
        let sealed = fs::read(&path).unwrap();
        fs::write(&path, [b"XTTAUDIO".as_slice(), &sealed[8..]].concat()).unwrap();
        assert_eq!(seconds("recorded-4"), Err(AudioError::Unsupported));
        fs::write(&path, &sealed[..20]).unwrap();
        assert_eq!(seconds("recorded-4"), Err(AudioError::Absent));
    }

    #[test]
    fn the_audio_of_a_meeting_is_written_beside_it_and_heard_again() {
        let phone = phone(&[meeting("recorded-1")]);
        let mut writer = phone.library.record(&id("recorded-1"), 1).unwrap();
        chord(70).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
        writer.finish().unwrap();
        assert!(phone.path("recorded-1.audio").exists());
        let mut reader = phone.library.audio(&id("recorded-1")).unwrap();
        assert_eq!((reader.duration_ms(), reader.read(0, 1_400).unwrap()[0].len()), (1_400, 22_400));
        // The next launch keeps it, and deleting the meeting does not.
        drop(reader);
        let phone = phone.relaunched();
        assert_eq!(phone.library.audio(&id("recorded-1")).unwrap().duration_ms(), 1_400);
        phone.delete(&["recorded-1"]);
        assert!(!phone.path("recorded-1.audio").exists());
        assert_eq!(phone.library.audio(&id("recorded-1")).err(), Some(AudioError::Absent));
    }

    #[test]
    fn only_a_meeting_that_has_a_file_gets_an_audio() {
        let phone = phone(&[meeting("recorded-1")]);
        phone.library.apply(Change::Lend { meetings: vec![meeting("sample-1")] });
        phone.delete(&["recorded-1"]);
        for without in ["sample-1", "recorded-1", "recorded-9"] {
            assert_eq!(phone.library.record(&id(without), 1).err(), Some(AudioError::Absent));
            assert_eq!(phone.library.audio(&id(without)).err(), Some(AudioError::Absent));
            assert!(!phone.path(&format!("{without}.audio")).exists());
        }
    }

    #[test]
    fn without_the_key_of_the_app_no_audio_is_written_nor_read() {
        let phone = phone(&[meeting("recorded-1")]);
        phone.library.record(&id("recorded-1"), 1).unwrap().finish().unwrap();
        let sealed = fs::read(phone.path("recorded-1.audio")).unwrap();
        // Opened again without its key, as an app whose vault does not answer.
        let Phone { folder, library, .. } = phone;
        drop(library);
        let app = Arc::new(App::default());
        let keyless = Library::open_at(folder.path().into(), None, app, Box::new(|| NOW)).unwrap();
        assert_eq!(keyless.record(&id("recorded-1"), 1).err(), Some(AudioError::Locked));
        assert_eq!(keyless.audio(&id("recorded-1")).err(), Some(AudioError::Locked));
        assert_eq!(fs::read(folder.path().join("recorded-1.audio")).unwrap(), sealed);
    }

    fn open_again(folder: &std::path::Path) -> Result<Library, LibraryError> {
        Library::open_at(folder.into(), Some(key(1)), Arc::new(App::default()), Box::new(|| NOW))
    }

    #[test]
    fn a_folder_kept_by_a_session_is_refused_to_another_until_it_closes() {
        let phone = phone(&[meeting("recorded-1")]);
        // A write of the first session under way: the second must neither delete it nor write anything.
        fs::write(phone.path("recorded-1.notitia.tmp"), "half a meeting").unwrap();
        fs::remove_file(phone.path("device")).unwrap();
        assert_eq!(open_again(phone.folder.path()).err(), Some(LibraryError::Busy));
        assert!(phone.path("recorded-1.notitia.tmp").exists());
        assert!(!phone.path("device").exists());
        let Phone { folder, library, .. } = phone;
        drop(library);
        assert_eq!(
            open_again(folder.path()).unwrap().meeting(&id("recorded-1")).map(|kept| kept.id),
            Ok(id("recorded-1"))
        );
    }

    // Killed when dropped, even by a failed assertion: never left parked behind the tests.
    struct Other(std::process::Child);

    impl Drop for Other {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    // Asked every 10 ms, for 30 s at most.
    fn soon(test: impl Fn() -> bool) -> bool {
        for _ in 0..3_000 {
            if test() {
                return true;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    // The test binary run again, as another app on the same folder: it keeps the folder until it is killed, with no
    // chance to let it go, as a crash would.
    #[test]
    #[expect(clippy::disallowed_types, reason = "the other app is another process")]
    fn a_folder_kept_by_another_process_is_refused_until_that_process_dies() {
        const AS_THE_OTHER: &str = "NOTITIA_KEEP_FOLDER";
        if let Some(folder) = std::env::var_os(AS_THE_OTHER) {
            let folder = PathBuf::from(folder);
            let _library = open_again(&folder).unwrap();
            fs::write(folder.join("kept"), "").unwrap();
            loop {
                thread::park();
            }
        }
        let folder = tempfile::tempdir().unwrap();
        let other = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "library::tests::a_folder_kept_by_another_process_is_refused_until_that_process_dies"])
            .args(["--test-threads", "1", "--nocapture"])
            .env(AS_THE_OTHER, folder.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let other = Other(other);
        assert!(soon(|| folder.path().join("kept").exists()), "the other process never opened the folder");
        assert_eq!(open_again(folder.path()).err(), Some(LibraryError::Busy));
        drop(other);
        // Windows lets the locks of a dead process go a moment after it ends, not always by the time it is waited for.
        assert!(soon(|| open_again(folder.path()).is_ok()), "the lock of a dead process is never let go");
    }

    #[test]
    fn deleted_meetings_leave_the_list_and_the_disk_together() {
        let phone = phone(&[meeting("recorded-1"), meeting("recorded-2"), meeting("recorded-3")]);
        phone.library.apply(Change::Lend { meetings: vec![meeting("sample-1")] });
        phone.delete(&["recorded-1", "recorded-3", "sample-1"]);
        assert_eq!(phone.ids(), ["recorded-2"]);
        let removed = Event::Removed { meetings: vec![id("recorded-1"), id("recorded-3"), id("sample-1")] };
        assert_eq!(phone.app.events.lock().unwrap().last(), Some(&removed));
        assert_eq!(phone.unsaved(), []);
        // A sample leaves no trace: it is deleted for the session alone, and comes back with the next one.
        let mut left: Vec<String> = fs::read_dir(phone.folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.retain(|name| name.ends_with(".deleted"));
        left.sort();
        assert_eq!(left, ["recorded-1.deleted", "recorded-3.deleted"]);
        phone.library.apply(Change::Lend { meetings: vec![meeting("sample-1")] });
        assert_eq!(phone.ids(), ["recorded-2"]);
        let phone = phone.relaunched();
        assert_eq!(phone.ids(), ["recorded-2"]);
        phone.library.apply(Change::Lend { meetings: vec![meeting("sample-1"), meeting("recorded-1")] });
        assert_eq!(phone.ids(), ["recorded-2", "sample-1"]);
    }

    #[test]
    fn a_deletion_leaves_a_sealed_trace_and_its_meeting_never_comes_back() {
        let phone = phone(&[heard("recorded-1"), meeting("recorded-2")]);
        phone.rename("recorded-1", "Revue de sprint");
        let renamed = phone.library.meeting(&id("recorded-1")).unwrap();
        phone.delete(&["recorded-1"]);
        let trace = fs::read(phone.path("recorded-1.deleted")).unwrap();
        assert!(trace.starts_with(b"NTTDELE1") && !trace.windows(6).any(|window| window == b"Revue "));
        assert_eq!((phone.file("recorded-1"), phone.unsaved()), (None, vec![]));
        let phone = phone.relaunched();
        phone.begin("recorded-1");
        phone.library.apply(Change::Lend { meetings: vec![meeting("recorded-1")] });
        assert_eq!(phone.ids(), ["recorded-2"]);
        // What it holds is what the phone had of the meeting: the copy deleted, sent late, tells nothing.
        let mut kept = Store::open(phone.folder.path().into(), Some(key(1))).unwrap().trace(&id("recorded-1")).unwrap();
        assert_eq!(kept.took(&renamed), []);
    }

    #[test]
    fn a_trace_that_cannot_be_written_keeps_the_file_of_its_meeting_and_is_told() {
        let phone = phone(&[meeting("recorded-1"), meeting("recorded-2")]);
        fs::create_dir(phone.path("recorded-1.deleted.tmp")).unwrap();
        phone.delete(&["recorded-1"]);
        assert_eq!((phone.ids(), phone.unsaved()), (vec!["recorded-2".to_owned()], vec![id("recorded-1")]));
        assert!(phone.file("recorded-1").is_some(), "never gone without its trace");
        fs::remove_dir(phone.path("recorded-1.deleted.tmp")).unwrap();
        phone.rename("recorded-2", "Point produit");
        assert_eq!(phone.unsaved(), []);
        assert!(phone.path("recorded-1.deleted").exists() && phone.file("recorded-1").is_none());
    }

    #[test]
    fn a_lent_meeting_is_changed_like_the_others_and_never_written() {
        let phone = phone(&[meeting("recorded-1")]);
        let named = Meeting { title: Some("Exemple".into()), ..meeting("recorded-1") };
        let sample = Meeting { started_at: utc_datetime!(2026-11-11 7:00), ..heard("sample-1") };
        phone.library.apply(Change::Lend { meetings: vec![sample.clone(), named] });
        assert_eq!(
            phone.list(),
            [Meeting { transcript: Vec::new(), ..sample.clone() }, phone.ours(meeting("recorded-1"))]
        );
        phone.edit("sample-1", Edit::SetDone { action: first(), done: true });
        let changed = phone.library.meeting(&id("sample-1")).unwrap();
        assert_eq!((done(&changed), changed.transcript), (vec![true], sample.transcript));
        assert_eq!((phone.file("sample-1"), phone.unsaved()), (None, vec![]));
        assert_eq!(phone.relaunched().ids(), ["recorded-1"]);
    }

    #[test]
    fn a_write_that_fails_is_told_and_done_again_with_the_next_change() {
        let phone = phone(&[heard("recorded-1"), meeting("recorded-2")]);
        // A folder where the draft goes: the disk refuses the write, whoever runs the tests.
        fs::create_dir(phone.path("recorded-1.notitia.tmp")).unwrap();
        phone.rename("recorded-1", "Point produit");
        assert_eq!(phone.list()[0].title.as_deref(), Some("Point produit"));
        assert_eq!(phone.unsaved(), [id("recorded-1")]);
        assert_eq!(phone.file("recorded-1"), Some(heard("recorded-1")));
        fs::remove_dir(phone.path("recorded-1.notitia.tmp")).unwrap();
        phone.edit("recorded-2", Edit::SetDone { action: first(), done: true });
        assert_eq!(phone.unsaved(), []);
        let written = phone.file("recorded-1").unwrap();
        assert_eq!(
            (written.title.as_deref(), written.transcript),
            (Some("Point produit"), heard("recorded-1").transcript)
        );
    }

    #[test]
    fn a_recording_that_cannot_be_written_keeps_its_lines_until_it_is() {
        let phone = phone(&[]);
        fs::create_dir(phone.path("recorded-9.notitia.tmp")).unwrap();
        phone.begin("recorded-9");
        assert!(phone.heard("recorded-9", &["Bonjour à tous."], 0, Some(30_000)));
        assert_eq!(phone.unsaved(), [id("recorded-9")]);
        assert_eq!(phone.library.meeting(&id("recorded-9")).unwrap().transcript, [line(0, "Bonjour à tous.")]);
        fs::remove_dir(phone.path("recorded-9.notitia.tmp")).unwrap();
        phone.rename("recorded-9", "Point produit");
        assert_eq!(phone.unsaved(), []);
        assert_eq!(phone.file("recorded-9"), phone.library.meeting(&id("recorded-9")).ok());
        assert_eq!(phone.file("recorded-9").unwrap().transcript.len(), 1);
    }

    // Begun 30 days before the launch to the minute: the audio of `aged` has been kept as long as the rule says.
    const AGED: UtcDateTime = utc_datetime!(2026-10-12 8:00);

    fn aged(name: &str) -> Meeting {
        Meeting { started_at: AGED, ..heard(name) }
    }

    fn with_audio(phone: &Phone, meeting: &str) {
        let mut writer = phone.library.record(&id(meeting), 1).unwrap();
        chord(70).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
        writer.finish().unwrap();
    }

    fn has_audio(phone: &Phone, meeting: &str) -> bool {
        phone.path(&format!("{meeting}.audio")).exists()
    }

    fn tidy(phone: &Phone, spared: Option<&str>) -> bool {
        phone.library.erase_audio(spared.map(id).as_ref(), || {})
    }

    #[test]
    fn the_audio_kept_30_days_is_erased_and_the_rest_of_the_meeting_stays() {
        let titled = Meeting { title: Some("Point produit".into()), ..aged("recorded-1") };
        let younger = Meeting { started_at: AGED + time::Duration::minutes(1), ..heard("recorded-2") };
        let phone = phone(&[titled.clone(), younger, aged("recorded-3")]);
        ["recorded-1", "recorded-2"].iter().for_each(|meeting| with_audio(&phone, meeting));
        let told = phone.told();
        assert!(tidy(&phone, None));
        assert!(!has_audio(&phone, "recorded-1") && has_audio(&phone, "recorded-2"));
        let erased =
            Meeting { audio_erased_at: Some(NOW), modified_at: NOW, device: phone.device(), ..phone.ours(titled) };
        assert_eq!(phone.file("recorded-1"), Some(erased.clone()));
        let shown = phone.list().into_iter().find(|meeting| meeting.id == erased.id);
        assert_eq!(shown, Some(Meeting { transcript: Vec::new(), ..erased }));
        // The meeting begun a minute later keeps its audio; one that never had any is not said to have lost it.
        assert_eq!(phone.file("recorded-2").unwrap().audio_erased_at, None);
        assert_eq!(phone.file("recorded-3"), Some(aged("recorded-3")));
        assert_eq!(phone.told(), told + 1);
        // Done once: the next tidy-up has nothing left to erase.
        assert!(!tidy(&phone, None));
        assert_eq!(phone.told(), told + 1);
        assert_eq!(phone.relaunched().file("recorded-1").unwrap().audio_erased_at, Some(NOW));
    }

    #[test]
    fn neither_the_meeting_being_recorded_nor_a_sample_loses_its_audio() {
        let phone = phone(&[aged("recorded-1")]);
        with_audio(&phone, "recorded-1");
        phone.library.apply(Change::Lend { meetings: vec![aged("sample-1")] });
        assert!(!tidy(&phone, Some("recorded-1")));
        assert!(has_audio(&phone, "recorded-1"));
        assert_eq!(phone.library.meeting(&id("sample-1")).unwrap().audio_erased_at, None);
    }

    fn elsewhere(name: &str) -> Meeting {
        Meeting { recorded_on: Some("computer-1".into()), ..heard(name) }
    }

    // Product rule 5: the choice of the user is the recorder's, and no copy outlives 30 days.
    #[test]
    fn the_copy_of_an_audio_goes_at_30_days_without_marking_its_meeting_and_not_before() {
        let younger = Meeting { started_at: AGED + time::Duration::minutes(1), ..elsewhere("recorded-2") };
        let phone = phone(&[Meeting { started_at: AGED, ..elsewhere("recorded-1") }, younger.clone()]);
        ["recorded-1", "recorded-2"].iter().for_each(|meeting| with_audio(&phone, meeting));
        // Until heard, here, would take the audio of a meeting heard whole: of a copy it takes nothing.
        phone.choose(KeepAudio::UntilHeard);
        let told = phone.told();
        assert!(!tidy(&phone, None), "no meeting changed");
        assert!(!has_audio(&phone, "recorded-1") && has_audio(&phone, "recorded-2"));
        assert_eq!(phone.file("recorded-1"), Some(Meeting { started_at: AGED, ..elsewhere("recorded-1") }));
        assert_eq!((phone.file("recorded-2"), phone.told()), (Some(younger), told));
        assert!(phone.library.meeting(&id("recorded-1")).unwrap().audio_erased_at.is_none());
    }

    #[test]
    fn a_meeting_received_marked_erased_loses_the_copy_of_its_audio_though_it_is_not_due() {
        let phone = phone(&[elsewhere("recorded-1"), elsewhere("recorded-2")]);
        ["recorded-1", "recorded-2"].iter().for_each(|meeting| with_audio(&phone, meeting));
        let erased = Meeting { audio_erased_at: Some(NOW), ..elsewhere("recorded-1") };
        let received = phone.library.receive(link::Document::Meeting(erased), &Origin::first_sync()).unwrap();
        assert!(received.erased && !received.ours);
        assert!(has_audio(&phone, "recorded-1"), "left to the tidy-up that follows");
        assert!(!tidy(&phone, None));
        assert!(!has_audio(&phone, "recorded-1") && has_audio(&phone, "recorded-2"));
    }

    #[test]
    fn a_meeting_marked_erased_loses_its_audio_wherever_it_was_recorded() {
        let marked = Meeting { audio_erased_at: Some(NOW), ..heard("recorded-1") };
        let phone = phone(&[marked, Meeting { audio_erased_at: Some(NOW), ..elsewhere("recorded-2") }]);
        // Left behind by a kill between the mark and the deletion, which no recorder can make again.
        ["recorded-1", "recorded-2"]
            .iter()
            .for_each(|meeting| fs::write(phone.path(&format!("{meeting}.audio")), b"x").unwrap());
        assert!(!tidy(&phone, None), "already marked: nothing to change");
        assert!(!has_audio(&phone, "recorded-1") && !has_audio(&phone, "recorded-2"));
    }

    // Spared even when marked, as it is for any other reason: a meeting being recorded loses nothing.
    #[test]
    fn the_meeting_being_recorded_loses_no_audio_whatever_the_rule() {
        let marked = Meeting { audio_erased_at: Some(NOW), ..aged("recorded-1") };
        let phone = phone(&[marked, Meeting { started_at: AGED, ..elsewhere("recorded-2") }]);
        ["recorded-1", "recorded-2"]
            .iter()
            .for_each(|meeting| fs::write(phone.path(&format!("{meeting}.audio")), b"x").unwrap());
        assert!(!tidy(&phone, Some("recorded-1")));
        assert!(has_audio(&phone, "recorded-1") && !has_audio(&phone, "recorded-2"));
    }

    // Marked or not, an audio goes once its meeting is written: killed before, the next launch would find neither.
    #[test]
    fn the_copy_of_an_audio_stays_until_its_meeting_is_written() {
        let phone = phone(&[Meeting { started_at: AGED, ..elsewhere("recorded-1") }]);
        with_audio(&phone, "recorded-1");
        fs::create_dir(phone.path("recorded-1.notitia.tmp")).unwrap();
        phone.rename("recorded-1", "Revue");
        assert_eq!(phone.unsaved(), [id("recorded-1")]);
        assert!(!tidy(&phone, None));
        assert!(has_audio(&phone, "recorded-1"));
        fs::remove_dir(phone.path("recorded-1.notitia.tmp")).unwrap();
        phone.rename("recorded-1", "Point produit");
        assert!(!tidy(&phone, None));
        assert!(!has_audio(&phone, "recorded-1"));
    }

    // The meetings of a launch before the link are this device's, which is all that tells who hears them.
    #[test]
    fn a_meeting_from_before_the_link_is_this_devices_in_memory_and_its_file_is_not_written_at_launch() {
        let (phone, _store) = settled(&[heard("recorded-1")]);
        let before = fs::read(phone.path("recorded-1.notitia")).unwrap();
        assert_eq!(phone.list(), [Meeting { transcript: Vec::new(), ..phone.ours(heard("recorded-1")) }]);
        assert_eq!(phone.unsaved(), []);
        assert_eq!(fs::read(phone.path("recorded-1.notitia")).unwrap(), before, "the file is as it was");
        assert_eq!(phone.file("recorded-1").unwrap().recorded_on, None);
        let sent = phone.library.document(&link::Name::Meeting(id("recorded-1")));
        assert_eq!(sent, Some(link::Document::Meeting(phone.ours(heard("recorded-1")))));
        phone.rename("recorded-1", "Revue");
        assert_eq!(phone.file("recorded-1").unwrap().recorded_on, Some(phone.device()));
    }

    #[test]
    fn a_meeting_begun_here_says_so() {
        let phone = phone(&[]);
        phone.begin("recorded-9");
        assert_eq!(phone.file("recorded-9").unwrap().recorded_on, Some(phone.device()));
    }

    // What is written of a meeting of another device that the one that hears it has not: a stray mark would win.
    #[test]
    fn what_only_the_device_that_hears_a_meeting_changes_is_refused_for_a_meeting_recorded_elsewhere() {
        let owed = Meeting { transcribed_ms: Some(0), minutes: MinutesState::Writing, ..elsewhere("recorded-1") };
        let phone = phone(std::slice::from_ref(&owed));
        with_audio(&phone, "recorded-1");
        let refused = [
            Change::Lasted { meeting: id("recorded-1"), duration_ms: 9_000 },
            Change::Heard { meeting: id("recorded-1"), lines: vec![line(0, "Bonjour.")], from_ms: 0, until_ms: None },
            Change::Drafted { meeting: id("recorded-1"), minutes: MinutesDraft::Failed },
            Change::Rehear { meeting: id("recorded-1") },
            Change::Erased { meeting: id("recorded-1") },
        ];
        for change in refused {
            assert!(!phone.library.change(change));
        }
        assert_eq!(phone.library.meeting(&id("recorded-1")), Ok(owed));
        assert!(has_audio(&phone, "recorded-1"));
    }

    // Asked again by the user, minutes that failed are owed anew, wherever they were heard.
    #[test]
    fn minutes_that_failed_are_asked_again_for_a_meeting_recorded_elsewhere_too() {
        let failed = Meeting { minutes: MinutesState::Failed, transcribed_ms: None, ..elsewhere("recorded-1") };
        let phone = phone(&[failed]);
        assert!(phone.library.change(Change::Rewrite { meeting: id("recorded-1") }));
        assert_eq!(phone.library.meeting(&id("recorded-1")).unwrap().minutes, MinutesState::Writing);
    }

    #[test]
    fn a_launch_does_not_repair_the_length_of_a_meeting_recorded_elsewhere_from_its_partial_audio() {
        let phone = phone(&[]);
        phone.begin("recorded-9");
        let mut writer = phone.library.record(&id("recorded-9"), 1).unwrap();
        chord(130).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
        drop(writer);
        let copy = Meeting { recorded_on: Some("computer-1".into()), ..phone.file("recorded-9").unwrap() };
        Store::open(phone.folder.path().into(), Some(key(1))).unwrap().write(&copy).unwrap();
        let phone = phone.relaunched();
        assert_eq!(phone.file("recorded-9"), Some(copy));
        assert_eq!(phone.list()[0].duration_ms, 0);
    }

    #[test]
    fn a_meeting_still_heard_closes_its_transcript_on_what_was_heard() {
        let heard_on = |name: &str, lines: Vec<TranscriptLine>| Meeting {
            transcribed_ms: Some(30_000),
            minutes: MinutesState::Writing,
            transcript: lines,
            ..aged(name)
        };
        let silent = TranscriptLine { at_ms: 0, text: None, speaker: None, extra: Extra::new() };
        // Its lines only in its file, as a launch finds them.
        let phone = phone(&[
            heard_on("recorded-1", vec![line(0, "Bonjour à tous.")]),
            heard_on("recorded-2", vec![silent]),
            Meeting { minutes: aged("recorded-3").minutes, ..heard_on("recorded-3", vec![]) },
        ]);
        ["recorded-1", "recorded-2", "recorded-3"].iter().for_each(|meeting| with_audio(&phone, meeting));
        assert!(tidy(&phone, None));
        let closed = |meeting: &str| {
            let file = phone.file(meeting).unwrap();
            (file.transcribed_ms, file.minutes, file.transcript.len())
        };
        assert_eq!(closed("recorded-1"), (None, MinutesState::Writing, 1));
        let nothing_said = Minutes { summary: String::new(), decisions: vec![], actions: vec![], extra: Extra::new() };
        assert_eq!(closed("recorded-2"), (None, MinutesState::Written { minutes: nothing_said }, 1));
        // Minutes already written stay as they were.
        assert_eq!(closed("recorded-3"), (None, aged("recorded-3").minutes, 0));
        // Closed by the device that records, which marks its minutes only when they change.
        let marked = |meeting: &str| keys(&phone.file(meeting).unwrap().marks).join(" ");
        let marked = ["recorded-1", "recorded-2", "recorded-3"].map(marked);
        assert_eq!(marked, ["recording", "minutes recording", "recording"]);
        // Nothing is left to hear, so nothing to hear again either.
        assert!(!phone.library.change(Change::Rehear { meeting: id("recorded-1") }));
        assert!(!phone.heard("recorded-1", &["Plus tard."], 30_000, None));
    }

    #[test]
    fn an_audio_marked_erased_is_neither_read_nor_made_again() {
        let phone = phone(&[Meeting { minutes: MinutesState::Writing, ..aged("recorded-1") }]);
        with_audio(&phone, "recorded-1");
        let sealed = fs::read(phone.path("recorded-1.audio")).unwrap();
        // Killed between the mark and the deletion.
        assert!(phone.library.change(Change::Erased { meeting: id("recorded-1") }));
        assert_eq!(phone.library.audio(&id("recorded-1")).err(), Some(AudioError::Absent));
        assert_eq!(phone.library.record(&id("recorded-1"), 1).err(), Some(AudioError::Absent));
        assert_eq!(fs::read(phone.path("recorded-1.audio")).unwrap(), sealed);
        // The launch does not open it to tell its length.
        phone.lasted("recorded-1", 9_000);
        let phone = phone.relaunched();
        assert_eq!(phone.file("recorded-1").unwrap().duration_ms, 9_000);
        let told = phone.told();
        assert!(!tidy(&phone, None), "marked already");
        assert!(!has_audio(&phone, "recorded-1"));
        assert_eq!(phone.told(), told);
    }

    #[test]
    fn an_audio_is_let_go_after_its_meeting_is_marked_and_before_it_is_deleted() {
        let phone = phone(&[aged("recorded-1")]);
        with_audio(&phone, "recorded-1");
        let mut let_go = Vec::new();
        phone.library.erase_audio(None, || {
            let marked = phone.library.audio(&id("recorded-1")).err() == Some(AudioError::Absent);
            let_go.push((marked, has_audio(&phone, "recorded-1")));
        });
        assert_eq!(let_go, [(true, true)]);
        assert!(!has_audio(&phone, "recorded-1"));
    }

    #[test]
    fn an_audio_stays_until_its_mark_is_written() {
        let phone = phone(&[aged("recorded-1")]);
        with_audio(&phone, "recorded-1");
        // A folder where the draft goes: the disk refuses the mark, whoever runs the tests.
        fs::create_dir(phone.path("recorded-1.notitia.tmp")).unwrap();
        assert!(tidy(&phone, None));
        assert_eq!(phone.unsaved(), [id("recorded-1")]);
        assert!(has_audio(&phone, "recorded-1"));
        // Killed before the mark could be written: the launch finds the meeting unmarked, its audio beside it.
        fs::remove_dir(phone.path("recorded-1.notitia.tmp")).unwrap();
        let phone = phone.relaunched();
        assert_eq!(phone.file("recorded-1"), Some(aged("recorded-1")));
        assert!(has_audio(&phone, "recorded-1"));
        assert!(tidy(&phone, None));
        assert_eq!(phone.file("recorded-1").unwrap().audio_erased_at, Some(NOW));
        assert!(!has_audio(&phone, "recorded-1"));
    }

    #[test]
    fn an_audio_that_cannot_be_deleted_is_tried_again_at_the_next_tidy_up() {
        let phone = phone(&[aged("recorded-1")]);
        // In its place, what no system deletes as a file, whoever runs the tests.
        fs::create_dir(phone.path("recorded-1.audio")).unwrap();
        assert!(tidy(&phone, None));
        assert!(phone.path("recorded-1.audio").is_dir());
        fs::remove_dir(phone.path("recorded-1.audio")).unwrap();
        fs::write(phone.path("recorded-1.audio"), b"sealed").unwrap();
        assert!(!tidy(&phone, None));
        assert!(!has_audio(&phone, "recorded-1"));
    }

    // The mark could not be written: the next launch would find a meeting without its audio nor the day it went.
    #[test]
    fn without_the_key_no_audio_is_erased() {
        // Written in clear before the seal, so listed without the key, its audio beside it.
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("recorded-1.notitia"), crate::format::encode(&aged("recorded-1")).unwrap())
            .unwrap();
        fs::write(folder.path().join("recorded-1.audio"), b"sealed").unwrap();
        let app = Arc::new(App::default());
        let keyless = Library::open_at(folder.path().into(), None, app.clone(), Box::new(|| NOW)).unwrap();
        assert_eq!(app.list.lock().unwrap().len(), 1);
        // A choice holds no word of a meeting: kept without the key.
        assert!(keyless.choose(Choice { keep_audio: Some(KeepAudio::UntilHeard) }));
        let chosen = settings::decode(&fs::read(folder.path().join("settings")).unwrap()).unwrap();
        assert_eq!(chosen.keep_audio, KeepAudio::UntilHeard);
        assert!(!keyless.erase_audio(None, || {}));
        assert!(!keyless.erase_heard(&id("recorded-1")));
        assert!(folder.path().join("recorded-1.audio").exists());
        assert!(app.unsaved.lock().unwrap().is_empty());
    }

    #[test]
    fn the_first_and_the_last_years_are_tidied_up_without_a_panic() {
        let first = Meeting { started_at: utc_datetime!(0000-01-01 0:00), ..heard("recorded-1") };
        let last = Meeting { started_at: utc_datetime!(9999-12-31 23:59), ..heard("recorded-2") };
        let phone = phone(&[first, last]);
        ["recorded-1", "recorded-2"].iter().for_each(|meeting| with_audio(&phone, meeting));
        assert!(tidy(&phone, None));
        assert!(!has_audio(&phone, "recorded-1") && has_audio(&phone, "recorded-2"));
    }

    #[test]
    fn the_choice_of_the_user_is_told_once_the_meetings_are_listed_and_kept_from_one_launch_to_the_next() {
        let phone = phone(&[]);
        let kinds = |phone: &Phone| {
            let events = phone.app.events.lock().unwrap();
            events.iter().take(3).map(|event| matches!(event, Event::Settings { .. })).collect::<Vec<_>>()
        };
        assert_eq!((kinds(&phone), phone.kept_audio()), (vec![false, false, true], vec![KeepAudio::Month]));
        assert!(phone.choose(KeepAudio::Day));
        assert_eq!(phone.kept_audio(), [KeepAudio::Month, KeepAudio::Day]);
        let phone = phone.relaunched();
        assert_eq!((kinds(&phone), phone.kept_audio()), (vec![false, false, true], vec![KeepAudio::Day]));
    }

    #[test]
    fn a_choice_is_marked_by_this_device() {
        let phone = phone(&[]);
        assert!(phone.choose(KeepAudio::Day));
        let at = mark(stamp(NOW, 0, &phone.device()), &[]);
        assert_eq!(phone.chosen_on_disk().unwrap().marks, marks(&[(key::KEEP_AUDIO, at)]));
    }

    #[test]
    fn a_choice_says_whether_the_audio_is_now_kept_less_long() {
        let phone = phone(&[]);
        assert!(phone.choose(KeepAudio::Week));
        assert!(!phone.choose(KeepAudio::Month));
        assert!(phone.choose(KeepAudio::UntilHeard));
        assert!(!phone.choose(KeepAudio::Day));
    }

    #[test]
    fn the_same_choice_again_or_none_writes_and_tells_nothing() {
        let phone = phone(&[]);
        assert!(phone.choose(KeepAudio::Week));
        let told = phone.told();
        fs::remove_file(phone.path("settings")).unwrap();
        assert!(!phone.choose(KeepAudio::Week));
        assert!(!phone.library.choose(Choice { keep_audio: None }));
        assert_eq!((phone.told(), phone.settings_file()), (told, None));
    }

    #[test]
    fn settings_this_app_cannot_read_keep_the_audio_a_month_and_stay_as_they_are_until_the_user_chooses() {
        for unread in [&br#"{"version":2,"keepAudio":"day"}"#[..], br#"{"version":1,"keepAudio":"#, b""] {
            let folder = tempfile::tempdir().unwrap();
            fs::write(folder.path().join("settings"), unread).unwrap();
            let phone = launch(folder);
            assert_eq!(phone.kept_audio(), [KeepAudio::Month]);
            assert!(!tidy(&phone, None));
            phone.library.keep_settings();
            let phone = phone.relaunched();
            assert_eq!(phone.settings_file().as_deref(), Some(unread));
            assert!(!phone.choose(KeepAudio::Month), "the same as before");
            assert_eq!(phone.settings_file().as_deref(), Some(unread));
            assert!(phone.choose(KeepAudio::Day));
            assert_eq!(phone.chosen_on_disk().unwrap().keep_audio, KeepAudio::Day);
        }
    }

    #[test]
    fn a_choice_that_cannot_be_written_holds_for_the_session_and_is_written_at_the_next_tidy_up() {
        let phone = phone(&[]);
        // A folder where the draft goes: the disk refuses the write, whoever runs the tests.
        fs::create_dir(phone.path("settings.tmp")).unwrap();
        assert!(phone.choose(KeepAudio::Day));
        assert_eq!((phone.kept_audio().last(), phone.settings_file()), (Some(&KeepAudio::Day), None));
        assert_eq!(phone.library.keep_audio(), KeepAudio::Day);
        phone.library.keep_settings();
        assert_eq!(phone.settings_file(), None);
        fs::remove_dir(phone.path("settings.tmp")).unwrap();
        phone.library.keep_settings();
        assert_eq!(phone.chosen_on_disk().unwrap().keep_audio, KeepAudio::Day);
        assert_eq!(phone.relaunched().kept_audio(), [KeepAudio::Day]);
    }

    #[test]
    fn the_audio_of_a_meeting_heard_whole_goes_once_kept_as_long_as_the_user_chose() {
        let two_days = |meeting: Meeting| Meeting { started_at: NOW - time::Duration::days(2), ..meeting };
        let phone = phone(&[
            two_days(heard("recorded-1")),
            two_days(Meeting { transcribed_ms: Some(30_000), minutes: MinutesState::Writing, ..heard("recorded-2") }),
            heard("recorded-3"),
        ]);
        ["recorded-1", "recorded-2", "recorded-3"].iter().for_each(|meeting| with_audio(&phone, meeting));
        assert!(!tidy(&phone, None), "a month by default");
        assert!(phone.choose(KeepAudio::Day));
        assert!(tidy(&phone, None));
        // Begun less than a day ago, and still to be heard: both keep their audio.
        let kept: Vec<bool> =
            ["recorded-1", "recorded-2", "recorded-3"].iter().map(|meeting| has_audio(&phone, meeting)).collect();
        assert_eq!(kept, [false, true, true]);
        assert_eq!(phone.file("recorded-1").unwrap().audio_erased_at, Some(NOW));
        assert!(phone.choose(KeepAudio::UntilHeard));
        assert!(tidy(&phone, None));
        assert!(has_audio(&phone, "recorded-2") && !has_audio(&phone, "recorded-3"));
    }

    // Listed without their lines, the three look alike: only the first was never heard, which its file tells.
    #[test]
    fn a_meeting_never_heard_keeps_its_audio_30_days_whatever_the_choice() {
        let owed = |name: &str| Meeting { minutes: MinutesState::Writing, ..meeting(name) };
        let nothing_said = MinutesState::Written {
            minutes: Minutes { summary: String::new(), decisions: vec![], actions: vec![], extra: Extra::new() },
        };
        let phone = phone(&[
            owed("recorded-1"),
            Meeting { transcript: vec![line(0, "Bonjour à tous.")], ..owed("recorded-2") },
            Meeting { minutes: nothing_said, ..meeting("recorded-3") },
            Meeting { started_at: AGED, ..owed("recorded-4") },
        ]);
        ["recorded-1", "recorded-2", "recorded-3", "recorded-4"].iter().for_each(|meeting| with_audio(&phone, meeting));
        assert!(phone.choose(KeepAudio::UntilHeard));
        assert!(tidy(&phone, None));
        let kept: Vec<bool> = ["recorded-1", "recorded-2", "recorded-3", "recorded-4"]
            .iter()
            .map(|name| has_audio(&phone, name))
            .collect();
        assert_eq!(kept, [true, false, false, false], "never heard, but begun 30 days ago");
        assert!(!phone.library.erase_heard(&id("recorded-1")));
        assert!(!tidy(&phone, None), "still kept at the next tidy-up");
        assert!(
            phone.library.change(Change::Rehear { meeting: id("recorded-1") }),
            "heard from its start, its audio there"
        );
    }

    #[test]
    fn the_audio_of_the_meeting_just_heard_whole_goes_alone() {
        let phone = phone(&[heard("recorded-1"), heard("recorded-2"), aged("recorded-3")]);
        phone.begin("recorded-9");
        ["recorded-1", "recorded-2", "recorded-3", "recorded-9"].iter().for_each(|meeting| with_audio(&phone, meeting));
        assert!(!phone.library.erase_heard(&id("recorded-1")), "a month by default");
        assert!(phone.choose(KeepAudio::UntilHeard));
        // Still heard: kept until it is whole.
        assert!(!phone.library.erase_heard(&id("recorded-9")));
        assert!(phone.heard("recorded-9", &["Bonjour à tous."], 0, None));
        assert!(phone.library.erase_heard(&id("recorded-9")));
        assert!(!has_audio(&phone, "recorded-9"));
        // Due as well, they wait for the next tidy-up.
        assert!(["recorded-1", "recorded-2", "recorded-3"].iter().all(|meeting| has_audio(&phone, meeting)));
        assert_eq!(phone.library.meeting(&id("recorded-9")).unwrap().minutes, MinutesState::Writing);
    }

    #[test]
    fn a_delete_that_fails_is_done_again_with_the_next_change() {
        let phone = phone(&[meeting("recorded-1"), meeting("recorded-2")]);
        fs::remove_file(phone.path("recorded-1.notitia")).unwrap();
        fs::create_dir(phone.path("recorded-1.notitia")).unwrap();
        phone.delete(&["recorded-1"]);
        assert_eq!((phone.ids(), phone.unsaved()), (vec!["recorded-2".to_owned()], vec![id("recorded-1")]));
        fs::remove_dir(phone.path("recorded-1.notitia")).unwrap();
        phone.rename("recorded-2", "Point produit");
        assert_eq!(phone.unsaved(), []);
    }

    // Kotlin's version 1 and the core's version 2, both in clear: every file a phone held before the seal.
    #[test]
    fn a_meeting_written_in_clear_is_sealed_at_launch_as_version_2_and_loses_nothing() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("recorded-1.notitia"), V1_BY_KOTLIN).unwrap();
        let v2 = V2_BY_THE_CORE.replace("recorded-1", "recorded-2");
        fs::write(folder.path().join("recorded-2.notitia"), &v2).unwrap();
        let read = |text: &str| crate::format::decode(text.as_bytes()).unwrap();
        let (first, second) = (read(V1_BY_KOTLIN), read(&v2));
        let phone = launch(folder);
        assert_eq!(phone.unsaved(), []);
        for (name, before) in [("recorded-1", &first), ("recorded-2", &second)] {
            let file = fs::read(phone.path(&format!("{name}.notitia"))).unwrap();
            assert!(file.starts_with(b"NTTMEET1") && !file.windows(15).any(|window| window == b"Revue de sprint"));
            assert_eq!(phone.file(name), Some(phone.ours(before.clone())));
        }
        let phone = phone.relaunched();
        assert_eq!(phone.library.meeting(&id("recorded-1")), Ok(phone.ours(first)));
        phone.edit("recorded-1", Edit::SetDone { action: ActionId::new("1").unwrap(), done: true });
        let written = phone.file("recorded-1").unwrap();
        assert_eq!((done(&written), written.transcript.len()), (vec![true, true], 2));
    }

    #[test]
    fn with_the_key_no_word_of_a_meeting_reaches_the_disk_in_clear() {
        let phone = phone(&[heard("recorded-1")]);
        phone.rename("recorded-1", "Revue confidentielle");
        phone.begin("recorded-9");
        assert!(phone.heard("recorded-9", &["Le budget secret est validé."], 0, None));
        let phone = phone.relaunched();
        assert_eq!(phone.list().len(), 2);
        for entry in fs::read_dir(phone.folder.path()).unwrap() {
            let path = entry.unwrap().path();
            // Never written, and unreadable on Windows while a session holds it: its size says it holds no word.
            if path.ends_with("lock") {
                assert_eq!(fs::metadata(&path).unwrap().len(), 0);
                continue;
            }
            let file = fs::read(path).unwrap();
            for words in ["confidentielle", "Bonjour", "budget secret"] {
                assert!(!file.windows(words.len()).any(|window| window == words.as_bytes()), "{words}");
            }
        }
    }

    #[test]
    fn without_the_key_meetings_in_clear_are_shown_and_nothing_is_written() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("recorded-1.notitia"), V1_BY_KOTLIN).unwrap();
        let sealed = Store::open(folder.path().into(), Some(key(1))).unwrap();
        sealed.write(&meeting("recorded-2")).unwrap();
        let app = Arc::new(App { folder: folder.path().into(), ..App::default() });
        let keyless = Library::open_at(folder.path().into(), None, app.clone(), Box::new(|| NOW)).unwrap();
        let listed: Vec<MeetingId> = app.list.lock().unwrap().iter().map(|meeting| meeting.id.clone()).collect();
        assert_eq!(listed, [id("recorded-1")]);
        let renamed = Change::Edit { meeting: id("recorded-1"), edit: Edit::Rename { title: "Point produit".into() } };
        keyless.apply(renamed);
        assert_eq!(*app.unsaved.lock().unwrap(), [id("recorded-1")]);
        assert_eq!(keyless.meeting(&id("recorded-1")).unwrap().title.as_deref(), Some("Point produit"));
        assert_eq!(fs::read_to_string(folder.path().join("recorded-1.notitia")).unwrap(), V1_BY_KOTLIN);
        assert!(!folder.path().join("index").exists());
        // Deleting writes no word: done without the key.
        keyless.apply(Change::Delete { meetings: vec![id("recorded-1")] });
        assert!(!folder.path().join("recorded-1.notitia").exists());
        assert_eq!(*app.unsaved.lock().unwrap(), []);
        assert!(folder.path().join("recorded-2.notitia").exists());
    }

    #[test]
    fn changes_from_several_threads_leave_one_story() {
        let phone = phone(&[heard("recorded-1")]);
        thread::scope(|scope| {
            for worker in 0..4 {
                let phone = &phone;
                scope.spawn(move || {
                    for turn in 0..25 {
                        phone.rename("recorded-1", &format!("Point {worker}-{turn}"));
                        phone.edit("recorded-1", Edit::SetDone { action: first(), done: turn % 2 == 0 });
                        assert!(phone.library.meeting(&id("recorded-1")).is_ok());
                    }
                });
            }
        });
        let whole = phone.library.meeting(&id("recorded-1")).unwrap();
        assert_eq!(phone.file("recorded-1"), Some(whole.clone()));
        assert_eq!(phone.list(), [Meeting { transcript: Vec::new(), ..whole }]);
        assert_eq!(phone.unsaved(), []);
    }

    // An app whose listener fails on a change, as a bridge does when the app throws.
    struct Failing;

    impl Listener for Failing {
        fn on_event(&self, event: &Event) {
            assert!(!matches!(event, Event::Changed { .. }), "the app failed");
        }
    }

    #[test]
    fn a_change_whose_listener_panics_is_written_with_the_next_one() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path().into(), Some(key(1))).unwrap();
        [meeting("recorded-1"), meeting("recorded-2")].iter().for_each(|meeting| store.write(meeting).unwrap());
        let library =
            Library::open_at(folder.path().into(), Some(key(1)), Arc::new(Failing), Box::new(|| NOW)).unwrap();
        let rename = Change::Edit { meeting: id("recorded-1"), edit: Edit::Rename { title: "Point produit".into() } };
        assert!(panic::catch_unwind(AssertUnwindSafe(|| library.apply(rename))).is_err());
        assert_eq!(on_disk(folder.path(), &id("recorded-1")), Some(meeting("recorded-1")));
        library.apply(Change::Delete { meetings: vec![id("recorded-2")] });
        assert_eq!(on_disk(folder.path(), &id("recorded-1")).unwrap().title.as_deref(), Some("Point produit"));
    }

    #[test]
    fn the_events_are_written_as_the_apps_read_them() {
        let with = |name: &str, minutes| Meeting { minutes, ..meeting(name) };
        let reviewed = Meeting {
            modified_at: NOW,
            device: "phone-2".into(),
            title: Some("Revue de sprint".into()),
            speakers: vec!["Lucas".into(), "Nathan".into()],
            minutes: MinutesState::Written {
                minutes: Minutes {
                    summary: "Point sur la démo.".into(),
                    decisions: vec!["La démo a lieu le 15 novembre.".into()],
                    actions: vec![
                        Action {
                            id: first(),
                            text: "Préparer la démo".into(),
                            owner: Some("Lucas".into()),
                            due: Some(date!(2026 - 11 - 14)),
                            done: true,
                            reminder: true,
                            source: Some(ActionSource {
                                quote: "Je prépare la démo.".into(),
                                speaker: Some("Nathan".into()),
                                at_ms: 724_000,
                                extra: Extra::new(),
                            }),
                            marks: Marks::default(),
                            extra: Extra::new(),
                        },
                        Action {
                            id: ActionId::new("6f1c2d3e-4a5b-4c6d-8e7f-0a1b2c3d4e5f").unwrap(),
                            text: "Rédiger le registre RGPD".into(),
                            owner: None,
                            due: None,
                            done: false,
                            reminder: false,
                            source: None,
                            marks: Marks::default(),
                            extra: Extra::new(),
                        },
                    ],
                    extra: Extra::new(),
                },
            },
            ..meeting("recorded-1")
        };
        let events = [
            Event::Listed {
                meetings: vec![
                    // Heard ten minutes in.
                    Meeting { transcribed_ms: Some(600_000), ..with("recorded-2", MinutesState::Writing) },
                    // Its audio erased past the days it was kept.
                    Meeting {
                        audio_erased_at: Some(utc_datetime!(2026-12-10 8:00)),
                        ..with("recorded-3", MinutesState::Failed)
                    },
                    with("recorded-4", MinutesState::Unavailable),
                ],
                stages: BTreeMap::from([
                    (id("recorded-2"), Stage::Hearing { heard_ms: 600_000, left_ms: Some(120_000) }),
                    (id("recorded-3"), Stage::Failed),
                    (id("recorded-4"), Stage::NeverWritten),
                ]),
            },
            Event::Changed { meeting: reviewed, at: 1, arrived: None, stage: Stage::Ready },
            // New here, from a linked device, then from a file read.
            Event::Changed {
                meeting: with("recorded-5", MinutesState::Unavailable),
                at: 0,
                arrived: Some(Origin::Link { key: PublicKey::parse(&"d7".repeat(32)).unwrap() }),
                stage: Stage::NeverWritten,
            },
            Event::Changed {
                meeting: with("recorded-6", MinutesState::Unavailable),
                at: 0,
                arrived: Some(Origin::File),
                stage: Stage::NeverWritten,
            },
            Event::Removed { meetings: vec![id("recorded-1"), id("recorded-3")] },
            Event::Unsaved { meetings: vec![id("recorded-1")] },
            Event::Unsaved { meetings: Vec::new() },
        ];
        assert_eq!(serde_json::to_value(events).unwrap(), serde_json::from_str::<Value>(FOR_THE_APPS).unwrap());
    }

    // The stages as an app holds them: the table of the list, each meeting's own as it changes, the table again when
    // the engines move them.
    fn stages(phone: &Phone) -> BTreeMap<MeetingId, Stage> {
        held(&phone.app.events.lock().unwrap())
    }

    fn held(events: &[Event]) -> BTreeMap<MeetingId, Stage> {
        let mut held = BTreeMap::new();
        for event in events {
            match event {
                Event::Listed { stages, .. } | Event::Stages { meetings: stages } => held.clone_from(stages),
                Event::Changed { meeting, stage: Stage::Ready, .. } => drop(held.remove(&meeting.id)),
                Event::Changed { meeting, stage, .. } => drop(held.insert(meeting.id.clone(), stage.clone())),
                Event::Removed { meetings } => meetings.iter().for_each(|id| drop(held.remove(id))),
                _ => {}
            }
        }
        held
    }

    fn told_stages(phone: &Phone) -> usize {
        phone.app.events.lock().unwrap().iter().filter(|event| matches!(event, Event::Stages { .. })).count()
    }

    fn being_heard(name: &str) -> Meeting {
        Meeting { duration_ms: 3_600_000, transcribed_ms: Some(0), minutes: MinutesState::Writing, ..meeting(name) }
    }

    const HEAR_ONLY: Able = Able { hear: true, write: false };
    const WRITE_ONLY: Able = Able { hear: false, write: true };

    // A change tells its own stage, never the table: a first sync of three hundred meetings stays linear.
    #[test]
    fn each_meeting_told_carries_its_stage_and_the_engines_tell_only_the_stages_they_move() {
        let owed = Meeting { minutes: MinutesState::Writing, ..meeting("recorded-3") };
        let phone = phone(&[being_heard("recorded-1"), meeting("recorded-2"), owed]);
        let under_way =
            [(id("recorded-1"), Stage::Hearing { heard_ms: 0, left_ms: None }), (id("recorded-3"), Stage::Writing)];
        assert_eq!(stages(&phone), BTreeMap::from(under_way.clone()));
        phone.rename("recorded-3", "Point produit");
        phone.delete(&["recorded-2"]);
        assert_eq!(told_stages(&phone), 0);
        // Before any offer, what is owed was told under way: an offer that can do it all moves nothing.
        phone.library.able(Able { hear: true, write: true });
        assert_eq!(told_stages(&phone), 0);
        phone.library.able(WRITE_ONLY);
        phone.library.able(WRITE_ONLY);
        assert_eq!(told_stages(&phone), 1);
        assert_eq!(stages(&phone)[&id("recorded-1")], Stage::WaitingToHear);
        phone.library.able(HEAR_ONLY);
        let waiting = [
            (id("recorded-1"), Stage::Hearing { heard_ms: 0, left_ms: None }),
            (id("recorded-3"), Stage::WaitingToWrite),
        ];
        assert_eq!(stages(&phone), BTreeMap::from(waiting));
    }

    // On the clock the core was handed when it opened, and with the window this change brings.
    #[test]
    fn a_meeting_heard_tells_the_time_left_at_the_pace_the_core_saw() {
        let folder = tempfile::tempdir().unwrap();
        Store::open(folder.path().into(), Some(key(1))).unwrap().write(&being_heard("recorded-1")).unwrap();
        let app = Arc::new(App { folder: folder.path().into(), ..App::default() });
        let since = Arc::new(Mutex::new(Duration::ZERO));
        let read = since.clone();
        let elapsed: Elapsed = Box::new(move || *read.lock().unwrap());
        let library =
            Library::open_with_clocks(folder.path().into(), Some(key(1)), app.clone(), Box::new(|| NOW), elapsed);
        let phone = Phone { folder, app, library: library.unwrap() };
        *since.lock().unwrap() = Duration::from_secs(6);
        assert!(phone.heard("recorded-1", &["Bonjour à tous."], 0, Some(60_000)));
        // A minute heard in 6 s: 59 minutes left in 5 min 54 s.
        let heard = Stage::Hearing { heard_ms: 60_000, left_ms: Some(354_000) };
        assert_eq!(stages(&phone), BTreeMap::from([(id("recorded-1"), heard)]));
    }

    fn nothing_heard(name: &str) -> Meeting {
        Meeting { transcript: vec![line(0, " ")], minutes: written(&[]), ..meeting(name) }
    }

    // A launch that trusts its index reads no file, and still knows the meetings whose every passage failed.
    #[test]
    fn nothing_heard_is_kept_by_the_index_from_one_launch_to_the_next() {
        let (phone, store) = settled(&[nothing_heard("recorded-1")]);
        let unheard = BTreeMap::from([(id("recorded-1"), Stage::NothingHeard)]);
        assert_eq!(stages(&phone), unheard);
        // Of the same size and date, a file the index alone can tell: it is not read again.
        let said = Meeting { transcript: vec![line(0, "x")], ..nothing_heard("recorded-1") };
        store.write(&said).unwrap();
        store.date(&id("recorded-1"), LONG_BEFORE);
        assert_eq!(stages(&phone.relaunched()), unheard);
    }

    #[test]
    fn a_meeting_whose_lines_are_held_says_nothing_heard_once_they_are_written() {
        let phone = phone(&[]);
        phone.begin("recorded-1");
        phone.lasted("recorded-1", 60_000);
        assert!(phone.heard("recorded-1", &[" "], 0, None));
        let drafted = MinutesDraft::Written { summary: String::new(), decisions: Vec::new(), actions: Vec::new() };
        phone.library.change(Change::Drafted { meeting: id("recorded-1"), minutes: drafted });
        assert_eq!(stages(&phone), BTreeMap::from([(id("recorded-1"), Stage::NothingHeard)]));
        // Its lines written, they left the memory: what they said is kept without them.
        phone.rename("recorded-1", "Point produit");
        assert_eq!(stages(&phone), BTreeMap::from([(id("recorded-1"), Stage::NothingHeard)]));
        assert_eq!(stages(&phone.relaunched()), BTreeMap::from([(id("recorded-1"), Stage::NothingHeard)]));
    }

    // Holds the first change it is told until the test lets it go, as a slow app would.
    #[derive(Default)]
    struct Slow {
        events: Mutex<Vec<Event>>,
        told: Mutex<Option<mpsc::Sender<()>>>,
        go: Mutex<Option<mpsc::Receiver<()>>>,
    }

    impl Listener for Slow {
        fn on_event(&self, event: &Event) {
            let first = matches!(event, Event::Changed { .. }).then(|| self.told.lock().unwrap().take()).flatten();
            if let Some(told) = first {
                told.send(()).unwrap();
                self.go.lock().unwrap().take().unwrap().recv().unwrap();
            }
            self.events.lock().unwrap().push(event.clone());
        }
    }

    // An offer made while a change is told waits for it: the stage it tells is never followed by one made with the
    // engines of before.
    #[test]
    fn an_offer_made_while_a_change_is_told_is_told_after_it() {
        let folder = tempfile::tempdir().unwrap();
        Store::open(folder.path().into(), Some(key(1))).unwrap().write(&being_heard("recorded-1")).unwrap();
        let ((told, telling), (go, going)) = (mpsc::channel(), mpsc::channel());
        let app = Arc::new(Slow { told: Mutex::new(Some(told)), go: Mutex::new(Some(going)), ..Slow::default() });
        let library = Library::open_at(folder.path().into(), Some(key(1)), app.clone(), Box::new(|| NOW)).unwrap();
        let library = &library;
        thread::scope(|threads| {
            let rename = Edit::Rename { title: "Point produit".into() };
            threads.spawn(move || library.apply(Change::Edit { meeting: id("recorded-1"), edit: rename }));
            telling.recv().unwrap();
            let (done, offered) = mpsc::channel();
            threads.spawn(move || {
                library.able(WRITE_ONLY);
                let _ = done.send(());
            });
            // Long enough for an offer that would not wait to be told first.
            let waited = offered.recv_timeout(Duration::from_millis(200)).is_err();
            go.send(()).unwrap();
            assert!(waited, "the offer waits for the change");
        });
        let told = held(&app.events.lock().unwrap());
        assert_eq!(told, BTreeMap::from([(id("recorded-1"), Stage::WaitingToHear)]));
    }
}
