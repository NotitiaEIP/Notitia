use std::fmt;

mod inventory;
mod part;

pub(crate) use inventory::{Audio, Digest, Inventory, Want};
pub(crate) use part::{Claim, Settled};

use super::devices::{self, Devices};
use super::organisation::{self, Organisation};
use super::settings::{self, Settings};
use super::store::{Decoded, Found};
use super::{Entry, Event, Library, LibraryError, Meetings, Origin, Told, Transcript, lock};
use crate::format;
use crate::meeting::merge::{self, Conflict, Merged};
use crate::meeting::{Here, Meeting, MeetingId, Trace};

// What two linked devices send each other, by name (docs/adr/0020-lien-entre-appareils.md): each meeting, what the
// deletion of each meeting left, the settings, the devices, and how the user files the meetings.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Name {
    Meeting(MeetingId),
    Deleted(MeetingId),
    Settings,
    Devices,
    Organisation,
}

impl Name {
    // As the link says it: the one text of a document, in an inventory, a request and a message.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text.split_once('/') {
            Some(("meeting", id)) => MeetingId::new(id).ok().map(Self::Meeting),
            Some(("deleted", id)) => MeetingId::new(id).ok().map(Self::Deleted),
            None if text == "settings" => Some(Self::Settings),
            None if text == "devices" => Some(Self::Devices),
            None if text == "organisation" => Some(Self::Organisation),
            _ => None,
        }
    }

    // The meeting a document is about, none for the documents of the device itself.
    pub(crate) fn meeting(&self) -> Option<&MeetingId> {
        match self {
            Self::Meeting(id) | Self::Deleted(id) => Some(id),
            Self::Settings | Self::Devices | Self::Organisation => None,
        }
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Meeting(id) => write!(f, "meeting/{}", id.as_str()),
            Self::Deleted(id) => write!(f, "deleted/{}", id.as_str()),
            Self::Settings => f.write_str("settings"),
            Self::Devices => f.write_str("devices"),
            Self::Organisation => f.write_str("organisation"),
        }
    }
}

// As it travels, in clear: the channel of a connection seals it on the way.
#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[expect(clippy::large_enum_variant, reason = "a document lives for one call: a box would only add an allocation")]
pub(crate) enum Document {
    Meeting(Meeting),
    Deleted { meeting: MeetingId, trace: Trace },
    Settings(Settings),
    Devices(Devices),
    Organisation(Organisation),
}

impl Document {
    // None for bytes damaged, of a newer app, or of a meeting under another name: refused, never half read.
    pub(crate) fn read(name: &Name, bytes: &[u8]) -> Option<Self> {
        match name {
            // Without the device that recorded it, no one could tell whose it is to hear: a meeting is always sent with it.
            Name::Meeting(id) => format::decode(bytes)
                .ok()
                .filter(|meeting| meeting.id == *id && meeting.recorded_on.is_some())
                .map(Self::Meeting),
            Name::Deleted(id) => Trace::decode(bytes).map(|trace| Self::Deleted { meeting: id.clone(), trace }),
            Name::Settings => settings::decode(bytes).map(Self::Settings),
            Name::Devices => match devices::decode(bytes) {
                Decoded::Read(devices) => Some(Self::Devices(devices)),
                Decoded::Damaged | Decoded::Foreign => None,
            },
            Name::Organisation => match organisation::decode(bytes) {
                Decoded::Read(organisation) => Some(Self::Organisation(organisation)),
                Decoded::Damaged | Decoded::Foreign => None,
            },
        }
    }

    // None for a meeting dated outside the years the format writes.
    pub(crate) fn bytes(&self) -> Option<Vec<u8>> {
        match self {
            Self::Meeting(meeting) => format::encode(meeting).ok(),
            Self::Deleted { trace, .. } => trace.encode(),
            Self::Settings(settings) => settings::encode(settings),
            Self::Devices(devices) => devices::encode(devices),
            Self::Organisation(organisation) => organisation::encode(organisation),
        }
    }

    pub(crate) fn name(&self) -> Name {
        match self {
            Self::Meeting(meeting) => Name::Meeting(meeting.id.clone()),
            Self::Deleted { meeting, .. } => Name::Deleted(meeting.clone()),
            Self::Settings(_) => Name::Settings,
            Self::Devices(_) => Name::Devices,
            Self::Organisation(_) => Name::Organisation,
        }
    }
}

// What receiving a document cost: for the link to tell the user (US-103).
#[derive(Default)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct Received {
    // Each value lost, its writer not having seen the one kept.
    pub conflicts: Vec<Conflict>,
    // Those of a document that files many meetings, each with the meeting it is shown on.
    pub filed: Vec<(MeetingId, Conflict)>,
    // They were lost to a deletion: no meeting is left to show them in, and a file read is told so (rule 40).
    pub deleted: bool,
    // The audio is now kept less long: what passes the new choice is due.
    pub shorter: bool,
    // A meeting is now marked erased: its audio goes here too, whenever it is due.
    pub erased: bool,
    // A meeting this device recorded changed with what came: what it owes, minutes asked again say, is to be done.
    pub ours: bool,
}

// What this device holds of a meeting, read under `behind`: no change comes between the read and what is made of it.
enum Held {
    Deleted(Trace),
    Kept,
    Absent,
}

impl Library {
    // Every document this device has to send: its meetings, what its deletions left, its settings. Never a sample.
    pub(crate) fn names(&self) -> Vec<Name> {
        let meetings = lock(&self.meetings);
        let kept = meetings.entries.iter().filter_map(Entry::file).map(Name::Meeting);
        let deleted = meetings.traced.iter().cloned().map(Name::Deleted);
        kept.chain(deleted).chain([Name::Settings, Name::Devices, Name::Organisation]).collect()
    }

    // As its file holds it, never ahead: a change is sent once written (ADR 0020, rule 10), and a meeting only once
    // sealed (Store::sealed). None for what this device does not hold, or cannot read.
    pub(crate) fn document(&self, name: &Name) -> Option<Document> {
        match name {
            // Deleted, its file not gone yet: its trace is what is sent.
            Name::Meeting(id) if lock(&self.meetings).traced.contains(id) => None,
            // A meeting from before the link is this device's, whose file is not written again until it changes.
            Name::Meeting(id) => self.store.sealed(id).ok().map(|mut meeting| {
                meeting.claimed(self.stamper.device());
                Document::Meeting(meeting)
            }),
            Name::Deleted(id) => {
                self.store.trace(id).ok().map(|trace| Document::Deleted { meeting: id.clone(), trace })
            }
            Name::Settings => self.store.settings().map(Document::Settings),
            Name::Devices => match self.store.devices() {
                Ok(Found::Read(devices)) => Some(Document::Devices(devices)),
                _ => None,
            },
            Name::Organisation => self.organisation_document().map(Document::Organisation),
        }
    }

    // Whether a meeting is kept here, which a deletion received would take away.
    pub(crate) fn keeps(&self, id: &MeetingId) -> bool {
        lock(&self.meetings).kept(id).is_some()
    }

    // Merged with what this device holds, by the path of a change made here: the meetings, the app told, then the
    // files. A meeting nothing changed tells nothing. An error changes nothing: a file this app cannot read, written by
    // a newer one, is never written over. A meeting new here is told as arrived from `origin` (US-105).
    pub(crate) fn receive(&self, document: Document, origin: &Origin) -> Result<Received, LibraryError> {
        // First: a write made here after it comes after every date it tells, the day's bound aside.
        let now = self.now();
        match &document {
            Document::Meeting(meeting) => self.stamper.saw(meeting.ticks(), now),
            Document::Deleted { trace, .. } => self.stamper.saw(trace.ticks(), now),
            Document::Settings(settings) => self.stamper.saw(settings.marks.ticks(), now),
            Document::Devices(devices) => self.stamper.saw(devices.ticks(), now),
            Document::Organisation(organisation) => self.stamper.saw(organisation.ticks(), now),
        }
        match document {
            Document::Meeting(meeting) => self.changing(|told| {
                let id = meeting.id.clone();
                let received = self.receive_meeting(meeting, origin, told)?;
                told.conflicts = Some((id, received.conflicts.clone()));
                Ok(received)
            }),
            Document::Deleted { meeting, trace } => self.changing(|told| self.receive_trace(meeting, trace, told)),
            // Under its own lock, never with another.
            Document::Settings(settings) => self.receive_settings(settings),
            Document::Devices(devices) => self.receive_devices(devices),
            // Under `behind`, as a change to the meetings, then under its own lock.
            Document::Organisation(organisation) => self.receive_organisation(organisation),
        }
    }

    fn receive_meeting(&self, received: Meeting, origin: &Origin, told: &mut Told) -> Result<Received, LibraryError> {
        let id = received.id.clone();
        match self.held(&id)? {
            // A deletion wins over every copy, sent before or after it.
            Held::Deleted(mut trace) => {
                let here = trace.clone();
                let conflicts = trace.took(&received);
                // Rewritten with what the copy told, so that the copy, sent again, tells nothing more.
                if trace != here {
                    *told = lock(&self.meetings).traced(id, trace);
                }
                Ok(Received { conflicts, deleted: true, ..Received::default() })
            }
            Held::Kept => {
                let here = self.meeting(&id)?;
                let Merged { mut meeting, conflicts } =
                    merge::merge(here.clone(), received).ok_or(LibraryError::NotFound)?;
                let device = self.stamper.device();
                let recorded_here = meeting.recorded_by(device);
                // The audio of a meeting this device still hears was erased elsewhere: its transcript ends where it is,
                // as it would have here, and its minutes are owed.
                if recorded_here && meeting.audio_erased_at.is_some() && meeting.transcribed_ms.is_some() {
                    let now = self.now();
                    meeting.closed_on_its_lines(&Here { now, stamp: self.stamper.next(now) });
                }
                let erased = here.audio_erased_at.is_none() && meeting.audio_erased_at.is_some();
                let changed = meeting != here;
                if changed {
                    *told = lock(&self.meetings).put(meeting);
                }
                Ok(Received { conflicts, erased, ours: recorded_here && changed, ..Received::default() })
            }
            Held::Absent => {
                *told = lock(&self.meetings).put(received);
                if self.arrives_from(origin) {
                    told.arrived(origin);
                }
                Ok(Received::default())
            }
        }
    }

    fn receive_trace(&self, id: MeetingId, received: Trace, told: &mut Told) -> Result<Received, LibraryError> {
        let held = self.held(&id)?;
        let mut meetings = lock(&self.meetings);
        let (trace, conflicts, gone) = match held {
            Held::Deleted(here) => {
                let joined = here.clone().join(received);
                if joined == here {
                    return Ok(Received { deleted: true, ..Received::default() });
                }
                (joined, Vec::new(), false)
            }
            // Lost: what was written here that the deletion had not seen. Its marks are all in memory, its lines
            // carry none: the file is not read, and a deletion is never refused for lines that cannot be read.
            Held::Kept => {
                let mut trace = received;
                let conflicts = meetings.kept(&id).map(|kept| trace.took(&kept.meeting)).unwrap_or_default();
                meetings.entries.retain(|entry| entry.meeting.id != id);
                (trace, conflicts, true)
            }
            Held::Absent => (received, Vec::new(), false),
        };
        *told = meetings.traced(id.clone(), trace);
        if gone {
            told.event = Some(Event::Removed { meetings: vec![id] });
        }
        Ok(Received { conflicts, deleted: true, ..Received::default() })
    }

    fn receive_settings(&self, received: Settings) -> Result<Received, LibraryError> {
        let mut chosen = lock(&self.settings);
        // As a meeting is: a file this app cannot read, written by a newer one, is never written over.
        if self.store.has_settings() && self.store.settings().is_none() {
            return Err(LibraryError::Unreadable);
        }
        let (settings, conflicts) = settings::merge(chosen.settings.clone(), received);
        let shorter = settings != chosen.settings && self.settle(&mut chosen, settings);
        Ok(Received { conflicts, shorter, ..Received::default() })
    }

    // Under its own lock, as the settings are. A document this app cannot read is never written over.
    fn receive_devices(&self, received: Devices) -> Result<Received, LibraryError> {
        let mut known = self.known();
        if !known.is_open() {
            return Err(LibraryError::Unreadable);
        }
        let (devices, conflicts) = devices::merge(known.devices.clone(), received);
        let changed = devices != known.devices;
        if changed {
            known.devices = devices;
            self.settle_devices(&mut known);
        }
        drop(known);
        if changed {
            self.tell_devices();
        }
        Ok(Received { conflicts, ..Received::default() })
    }

    fn held(&self, id: &MeetingId) -> Result<Held, LibraryError> {
        let meetings = lock(&self.meetings);
        if meetings.traced.contains(id) {
            // Waiting to be written, or on the disk. One that cannot be read is never written over, and its meeting
            // stays deleted.
            let pending = meetings.traces.get(id).cloned();
            drop(meetings);
            let trace = pending.map_or_else(|| self.store.trace(id), Ok).map_err(|_| LibraryError::Unreadable)?;
            return Ok(Held::Deleted(trace));
        }
        if meetings.kept(id).is_some() {
            return Ok(Held::Kept);
        }
        drop(meetings);
        if self.store.has_file(id) {
            return Err(LibraryError::Unreadable);
        }
        Ok(Held::Absent)
    }
}

impl Meetings {
    // Kept in a file: not a sample.
    fn kept(&self, id: &MeetingId) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.meeting.id == *id && entry.file().is_some())
    }

    // In place of what the list holds under its name, a sample included: the user's own meeting wins over it. Its lines
    // held until written.
    fn put(&mut self, mut meeting: Meeting) -> Told {
        self.entries.retain(|entry| entry.meeting.id != meeting.id);
        let lines = std::mem::take(&mut meeting.transcript);
        let (event, files) = self.insert(Entry { meeting, transcript: Transcript::Unwritten(lines) });
        Told { event: Some(event), files, ..Told::default() }
    }

    // Deleted for good, its trace to be written before its file goes.
    fn traced(&mut self, id: MeetingId, trace: Trace) -> Told {
        self.traced.insert(id.clone());
        self.traces.insert(id.clone(), trace);
        Told { files: vec![id], ..Told::default() }
    }
}

#[cfg(test)]
mod history;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use tempfile::TempDir;
    use time::macros::utc_datetime;
    use time::{Duration, UtcDateTime};

    use serde_json::json;

    use super::*;
    use crate::audio::opus::Packet;
    use crate::library::open_sealed;
    use crate::library::sealed::{self, Kind};
    use crate::library::store::Store;
    use crate::library::testing;
    use crate::library::{Choice, Clock, Listener};
    use crate::library::{Organise, OrganiseError};
    use crate::meeting::stamps::{mark, marks, stamp};
    use crate::meeting::testing::{heard, id, line, meeting};
    use crate::meeting::{ActionId, Change, Edit, KeepAudio, MinutesState, key};
    use crate::secret::testing::key as sealing;
    use crate::stage::Stage;
    use crate::testing::each_damaged;

    pub(super) const NOW: UtcDateTime = utc_datetime!(2026-12-02 10:00);
    // What a launch tells: who is who, the list, the choices of the user, the devices linked, the conflicts noted, the
    // meetings unopened, then how the meetings are filed.
    const AT_LAUNCH: usize = 7;

    #[derive(Default)]
    pub(super) struct App(Mutex<Vec<Event>>);

    impl Listener for App {
        fn on_event(&self, event: &Event) {
            self.0.lock().unwrap().push(event.clone());
        }
    }

    // A device of the user: its folder, its key, its hour.
    pub(super) struct Device {
        pub folder: TempDir,
        pub library: Library,
        pub hour: Arc<Mutex<UtcDateTime>>,
        app: Arc<App>,
        key: u8,
    }

    impl Device {
        // Named after its key: the device a meeting was recorded on is then known before the meeting is stored.
        pub(super) fn new(key: u8, now: UtcDateTime, stored: &[Meeting]) -> Self {
            let folder = tempfile::tempdir().unwrap();
            fs::write(folder.path().join("device"), Self::called(key)).unwrap();
            let store = Store::open(folder.path().into(), Some(sealing(key))).unwrap();
            stored.iter().for_each(|meeting| store.write(meeting).unwrap());
            Self::open(folder, key, Arc::new(Mutex::new(now)))
        }

        pub(super) fn called(key: u8) -> String {
            format!("device-{key}")
        }

        fn open(folder: TempDir, key: u8, hour: Arc<Mutex<UtcDateTime>>) -> Self {
            let app = Arc::new(App::default());
            let read = hour.clone();
            let clock: Clock = Box::new(move || *read.lock().unwrap());
            let library = Library::open_at(folder.path().into(), Some(sealing(key)), app.clone(), clock).unwrap();
            Self { folder, library, hour, app, key }
        }

        // Killed, then opened again on its folder.
        pub(super) fn relaunched(self) -> Self {
            drop(self.library);
            Self::open(self.folder, self.key, self.hour)
        }

        pub(super) fn name(&self) -> String {
            fs::read_to_string(self.path("device")).unwrap()
        }

        pub(super) fn path(&self, file: &str) -> PathBuf {
            self.folder.path().join(file)
        }

        pub(super) fn told(&self) -> Vec<Event> {
            self.app.0.lock().unwrap().clone()
        }

        pub(super) fn ids(&self) -> Vec<String> {
            self.library.view(|meetings| meetings.iter().map(|meeting| meeting.id.as_str().to_owned()).collect())
        }

        // As the link sends it: read from the disk, then through its bytes.
        pub(super) fn sent(&self, name: &Name) -> Option<Document> {
            let document = self.library.document(name)?;
            let read = Document::read(name, &document.bytes().unwrap());
            assert_eq!(read.as_ref(), Some(&document), "read as it was sent");
            read
        }

        pub(super) fn apply(&self, change: Change) {
            self.library.apply(change);
        }

        // A sealed audio of that many seconds, as a recorder leaves it: made-up packets, and no sound at all.
        pub(super) fn record(&self, meeting: &str, seconds: u64, tracks: usize) {
            testing::record(self.folder.path(), self.key, &id(meeting), seconds, tracks);
        }

        // Every second of the audio, as the disk holds it.
        pub(super) fn audio(&self, meeting: &str) -> Vec<Vec<Packet>> {
            let mut reader = open_sealed(&self.library.store, &id(meeting)).unwrap();
            (0..reader.seconds()).map(|second| reader.second(second).unwrap()).collect()
        }

        pub(super) fn rename(&self, meeting: &str, title: &str) {
            self.apply(Change::Edit { meeting: id(meeting), edit: Edit::Rename { title: title.into() } });
        }

        fn check(&self, meeting: &str) {
            let edit = Edit::SetDone { action: ActionId::of_rank(0), done: true };
            self.apply(Change::Edit { meeting: id(meeting), edit });
        }

        fn delete(&self, meeting: &str) {
            self.apply(Change::Delete { meetings: vec![id(meeting)] });
        }
    }

    pub(super) fn named(meeting: &str) -> Name {
        Name::Meeting(id(meeting))
    }

    pub(super) fn deleted(meeting: &str) -> Name {
        Name::Deleted(id(meeting))
    }

    fn lost(what: &str, kept: &Device, lost: &Device) -> Conflict {
        Conflict { what: what.into(), kept: kept.name(), lost: lost.name() }
    }

    fn taken(conflicts: Vec<Conflict>) -> Received {
        Received { conflicts, deleted: true, ..Received::default() }
    }

    #[test]
    fn a_document_is_read_as_it_was_sent_and_refused_damaged_or_under_another_name() {
        let mut linked = Meeting { recorded_on: Some("phone-1".into()), ..heard("recorded-1") };
        linked.marks = marks(&[(key::TITLE, mark(stamp(NOW, 0, "phone-1"), &[]))]);
        let trace = Trace::of(&linked, stamp(NOW, 1, "phone-1"));
        let settings = Settings { keep_audio: KeepAudio::Week, ..Settings::default() };
        let documents = [
            Document::Meeting(linked),
            Document::Deleted { meeting: id("recorded-1"), trace },
            Document::Settings(settings),
        ];
        let sent: Vec<Vec<u8>> = documents.iter().map(|document| document.bytes().unwrap()).collect();
        for (document, bytes) in documents.iter().zip(&sent) {
            assert_eq!(Document::read(&document.name(), bytes).as_ref(), Some(document));
        }
        assert_eq!(Document::read(&named("recorded-2"), &sent[0]), None);
        assert_eq!(Document::read(&named("recorded-1"), &sent[1]), None);
        assert_eq!(Document::read(&deleted("recorded-1"), &sent[0]), None);
        // A meeting that does not say who recorded it is not one a device sent.
        let nameless = Document::Meeting(Meeting { recorded_on: None, ..heard("recorded-1") });
        assert_eq!(Document::read(&named("recorded-1"), &nameless.bytes().unwrap()), None);
        let names = [named("recorded-1"), deleted("recorded-1"), Name::Settings, Name::Devices, Name::Organisation];
        let all: Vec<&[u8]> = sent.iter().map(Vec::as_slice).collect();
        each_damaged(&all, 2_000, |bytes| {
            for name in &names {
                if let Some(read) = Document::read(name, bytes) {
                    assert_eq!(Document::read(name, &read.bytes().unwrap()), Some(read));
                }
            }
        });
    }

    // The lines of a meeting change only in memory, a copy received included: what they say is never stale.
    #[test]
    fn a_copy_that_brings_lines_said_is_no_longer_a_meeting_nothing_was_heard_of() {
        let unheard = Meeting {
            recorded_on: Some(Device::called(2)),
            transcript: vec![line(0, " ")],
            minutes: crate::meeting::testing::written(&[]),
            ..meeting("recorded-1")
        };
        let heard_again =
            Meeting { transcript: vec![line(0, " "), line(30_000, "Bonjour à tous.")], ..unheard.clone() };
        let (phone, computer) = (Device::new(1, NOW, &[unheard]), Device::new(2, NOW, &[heard_again]));
        let Some(Event::Listed { stages, .. }) =
            phone.told().into_iter().find(|event| matches!(event, Event::Listed { .. }))
        else {
            panic!("listed")
        };
        assert_eq!(Vec::from_iter(stages.into_values()), [Stage::NothingHeard]);
        let copy = computer.sent(&named("recorded-1")).unwrap();
        assert_eq!(phone.library.receive(copy, &Origin::first_sync()), Ok(Received::default()));
        let Some(Event::Changed { stage, .. }) = phone.told().pop() else { panic!("changed") };
        assert_eq!(stage, Stage::Ready);
    }

    // The lines named last, as the apps read them, and how many times they were told.
    fn conflict_lines(device: &Device) -> (serde_json::Value, usize) {
        let told = device.told();
        let named: Vec<&Event> = told.iter().filter(|event| matches!(event, Event::Conflicts { .. })).collect();
        let Some(Event::Conflicts { meetings }) = named.last() else { panic!("conflicts told") };
        (serde_json::to_value(meetings).unwrap(), named.len())
    }

    // A conflict over an action may come before the minutes that hold it: its line names the action once they arrive,
    // though they bring no conflict of their own.
    #[test]
    fn a_conflict_names_its_action_once_the_minutes_that_hold_it_arrive() {
        let owed =
            Meeting { recorded_on: Some(Device::called(2)), minutes: MinutesState::Writing, ..heard("recorded-1") };
        let written = Meeting { minutes: crate::meeting::testing::written(&["Préparer la démo"]), ..owed.clone() };
        let (phone, computer) = (Device::new(1, NOW, &[owed, meeting("recorded-2")]), Device::new(2, NOW, &[written]));
        let lost = Conflict { what: "actions/0/done".into(), kept: Device::called(3), lost: Device::called(1) };
        phone.library.note_told_conflicts(&id("recorded-1"), &[lost]);
        let subject = |phone: &Device| conflict_lines(phone).0[0]["lines"][0]["subject"].clone();
        assert_eq!(subject(&phone), json!({"of": "done"}), "no minutes hold the action yet");
        let copy = computer.sent(&named("recorded-1")).unwrap();
        let received = phone.library.receive(copy, &Origin::first_sync()).unwrap();
        assert!(received.conflicts.is_empty());
        assert_eq!(subject(&phone), json!({"of": "done", "text": "Préparer la démo"}));
        // A meeting without conflicts names nothing again, nor a change that leaves the lines as they were.
        let told = conflict_lines(&phone).1;
        phone.library.apply(Change::Edit { meeting: id("recorded-2"), edit: Edit::Rename { title: "Point".into() } });
        phone.library.apply(Change::Edit { meeting: id("recorded-1"), edit: Edit::Rename { title: "Revue".into() } });
        assert_eq!(conflict_lines(&phone).1, told);
    }

    #[test]
    fn a_meeting_received_is_listed_at_its_place_written_sealed_and_sent_on() {
        let later = Meeting {
            started_at: utc_datetime!(2026-11-11 9:30),
            recorded_on: Some(Device::called(2)),
            ..heard("recorded-1")
        };
        let (phone, computer) =
            (Device::new(1, NOW, &[meeting("recorded-2")]), Device::new(2, NOW, std::slice::from_ref(&later)));
        let copy = computer.sent(&named("recorded-1")).unwrap();
        assert_eq!(phone.library.receive(copy.clone(), &Origin::first_sync()), Ok(Received::default()));
        let listed = Meeting { transcript: Vec::new(), ..later.clone() };
        assert_eq!(
            phone.told().last(),
            Some(&Event::Changed { meeting: listed, at: 0, arrived: None, stage: Stage::Ready })
        );
        assert_eq!(
            (phone.ids(), phone.library.meeting(&id("recorded-1"))),
            (vec!["recorded-1".into(), "recorded-2".into()], Ok(later.clone()))
        );
        let store = Store::open(phone.folder.path().into(), Some(sealing(1))).unwrap();
        assert_eq!(store.sealed(&id("recorded-1")).unwrap(), later, "sealed by the phone's own key");
        assert_eq!(phone.sent(&named("recorded-1")), Some(copy.clone()));
        assert_eq!(
            phone.library.names(),
            [named("recorded-1"), named("recorded-2"), Name::Settings, Name::Devices, Name::Organisation]
        );
        let told = phone.told().len();
        assert_eq!(phone.library.receive(copy, &Origin::first_sync()), Ok(Received::default()));
        assert_eq!(phone.told().len(), told, "the same copy again tells nothing");
    }

    // What a file brings arrives whatever this device synced before: the meeting is told first, then unopened, so that
    // the app knows it already. A copy of a meeting deleted here brings nothing back, and a meeting deleted takes its
    // unopened mark with it (US-105).
    #[test]
    fn a_meeting_new_here_arrives_from_a_file_once_and_leaves_its_mark_when_deleted() {
        let (phone, computer) = (
            Device::new(1, NOW, &[heard("recorded-2")]),
            Device::new(2, NOW, &[heard("recorded-1"), heard("recorded-2")]),
        );
        phone.delete("recorded-2");
        let before = phone.told().len();
        assert!(phone.library.receive(computer.sent(&named("recorded-2")).unwrap(), &Origin::File).unwrap().deleted);
        assert_eq!(phone.told().len(), before, "a meeting deleted here does not arrive again");
        let copy = computer.sent(&named("recorded-1")).unwrap();
        phone.library.receive(copy.clone(), &Origin::File).unwrap();
        let told = &phone.told()[before..];
        let [.., Event::Changed { meeting, arrived: Some(Origin::File), .. }, Event::Unopened { meetings }] = told
        else {
            panic!("arrived, then unopened: {told:?}")
        };
        assert_eq!((&meeting.id, meetings.as_slice()), (&id("recorded-1"), [id("recorded-1")].as_slice()));
        let before = phone.told().len();
        phone.library.receive(copy, &Origin::File).unwrap();
        assert_eq!(phone.told().len(), before, "the same copy again tells nothing");
        phone.delete("recorded-1");
        assert_eq!(phone.told().last(), Some(&Event::Unopened { meetings: Vec::new() }));
        assert_eq!(
            phone.relaunched().told().iter().find(|event| matches!(event, Event::Unopened { .. })),
            Some(&Event::Unopened { meetings: Vec::new() })
        );
    }

    #[test]
    fn a_meeting_received_is_merged_with_the_one_kept_its_lines_and_all() {
        // Recorded on the phone, and copied to the computer.
        let recorded = Meeting { recorded_on: Some(Device::called(1)), ..heard("recorded-1") };
        let phone = Device::new(1, NOW, std::slice::from_ref(&recorded));
        let computer = Device::new(2, NOW + Duration::minutes(1), std::slice::from_ref(&recorded));
        phone.rename("recorded-1", "Revue");
        computer.check("recorded-1");
        computer.rename("recorded-1", "Point produit");
        let (from_phone, from_computer) = (phone.sent(&named("recorded-1")), computer.sent(&named("recorded-1")));
        let title = || Received { conflicts: vec![lost(key::TITLE, &computer, &phone)], ..Received::default() };
        // What changed of a meeting the phone recorded may owe it work: only there.
        assert_eq!(
            phone.library.receive(from_computer.unwrap(), &Origin::first_sync()),
            Ok(Received { ours: true, ..title() })
        );
        assert_eq!(computer.library.receive(from_phone.unwrap(), &Origin::first_sync()), Ok(title()));
        let both = phone.library.meeting(&id("recorded-1")).unwrap();
        assert_eq!(computer.library.meeting(&id("recorded-1")).as_ref(), Ok(&both));
        assert_eq!((both.title.as_deref(), both.transcript), (Some("Point produit"), heard("recorded-1").transcript));
        let MinutesState::Written { minutes } = both.minutes else { panic!("not written") };
        assert!(minutes.actions[0].done);
        assert_eq!(phone.relaunched().library.meeting(&id("recorded-1")).unwrap().transcript.len(), 1);
    }

    #[test]
    fn a_meeting_received_under_the_name_of_a_sample_takes_its_place_and_a_sample_is_never_sent() {
        let phone = Device::new(1, NOW, &[]);
        phone.apply(Change::Lend { meetings: vec![meeting("sample-1")] });
        assert_eq!(
            (phone.library.names(), phone.library.document(&named("sample-1"))),
            (vec![Name::Settings, Name::Devices, Name::Organisation], None)
        );
        let computer = Device::new(2, NOW, &[heard("sample-1")]);
        assert_eq!(
            phone.library.receive(computer.sent(&named("sample-1")).unwrap(), &Origin::first_sync()),
            Ok(Received::default())
        );
        let recorded = Meeting { recorded_on: Some(Device::called(2)), ..heard("sample-1") };
        assert_eq!((phone.ids(), phone.library.meeting(&id("sample-1"))), (vec!["sample-1".into()], Ok(recorded)));
        assert!(phone.path("sample-1.notitia").exists());
    }

    // As a newer app writes it, and this one cannot read: it may hold what this one would lose.
    #[test]
    fn a_file_this_app_cannot_read_is_never_written_over_nor_deleted() {
        let phone = Device::new(1, NOW, &[]);
        let newer = sealed::seal(&sealing(1), Kind::Meeting(&id("recorded-1")), br#"{"version":99}"#).unwrap();
        fs::write(phone.path("recorded-1.notitia"), &newer).unwrap();
        let phone = phone.relaunched();
        let computer = Device::new(2, NOW, &[heard("recorded-1")]);
        let copy = computer.sent(&named("recorded-1")).unwrap();
        assert_eq!(phone.library.receive(copy, &Origin::first_sync()), Err(LibraryError::Unreadable));
        computer.delete("recorded-1");
        assert_eq!(
            phone.library.receive(computer.sent(&deleted("recorded-1")).unwrap(), &Origin::first_sync()),
            Err(LibraryError::Unreadable)
        );
        assert_eq!(fs::read(phone.path("recorded-1.notitia")).unwrap(), newer);
        assert!(!phone.path("recorded-1.deleted").exists() && phone.ids().is_empty());
        assert_eq!(phone.told().len(), AT_LAUNCH);
    }

    #[test]
    fn a_deletion_received_takes_its_meeting_away_and_tells_what_it_had_not_seen() {
        let stored = [heard("recorded-1"), meeting("recorded-2")];
        let (phone, computer) = (Device::new(1, NOW, &stored), Device::new(2, NOW, &stored));
        computer.rename("recorded-1", "Point produit");
        phone.delete("recorded-1");
        let deletion = phone.sent(&deleted("recorded-1")).unwrap();
        assert_eq!(
            computer.library.receive(deletion, &Origin::first_sync()),
            Ok(taken(vec![lost(key::TITLE, &phone, &computer)]))
        );
        assert_eq!(computer.told().last(), Some(&Event::Removed { meetings: vec![id("recorded-1")] }));
        assert_eq!(computer.ids(), ["recorded-2"]);
        assert!(!computer.path("recorded-1.notitia").exists() && computer.path("recorded-1.deleted").exists());
        // What the computer wrote goes back with the deletion: the two traces are one.
        let back = computer.sent(&deleted("recorded-1")).unwrap();
        assert_eq!(phone.library.receive(back, &Origin::first_sync()), Ok(taken(Vec::new())));
        assert_eq!(phone.sent(&deleted("recorded-1")), computer.sent(&deleted("recorded-1")));
        assert_eq!(computer.relaunched().ids(), ["recorded-2"]);
    }

    #[test]
    fn a_copy_received_after_its_deletion_is_refused_and_what_it_held_unseen_told_once() {
        let (phone, computer) =
            (Device::new(1, NOW, &[heard("recorded-1")]), Device::new(2, NOW, &[heard("recorded-1")]));
        phone.delete("recorded-1");
        computer.rename("recorded-1", "Point produit");
        let copy = computer.sent(&named("recorded-1")).unwrap();
        assert_eq!(
            phone.library.receive(copy.clone(), &Origin::first_sync()),
            Ok(taken(vec![lost(key::TITLE, &phone, &computer)]))
        );
        let trace = fs::read(phone.path("recorded-1.deleted")).unwrap();
        let phone = phone.relaunched();
        assert_eq!(phone.library.receive(copy, &Origin::first_sync()), Ok(taken(Vec::new())));
        assert_eq!(fs::read(phone.path("recorded-1.deleted")).unwrap(), trace, "nothing new to keep");
        assert_eq!(phone.told().len(), AT_LAUNCH);
        assert!(phone.ids().is_empty() && !phone.path("recorded-1.notitia").exists());
    }

    #[test]
    fn a_deletion_received_before_its_meeting_refuses_it_when_it_comes() {
        let (computer, tablet) = (Device::new(2, NOW, &[heard("recorded-1")]), Device::new(3, NOW, &[]));
        let copy = computer.sent(&named("recorded-1")).unwrap();
        computer.delete("recorded-1");
        assert_eq!(
            tablet.library.receive(computer.sent(&deleted("recorded-1")).unwrap(), &Origin::first_sync()),
            Ok(taken(Vec::new()))
        );
        assert_eq!(tablet.library.names(), [deleted("recorded-1"), Name::Settings, Name::Devices, Name::Organisation]);
        assert_eq!(tablet.library.receive(copy, &Origin::first_sync()), Ok(taken(Vec::new())));
        assert_eq!((tablet.ids(), tablet.told().len()), (Vec::<String>::new(), AT_LAUNCH));
    }

    #[test]
    fn a_trace_this_app_cannot_read_keeps_its_meeting_deleted_and_is_never_written_over() {
        let phone = Device::new(1, NOW, &[heard("recorded-1")]);
        let copy = phone.sent(&named("recorded-1")).unwrap();
        phone.delete("recorded-1");
        let newer = sealed::seal(&sealing(1), Kind::Deleted(&id("recorded-1")), br#"{"version":2}"#).unwrap();
        fs::write(phone.path("recorded-1.deleted"), &newer).unwrap();
        let phone = phone.relaunched();
        let trace = Trace::of(&heard("recorded-1"), stamp(NOW, 0, "computer-1"));
        assert_eq!(phone.library.receive(copy, &Origin::first_sync()), Err(LibraryError::Unreadable));
        let deletion = Document::Deleted { meeting: id("recorded-1"), trace };
        assert_eq!(phone.library.receive(deletion, &Origin::first_sync()), Err(LibraryError::Unreadable));
        phone.apply(Change::Begin { id: id("recorded-1"), started_at: NOW, offset_minutes: 60 });
        assert_eq!((phone.ids(), phone.library.document(&deleted("recorded-1"))), (Vec::<String>::new(), None));
        assert_eq!(fs::read(phone.path("recorded-1.deleted")).unwrap(), newer);
    }

    #[test]
    fn settings_received_are_merged_applied_and_told() {
        let (phone, computer) = (Device::new(1, NOW, &[]), Device::new(2, NOW, &[]));
        assert_eq!(phone.library.document(&Name::Settings), None, "nothing chosen yet");
        let choose = |device: &Device, keep_audio| device.library.choose(Choice { keep_audio: Some(keep_audio) });
        choose(&computer, KeepAudio::Week);
        let chosen = computer.sent(&Name::Settings).unwrap();
        assert_eq!(
            phone.library.receive(chosen.clone(), &Origin::first_sync()),
            Ok(Received { shorter: true, ..Received::default() })
        );
        assert_eq!(phone.told().last(), Some(&Event::Settings { keep_audio: KeepAudio::Week }));
        assert_eq!(phone.sent(&Name::Settings), Some(chosen.clone()));
        let told = phone.told().len();
        assert_eq!(phone.library.receive(chosen, &Origin::first_sync()), Ok(Received::default()));
        assert_eq!(phone.told().len(), told);
        // Chosen on both, the later choice wins.
        choose(&phone, KeepAudio::Day);
        *computer.hour.lock().unwrap() += Duration::minutes(1);
        choose(&computer, KeepAudio::Month);
        let longer = phone.library.receive(computer.sent(&Name::Settings).unwrap(), &Origin::first_sync());
        let conflict = vec![lost(key::KEEP_AUDIO, &computer, &phone)];
        assert_eq!(longer, Ok(Received { conflicts: conflict, ..Received::default() }));
        assert_eq!(phone.told().last(), Some(&Event::Settings { keep_audio: KeepAudio::Month }));
    }

    #[test]
    fn settings_received_over_a_file_this_app_cannot_read_are_refused_and_it_stays_as_it_is() {
        let (phone, computer) = (Device::new(1, NOW, &[]), Device::new(2, NOW, &[]));
        let newer = br#"{"version":99,"keepAudio":"day"}"#;
        fs::write(phone.path("settings"), newer).unwrap();
        computer.library.choose(Choice { keep_audio: Some(KeepAudio::Week) });
        let chosen = computer.sent(&Name::Settings).unwrap();
        assert_eq!(phone.library.receive(chosen, &Origin::first_sync()), Err(LibraryError::Unreadable));
        assert_eq!(fs::read(phone.path("settings")).unwrap(), newer);
        let told = phone.told().len();
        let names = phone.library.names();
        assert_eq!(
            names[names.len() - 3..],
            [Name::Settings, Name::Devices, Name::Organisation],
            "the settings are still listed"
        );
        assert_eq!(phone.told().len(), told);
    }

    pub(super) fn recorded_on_the_phone() -> Meeting {
        Meeting {
            recorded_on: Some(Device::called(1)),
            transcribed_ms: Some(30_000),
            minutes: MinutesState::Writing,
            transcript: vec![line(0, "Bonjour à tous.")],
            ..meeting("recorded-1")
        }
    }

    #[test]
    fn an_audio_erased_elsewhere_closes_the_transcript_of_a_meeting_this_device_still_hears() {
        let phone = Device::new(1, NOW, &[recorded_on_the_phone()]);
        let erased = Meeting { audio_erased_at: Some(NOW), ..recorded_on_the_phone() };
        let received = phone.library.receive(Document::Meeting(erased), &Origin::first_sync()).unwrap();
        assert_eq!(received, Received { erased: true, ours: true, ..Received::default() });
        let closed = phone.library.meeting(&id("recorded-1")).unwrap();
        // What was heard is all it will hold, its minutes are owed, and the closing is this device's own write.
        assert_eq!(
            (closed.transcribed_ms, closed.minutes.clone(), closed.transcript.len()),
            (None, MinutesState::Writing, 1)
        );
        assert_eq!(closed.audio_erased_at, Some(NOW));
        assert_eq!(closed.marks.get(key::RECORDING).map(|mark| mark.device().to_owned()), Some(phone.name()));
        // Said again, it tells nothing more, and wakes nothing.
        let told = phone.told().len();
        let again = Document::Meeting(Meeting { audio_erased_at: Some(NOW), ..recorded_on_the_phone() });
        assert_eq!(phone.library.receive(again, &Origin::first_sync()), Ok(Received::default()));
        assert_eq!(phone.told().len(), told);
    }

    #[test]
    fn an_audio_erased_by_the_device_that_heard_it_changes_nothing_of_the_transcript_of_a_copy() {
        let elsewhere = Meeting { recorded_on: Some(Device::called(2)), ..recorded_on_the_phone() };
        let phone = Device::new(1, NOW, std::slice::from_ref(&elsewhere));
        let erased = Meeting { audio_erased_at: Some(NOW), ..elsewhere };
        let received = phone.library.receive(Document::Meeting(erased), &Origin::first_sync()).unwrap();
        assert_eq!(received, Received { erased: true, ..Received::default() });
        let kept = phone.library.meeting(&id("recorded-1")).unwrap();
        assert_eq!((kept.transcribed_ms, kept.minutes), (Some(30_000), MinutesState::Writing));
    }

    #[test]
    fn a_meeting_that_arrives_erased_or_already_erased_here_does_not_say_it_erased_anything() {
        let erased =
            Meeting { audio_erased_at: Some(NOW), recorded_on: Some(Device::called(2)), ..heard("recorded-1") };
        let phone = Device::new(1, NOW, &[]);
        assert_eq!(
            phone.library.receive(Document::Meeting(erased.clone()), &Origin::first_sync()),
            Ok(Received::default())
        );
        assert_eq!(phone.library.receive(Document::Meeting(erased), &Origin::first_sync()), Ok(Received::default()));
    }

    #[test]
    fn the_clock_moves_with_what_is_received_never_past_a_day_ahead() {
        for (ahead, moved) in [(Duration::hours(2), Duration::hours(2)), (Duration::days(26_663), Duration::DAY)] {
            let phone = Device::new(1, NOW, &[meeting("recorded-1")]);
            let computer = Device::new(2, NOW + ahead, &[meeting("recorded-1")]);
            computer.rename("recorded-1", "Revue");
            phone.library.receive(computer.sent(&named("recorded-1")).unwrap(), &Origin::first_sync()).unwrap();
            phone.check("recorded-1");
            let MinutesState::Written { minutes } = phone.library.meeting(&id("recorded-1")).unwrap().minutes else {
                panic!("not written")
            };
            assert_eq!(minutes.actions[0].marks.ticks().max(), Some(stamp(NOW + moved, 1, "").tick()));
        }
    }

    #[test]
    fn only_a_meeting_written_and_sealed_is_sent() {
        let phone = Device::new(1, NOW, &[meeting("recorded-1")]);
        fs::create_dir(phone.path("recorded-1.notitia.tmp")).unwrap();
        phone.rename("recorded-1", "Revue");
        let written = Meeting { recorded_on: Some(phone.name()), ..meeting("recorded-1") };
        assert_eq!(phone.sent(&named("recorded-1")), Some(Document::Meeting(written)), "as written");
        // Without the key, a meeting in clear never left the device: it is not sent, nor traced when deleted.
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("recorded-1.notitia"), crate::format::encode(&meeting("recorded-1")).unwrap())
            .unwrap();
        let app = Arc::new(App::default());
        let keyless = Library::open_at(folder.path().into(), None, app, Box::new(|| NOW)).unwrap();
        assert_eq!(keyless.document(&named("recorded-1")), None);
        keyless.apply(Change::Delete { meetings: vec![id("recorded-1")] });
        let left: Vec<_> = fs::read_dir(folder.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert!(left.iter().all(|name| !name.to_string_lossy().starts_with("recorded-1")));
    }

    // Killed between the trace and the file: deleted all the same, never sent as a meeting.
    #[test]
    fn a_deletion_left_half_done_is_finished_at_launch_and_sends_its_trace() {
        let phone = Device::new(1, NOW, &[heard("recorded-1"), meeting("recorded-2")]);
        let store = Store::open(phone.folder.path().into(), Some(sealing(1))).unwrap();
        let trace = Trace::of(&heard("recorded-1"), stamp(NOW, 0, &phone.name()));
        store.keep_trace(&id("recorded-1"), &trace).unwrap();
        let phone = phone.relaunched();
        assert_eq!(phone.ids(), ["recorded-2"]);
        assert!(!phone.path("recorded-1.notitia").exists());
        assert_eq!(
            phone.library.names(),
            [named("recorded-2"), deleted("recorded-1"), Name::Settings, Name::Devices, Name::Organisation]
        );
        assert_eq!(phone.sent(&deleted("recorded-1")), Some(Document::Deleted { meeting: id("recorded-1"), trace }));
    }

    fn organise(device: &Device, change: serde_json::Value) -> Result<Vec<MeetingId>, OrganiseError> {
        device.library.organise(serde_json::from_value::<Organise>(change).unwrap())
    }

    // How the meetings are filed, as the app last heard it.
    fn filing(device: &Device) -> serde_json::Value {
        let told = device.told();
        let last = told.iter().rev().find_map(|event| match event {
            Event::Organisation(filing) => Some(filing.clone()),
            _ => None,
        });
        serde_json::to_value(last.unwrap()).unwrap()
    }

    #[test]
    fn how_the_user_files_a_meeting_is_written_sealed_told_and_read_back_at_launch() {
        let phone = Device::new(1, NOW, &[meeting("recorded-1")]);
        assert_eq!(filing(&phone), json!({"folders": [], "meetings": {}, "writable": true}));
        organise(&phone, json!({"type": "createFolder", "name": "Confidentiel RH"})).unwrap();
        organise(&phone, json!({"type": "pin", "meeting": "recorded-1", "on": true})).unwrap();
        let invalid = Err(OrganiseError::Invalid);
        assert_eq!(organise(&phone, json!({"type": "pin", "meeting": "recorded-9", "on": true})), invalid);
        assert_eq!(organise(&phone, json!({"type": "createFolder", "name": "confidentiel rh"})), invalid);
        let on_disk = fs::read(phone.path("organisation")).unwrap();
        assert!(!on_disk.windows(12).any(|bytes| bytes == b"Confidentiel"), "sealed");
        assert_eq!(filing(&phone)["meetings"], json!({"recorded-1": {"pinned": true}}));
        let told = filing(&phone);
        let phone = phone.relaunched();
        assert_eq!(filing(&phone), told);
        assert_eq!(phone.sent(&Name::Organisation).map(|document| document.name()), Some(Name::Organisation));
    }

    #[test]
    fn without_the_key_of_the_app_nothing_is_filed() {
        let folder = tempfile::tempdir().unwrap();
        let app = Arc::new(App::default());
        let keyless = Library::open_at(folder.path().into(), None, app.clone(), Box::new(|| NOW)).unwrap();
        let change = serde_json::from_value(json!({"type": "createFolder", "name": "Clients"})).unwrap();
        assert_eq!(keyless.organise(change), Err(OrganiseError::Locked));
        let told = app.0.lock().unwrap().clone();
        let last = told.iter().rev().find_map(|event| match event {
            Event::Organisation(filing) => Some(serde_json::to_value(filing).unwrap()),
            _ => None,
        });
        assert_eq!(last.unwrap()["writable"], false);
        assert_eq!(keyless.document(&Name::Organisation), None);
        assert!(!folder.path().join("organisation").exists());
    }

    #[test]
    fn a_meeting_deleted_here_or_by_a_trace_takes_how_it_was_filed_with_it() {
        let phone = Device::new(1, NOW, &[meeting("recorded-1"), meeting("recorded-2")]);
        let computer = Device::new(2, NOW, &[meeting("recorded-1"), meeting("recorded-2")]);
        organise(&phone, json!({"type": "pin", "meeting": "recorded-1", "on": true})).unwrap();
        organise(&phone, json!({"type": "pin", "meeting": "recorded-2", "on": true})).unwrap();
        phone.delete("recorded-1");
        assert_eq!(filing(&phone)["meetings"], json!({"recorded-2": {"pinned": true}}));
        computer.delete("recorded-2");
        phone.library.receive(computer.sent(&deleted("recorded-2")).unwrap(), &Origin::first_sync()).unwrap();
        assert_eq!(filing(&phone)["meetings"], json!({}));
        assert_eq!(phone.sent(&Name::Organisation), None, "emptied, as a device that never filed anything");
    }

    #[test]
    fn the_organisation_received_is_merged_and_what_a_meeting_lost_is_noted_on_it() {
        let phone = Device::new(1, NOW, &[meeting("recorded-1")]);
        let computer = Device::new(2, NOW, &[meeting("recorded-1")]);
        organise(&phone, json!({"type": "tags", "meeting": "recorded-1", "tags": ["RH"]})).unwrap();
        organise(&phone, json!({"type": "pin", "meeting": "recorded-1", "on": true})).unwrap();
        *computer.hour.lock().unwrap() = NOW + Duration::minutes(1);
        organise(&computer, json!({"type": "tags", "meeting": "recorded-1", "tags": ["Budget"]})).unwrap();
        organise(&computer, json!({"type": "createFolder", "name": "Clients"})).unwrap();
        let received =
            phone.library.receive(computer.sent(&Name::Organisation).unwrap(), &Origin::first_sync()).unwrap();
        assert_eq!(received.filed, [(id("recorded-1"), lost(key::TAGS, &computer, &phone))]);
        assert!(received.conflicts.is_empty());
        let shown = filing(&phone);
        assert_eq!(shown["meetings"]["recorded-1"], json!({"pinned": true, "tags": ["Budget"]}));
        assert_eq!(shown["folders"][0]["name"], "Clients");
        let told = phone.told();
        let noted = told.iter().rev().find_map(|event| match event {
            Event::Conflicts { meetings } => Some(serde_json::to_value(meetings).unwrap()),
            _ => None,
        });
        let noted = noted.unwrap();
        let line = &noted[0]["lines"][0];
        assert_eq!(
            (noted[0]["meeting"].clone(), line["subject"].clone()),
            (json!("recorded-1"), json!({"of": "tags"}))
        );
        // Received again, it tells and changes nothing.
        let before = phone.told().len();
        let again = phone.library.receive(computer.sent(&Name::Organisation).unwrap(), &Origin::first_sync()).unwrap();
        assert!(again.filed.is_empty());
        assert_eq!(phone.told().len(), before);
    }

    #[test]
    fn the_file_the_computer_kept_is_taken_once_with_what_the_user_retyped() {
        const BEFORE: &[u8] = include_bytes!("../../tests/fixtures/desktop-organisation-v1.json");
        let computer = Device::new(2, NOW, &[meeting("recorded-1"), meeting("recorded-2")]);
        computer.library.take_organisation(BEFORE).unwrap();
        let shown = filing(&computer);
        assert_eq!(shown["folders"].as_array().unwrap().len(), 2);
        let filed = json!({"pinned": true, "folder": "3f9a1c2b4d5e6f70", "tags": ["budget", "RH"]});
        assert_eq!(shown["meetings"]["recorded-1"], filed);
        assert_eq!(shown["meetings"]["recorded-2"], json!({"trashedAt": "2027-01-15T08:00:00Z"}));
        let edited = computer.library.meeting(&id("recorded-1")).unwrap().edited;
        assert_eq!(edited.summary.as_deref(), Some("Point sur la démo, corrigé à la main."));
        assert_eq!(edited.decisions, Some(vec!["La démo a lieu le 16 novembre.".to_owned()]));
        assert_eq!(edited.lines[&0], "Bonjour à toutes et à tous.");

        // Taken again after the user changed it, it changes nothing.
        let summary = Edit::RetypeSummary { text: None };
        computer.apply(Change::Edit { meeting: id("recorded-1"), edit: summary });
        let before = computer.told().len();
        computer.library.take_organisation(BEFORE).unwrap();
        assert_eq!(computer.told().len(), before);
        assert_eq!(computer.library.meeting(&id("recorded-1")).unwrap().edited.summary, None);
        assert_eq!(computer.library.take_organisation(b"not json"), Err(OrganiseError::Invalid));
    }
}
