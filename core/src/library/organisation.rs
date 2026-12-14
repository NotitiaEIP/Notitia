use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::MutexGuard;

use serde::{Deserialize, Serialize};
use time::{Duration, UtcDateTime};

use super::link::Received;
use super::pairing::Access;
use super::store::{Decoded, Found};
use super::{Event, Library, LibraryError, lock};
use crate::format::versioned;
use crate::meeting::merge::{Conflict, Merger};
use crate::meeting::register::Version;
use crate::meeting::{Change, Edit, Extra, Marks, MeetingId, Stamp, instant, key};
use crate::secret::random;

// How the user files their meetings: folders, pins, tags and the trash (docs/adr/0020-lien-entre-appareils.md, rule
// 39). One document the user's own devices share, apart from the meetings: a meeting given to someone else never
// carries how its sender filed it. Sealed, as it holds the names the user typed.
const VERSION: u32 = 1;
pub(crate) const TRASH_DAYS: i64 = 30;
const LONGEST_NAME: usize = 60;
const LONGEST_TAG: usize = 30;
const MOST_TAGS: usize = 12;
const MOST_FOLDERS: usize = 200;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Folder {
    pub name: String,
    #[serde(default, skip_serializing_if = "Marks::is_empty")]
    pub marks: Marks,
    #[serde(flatten)]
    pub extra: Extra,
}

// A folder the user deleted: gone for good, whatever any device renames later.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Gone {
    #[serde(with = "instant")]
    pub at: UtcDateTime,
    #[serde(flatten)]
    pub extra: Extra,
}

// How one meeting is filed. Kept with its marks once written, plain or not: a pin taken off must win over the pin.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(rename_all = "camelCase")]
pub(crate) struct Filed {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, with = "instant::option", skip_serializing_if = "Option::is_none")]
    pub trashed_at: Option<UtcDateTime>,
    #[serde(default, skip_serializing_if = "Marks::is_empty")]
    pub marks: Marks,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Organisation {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folders: BTreeMap<String, Folder>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gone: BTreeMap<String, Gone>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meetings: BTreeMap<MeetingId, Filed>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// What an app asks of the organisation: `{"type":"organise","change":{"type":"pin",...}}`.
/// tests/fixtures/bridge/organisation.json holds one of each kind.
#[derive(Deserialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Organise {
    Pin { meeting: MeetingId, on: bool },
    MoveToFolder { meeting: MeetingId, folder: Option<String> },
    Tags { meeting: MeetingId, tags: Vec<String> },
    // Trashed twice, a meeting keeps its first date: its thirty days do not start again.
    Trash { meetings: Vec<MeetingId> },
    Restore { meetings: Vec<MeetingId> },
    // Deleted for good, only from the trash: what the user has not thrown away is never deleted by this. Without a list,
    // the whole trash.
    Purge { meetings: Option<Vec<MeetingId>> },
    CreateFolder { name: String },
    RenameFolder { folder: String, name: String },
    // Its meetings are left as they are: a folder that is gone files nothing.
    DeleteFolder { folder: String },
}

impl Organise {
    // The meetings it files, which must be kept here: a meeting this device does not hold is filed by none of its
    // windows.
    pub(crate) fn filing(&self) -> &[MeetingId] {
        match self {
            Organise::Pin { meeting, .. } | Organise::MoveToFolder { meeting, .. } | Organise::Tags { meeting, .. } => {
                std::slice::from_ref(meeting)
            }
            Organise::Trash { meetings } => meetings,
            _ => &[],
        }
    }
}

/// Why a change to the organisation was refused. Never a word of it (product rule 1).
#[derive(Debug, PartialEq)]
pub enum OrganiseError {
    // Not a change to make: a blank name, a folder that is not there, a meeting not kept here. A fault of the app.
    Invalid,
    // No key of the app, or a file this app cannot read now or written by a newer one: nothing is written.
    Locked,
    // The disk or the system refused.
    Failed,
}

// As the app reads it: the folders by name, and how each meeting is filed, a folder that is gone left out.
#[derive(Serialize)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
pub struct Filing {
    folders: Vec<Shelf>,
    meetings: BTreeMap<MeetingId, Shown>,
    // false while nothing can be written: no key, or a file this app cannot read.
    writable: bool,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
struct Shelf {
    id: String,
    name: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(Clone, Debug, PartialEq))]
#[serde(rename_all = "camelCase")]
struct Shown {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pinned: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(with = "instant::option", skip_serializing_if = "Option::is_none")]
    trashed_at: Option<UtcDateTime>,
}

fn named(name: &str, longest: usize) -> Result<String, OrganiseError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > longest || name.chars().any(char::is_control) {
        return Err(OrganiseError::Invalid);
    }
    Ok(name.to_owned())
}

// The value `key` of `marks` written here, if it changes: a change that changes nothing marks nothing.
fn write<T: PartialEq>(slot: &mut T, marks: &mut Marks, key: &str, stamp: &Stamp, value: T) {
    if *slot != value {
        *slot = value;
        marks.wrote(key, stamp);
    }
}

impl Organisation {
    // What the change asks of the core, which alone deletes a meeting: those to delete for good. `stamp` dates what it
    // writes, `now` is when a meeting goes to the trash.
    pub(super) fn apply(
        &mut self,
        change: Organise,
        stamp: &Stamp,
        now: UtcDateTime,
    ) -> Result<Vec<MeetingId>, OrganiseError> {
        match change {
            Organise::Pin { meeting, on } => {
                let filed = self.meetings.entry(meeting).or_default();
                write(&mut filed.pinned, &mut filed.marks, key::PINNED, stamp, on);
            }
            Organise::MoveToFolder { meeting, folder } => {
                if folder.as_ref().is_some_and(|folder| !self.folders.contains_key(folder)) {
                    return Err(OrganiseError::Invalid);
                }
                let filed = self.meetings.entry(meeting).or_default();
                write(&mut filed.folder, &mut filed.marks, key::FOLDER, stamp, folder);
            }
            Organise::Tags { meeting, tags } => {
                let mut seen = BTreeSet::new();
                let mut kept = Vec::new();
                for tag in tags {
                    let tag = named(&tag, LONGEST_TAG)?;
                    if seen.insert(tag.to_lowercase()) {
                        kept.push(tag);
                    }
                }
                if kept.len() > MOST_TAGS {
                    return Err(OrganiseError::Invalid);
                }
                let filed = self.meetings.entry(meeting).or_default();
                write(&mut filed.tags, &mut filed.marks, key::TAGS, stamp, kept);
            }
            Organise::Trash { meetings } => {
                for meeting in meetings {
                    let filed = self.meetings.entry(meeting).or_default();
                    if filed.trashed_at.is_none() {
                        write(&mut filed.trashed_at, &mut filed.marks, key::TRASHED, stamp, Some(now));
                    }
                }
            }
            Organise::Restore { meetings } => {
                for meeting in meetings {
                    if let Some(filed) = self.meetings.get_mut(&meeting) {
                        write(&mut filed.trashed_at, &mut filed.marks, key::TRASHED, stamp, None);
                    }
                }
            }
            Organise::Purge { meetings } => {
                let trashed = |id: &MeetingId| self.meetings.get(id).is_some_and(|filed| filed.trashed_at.is_some());
                let purged = match meetings {
                    Some(meetings) => meetings.into_iter().filter(|id| trashed(id)).collect(),
                    None => self.trashed().cloned().collect(),
                };
                return Ok(purged);
            }
            Organise::CreateFolder { name } => {
                let name = named(&name, LONGEST_NAME)?;
                if self.folders.len() >= MOST_FOLDERS || self.names(&name, None) {
                    return Err(OrganiseError::Invalid);
                }
                let id: String = random::<8>()
                    .map_err(|_| OrganiseError::Failed)?
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                let mut marks = Marks::default();
                marks.wrote(key::NAME, stamp);
                self.folders.insert(id, Folder { name, marks, extra: Extra::new() });
            }
            Organise::RenameFolder { folder, name } => {
                let name = named(&name, LONGEST_NAME)?;
                if self.names(&name, Some(&folder)) {
                    return Err(OrganiseError::Invalid);
                }
                let held = self.folders.get_mut(&folder).ok_or(OrganiseError::Invalid)?;
                write(&mut held.name, &mut held.marks, key::NAME, stamp, name);
            }
            Organise::DeleteFolder { folder } => {
                if self.folders.remove(&folder).is_none() {
                    return Err(OrganiseError::Invalid);
                }
                self.gone.insert(folder, Gone { at: now, extra: Extra::new() });
            }
        }
        // A meeting never written stays out: only a value marked has anything to say to another device.
        self.meetings.retain(|_, filed| !filed.marks.is_empty());
        Ok(Vec::new())
    }

    // Whether another folder than `but` has this name, whatever its case.
    fn names(&self, name: &str, but: Option<&String>) -> bool {
        let name = name.to_lowercase();
        self.folders.iter().any(|(id, folder)| Some(id) != but && folder.name.to_lowercase() == name)
    }

    pub(super) fn trashed(&self) -> impl Iterator<Item = &MeetingId> {
        self.meetings.iter().filter(|(_, filed)| filed.trashed_at.is_some()).map(|(id, _)| id)
    }

    // The meetings thirty days in the trash that `device` threw away: only it deletes them, so that a device whose
    // clock is set in 2099 empties no other device's trash.
    pub(super) fn due(&self, now: UtcDateTime, device: &str) -> Vec<MeetingId> {
        let aged = |at: UtcDateTime| now - at >= Duration::days(TRASH_DAYS);
        let thrown_here = |filed: &Filed| filed.marks.get(key::TRASHED).is_some_and(|mark| mark.device() == device);
        let due = self.meetings.iter().filter(|(_, filed)| filed.trashed_at.is_some_and(aged) && thrown_here(filed));
        due.map(|(id, _)| id.clone()).collect()
    }

    // The meetings deleted for good take how they were filed with them: every device holds their trace, so every
    // device ends with the same.
    pub(super) fn forget(&mut self, deleted: impl Fn(&MeetingId) -> bool) -> bool {
        let before = self.meetings.len();
        self.meetings.retain(|id, _| !deleted(id));
        self.meetings.len() != before
    }

    pub(super) fn ticks(&self) -> impl Iterator<Item = u64> + '_ {
        let folders = self.folders.values().flat_map(|folder| folder.marks.ticks());
        folders.chain(self.meetings.values().flat_map(|filed| filed.marks.ticks()))
    }

    pub(super) fn shown(&self, writable: bool) -> Filing {
        let mut folders: Vec<Shelf> =
            self.folders.iter().map(|(id, folder)| Shelf { id: id.clone(), name: folder.name.clone() }).collect();
        folders.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.id.cmp(&b.id)));
        let meetings = self.meetings.iter().filter_map(|(id, filed)| {
            let shown = Shown {
                pinned: filed.pinned,
                folder: filed.folder.clone().filter(|folder| self.folders.contains_key(folder)),
                tags: filed.tags.clone(),
                trashed_at: filed.trashed_at,
            };
            let plain = !shown.pinned && shown.folder.is_none() && shown.tags.is_empty() && shown.trashed_at.is_none();
            (!plain).then(|| (id.clone(), shown))
        });
        Filing { folders, meetings: meetings.collect(), writable }
    }

    // A folder is never both there and gone: such a document is not read.
    fn is_sound(&self) -> bool {
        self.folders.keys().all(|id| !self.gone.contains_key(id))
    }
}

pub(super) fn decode(bytes: &[u8]) -> Decoded<Organisation> {
    Decoded::of(bytes, VERSION, |bytes| {
        versioned::decode::<Organisation>(bytes, VERSION).filter(Organisation::is_sound)
    })
}

pub(super) fn encode(organisation: &Organisation) -> Option<Vec<u8>> {
    versioned::encode(organisation, VERSION)
}

// Two devices' documents as one, whatever the order they meet in. What a meeting lost is told with the meeting, so that
// it is shown on it as any other value of it (US-103).
pub(super) struct Joined {
    pub organisation: Organisation,
    pub filed: Vec<(MeetingId, Conflict)>,
    pub conflicts: Vec<Conflict>,
}

pub(super) fn merge(a: Organisation, b: Organisation) -> Joined {
    let mut merger = Merger::default();
    // Deleting a folder wins and never ends, as forgetting a device does: a rename made elsewhere does not bring it back.
    let mut gone = a.gone;
    for (id, other) in b.gone {
        let joined = match gone.remove(&id) {
            Some(here) => {
                let (extra, _) = merger.keyed(
                    &format!("gone/{id}/"),
                    (here.extra, Marks::default()),
                    (other.extra, Marks::default()),
                );
                Gone { at: here.at.min(other.at), extra }
            }
            None => other,
        };
        gone.insert(id, joined);
    }
    let (mut folders, mut other_folders) = (a.folders, b.folders);
    for folders in [&mut folders, &mut other_folders] {
        folders.retain(|id, _| !gone.contains_key(id));
    }
    for (id, other) in other_folders {
        let joined = match folders.remove(&id) {
            Some(here) => join_folder(&id, here, other, &mut merger),
            None => other,
        };
        folders.insert(id, joined);
    }
    let mut filed = Vec::new();
    let mut meetings = a.meetings;
    for (id, other) in b.meetings {
        let joined = match meetings.remove(&id) {
            Some(here) => {
                let mut own = Merger::default();
                let joined = join_filed(here, other, &mut own);
                filed.extend(own.conflicts().into_iter().map(|conflict| (id.clone(), conflict)));
                joined
            }
            None => other,
        };
        meetings.insert(id, joined);
    }
    let (extra, _) = merger.keyed("", (a.extra, Marks::default()), (b.extra, Marks::default()));
    let organisation = Organisation { folders, gone, meetings, extra };
    Joined { organisation, filed, conflicts: merger.conflicts() }
}

fn join_folder(id: &str, a: Folder, b: Folder, merger: &mut Merger) -> Folder {
    let (mut marks_a, mut marks_b) = (a.marks, b.marks);
    let name = merger.register(
        format_args!("folders/{id}/{}", key::NAME),
        Version { value: a.name, mark: marks_a.take(key::NAME) },
        Version { value: b.name, mark: marks_b.take(key::NAME) },
    );
    let (extra, mut marks) = merger.keyed(&format!("folders/{id}/"), (a.extra, marks_a), (b.extra, marks_b));
    marks.put(key::NAME, name.mark);
    Folder { name: name.value, marks, extra }
}

// Each value a register, named as for a meeting. Two devices that trashed the same meeting are no conflict: the trash
// is what both wanted, and the later write keeps its date.
fn join_filed(a: Filed, b: Filed, merger: &mut Merger) -> Filed {
    let (mut marks_a, mut marks_b) = (a.marks, b.marks);
    let pinned = merger.register(
        key::PINNED,
        Version { value: a.pinned, mark: marks_a.take(key::PINNED) },
        Version { value: b.pinned, mark: marks_b.take(key::PINNED) },
    );
    let folder = merger.register(
        key::FOLDER,
        Version { value: a.folder, mark: marks_a.take(key::FOLDER) },
        Version { value: b.folder, mark: marks_b.take(key::FOLDER) },
    );
    let tags = merger.register(
        key::TAGS,
        Version { value: a.tags, mark: marks_a.take(key::TAGS) },
        Version { value: b.tags, mark: marks_b.take(key::TAGS) },
    );
    let (trashed_a, trashed_b) = (marks_a.take(key::TRASHED), marks_b.take(key::TRASHED));
    let trashed = merger.register(
        key::TRASHED,
        Version { value: a.trashed_at.is_some(), mark: trashed_a.clone() },
        Version { value: b.trashed_at.is_some(), mark: trashed_b.clone() },
    );
    // The date of the same write that won, by the same order: its conflicts were told above.
    let nanos = |at: Option<UtcDateTime>| at.map(UtcDateTime::unix_timestamp_nanos);
    let dated = Merger::default().register(
        key::TRASHED,
        Version { value: nanos(a.trashed_at), mark: trashed_a },
        Version { value: nanos(b.trashed_at), mark: trashed_b },
    );
    let won = [a.trashed_at, b.trashed_at].into_iter().find(|at| at.is_some() && nanos(*at) == dated.value);
    let trashed_at = trashed.value.then(|| won.flatten().or(a.trashed_at.max(b.trashed_at))).flatten();
    let (extra, mut marks) = merger.keyed("", (a.extra, marks_a), (b.extra, marks_b));
    marks.put(key::PINNED, pinned.mark);
    marks.put(key::FOLDER, folder.mark);
    marks.put(key::TAGS, tags.mark);
    marks.put(key::TRASHED, trashed.mark);
    Filed { pinned: pinned.value, folder: folder.value, tags: tags.value, trashed_at, marks, extra }
}

// The document as it stands in memory, which the file follows.
pub(super) struct Kept {
    pub organisation: Organisation,
    // The file is behind: a full disk, say. Written again at the next tidy-up.
    pub unwritten: bool,
    pub access: Access,
}

impl Kept {
    // What the file says. One that does not open, sealed by a key that was lost or damaged, is replaced, as the devices
    // are: it would otherwise lock the user's folders for good.
    pub(super) fn read(found: io::Result<Found<Organisation>>) -> Self {
        let (organisation, access) = match found {
            Ok(Found::Read(organisation)) => (organisation, Access::Open),
            Ok(Found::Absent | Found::Lost) => (Organisation::default(), Access::Open),
            Ok(Found::Foreign) => (Organisation::default(), Access::Newer),
            Err(_) => (Organisation::default(), Access::Unread),
        };
        Self { organisation, unwritten: false, access }
    }

    fn is_open(&self) -> bool {
        self.access == Access::Open
    }
}

// Under `behind`, as every change to the meetings: a meeting deleted meanwhile is not filed, and the events follow the
// order of the changes. Then under its own lock, never with another.
impl Library {
    // Read again first if the last read failed: the key of the app may have come back.
    fn kept_organisation(&self) -> MutexGuard<'_, Kept> {
        let mut kept = lock(&self.organisation);
        if kept.access == Access::Unread {
            *kept = Kept::read(self.store.organisation());
        }
        kept
    }

    // Written before it is kept: a disk that refuses leaves the organisation as it was, and the app is told so. The
    // meetings the change asks to delete for good are returned: the session deletes them, as any deletion.
    pub(crate) fn organise(&self, change: Organise) -> Result<Vec<MeetingId>, OrganiseError> {
        let _changes = lock(&self.behind);
        if change.filing().iter().any(|meeting| !self.keeps(meeting)) {
            return Err(OrganiseError::Invalid);
        }
        let now = self.now();
        let mut kept = self.kept_organisation();
        if !kept.is_open() {
            return Err(OrganiseError::Locked);
        }
        let mut organisation = kept.organisation.clone();
        let purged = organisation.apply(change, &self.stamper.next(now), now)?;
        if organisation != kept.organisation {
            self.store.keep_organisation(&organisation).map_err(|_| OrganiseError::Failed)?;
            kept.organisation = organisation;
            kept.unwritten = false;
            self.tell_organisation(kept);
        }
        Ok(purged)
    }

    // Taken with the meetings deleted for good, here or by a trace received (Library::changing, under `behind`).
    pub(super) fn forget_filed(&self, meetings: &[MeetingId]) {
        let mut kept = self.kept_organisation();
        if kept.is_open() && kept.organisation.forget(|meeting| meetings.contains(meeting)) {
            kept.unwritten = self.store.keep_organisation(&kept.organisation).is_err();
            self.tell_organisation(kept);
        }
    }

    // As a meeting is: merged, what is deleted here dropped, written, then told. A document this app cannot read is never
    // written over. What a meeting lost is noted on it, to be shown with its other conflicts.
    pub(super) fn receive_organisation(&self, received: Organisation) -> Result<Received, LibraryError> {
        let _changes = lock(&self.behind);
        let traced = lock(&self.meetings).traced.clone();
        let mut kept = self.kept_organisation();
        if !kept.is_open() {
            return Err(LibraryError::Unreadable);
        }
        let Joined { mut organisation, filed, conflicts } = merge(kept.organisation.clone(), received);
        organisation.forget(|meeting| traced.contains(meeting));
        if organisation == kept.organisation {
            drop(kept);
        } else {
            kept.unwritten = self.store.keep_organisation(&organisation).is_err();
            kept.organisation = organisation;
            self.tell_organisation(kept);
        }
        let mut by_meeting: BTreeMap<&MeetingId, Vec<Conflict>> = BTreeMap::new();
        for (meeting, conflict) in &filed {
            by_meeting.entry(meeting).or_default().push(conflict.clone());
        }
        for (meeting, conflicts) in by_meeting {
            self.note_conflicts(meeting, &conflicts);
        }
        Ok(Received { conflicts, filed, ..Received::default() })
    }

    // Told once let go, so that the app may read anything back.
    fn tell_organisation(&self, kept: MutexGuard<'_, Kept>) {
        let filing = kept.organisation.shown(kept.is_open());
        drop(kept);
        self.listener.on_event(&Event::Organisation(filing));
    }

    pub(super) fn tell_filing(&self) {
        let _changes = lock(&self.behind);
        self.tell_organisation(self.kept_organisation());
    }

    // The file, if it could not be written when the organisation changed.
    pub(crate) fn keep_organisation(&self) {
        let mut kept = self.kept_organisation();
        if kept.unwritten && kept.is_open() {
            kept.unwritten = self.store.keep_organisation(&kept.organisation).is_err();
        }
    }

    // What has been thirty days in the trash of this device.
    pub(crate) fn due_in_trash(&self) -> Vec<MeetingId> {
        let now = self.now();
        self.kept_organisation().organisation.due(now, self.stamper.device())
    }

    pub(crate) fn trashed(&self) -> BTreeSet<MeetingId> {
        self.kept_organisation().organisation.trashed().cloned().collect()
    }

    // As the link sends it: from its file, never ahead of it.
    // Emptied, as when every meeting filed was deleted, it is a device that never filed anything: otherwise the devices
    // that never wrote one would never hold the same documents as it.
    pub(super) fn organisation_document(&self) -> Option<Organisation> {
        match self.store.organisation() {
            Ok(Found::Read(organisation)) if organisation != Organisation::default() => Some(organisation),
            _ => None,
        }
    }
}

// The file the computer kept before the core held the organisation (desktop/host, its version 1), as its seal opens
// it: tests/fixtures/desktop-organisation-v1.json.
#[derive(Deserialize)]
struct Before {
    #[serde(default)]
    folders: Vec<BeforeFolder>,
    #[serde(default)]
    meetings: BTreeMap<String, BeforeEntry>,
}

#[derive(Deserialize)]
struct BeforeFolder {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BeforeEntry {
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    // Seconds since 1970.
    #[serde(default)]
    trashed_at: Option<i64>,
    #[serde(default)]
    edits: BeforeEdits,
}

#[derive(Default, Deserialize)]
struct BeforeEdits {
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    decisions: Option<Vec<String>>,
    #[serde(default)]
    lines: BTreeMap<String, String>,
}

// Only what no device has written since: taken twice, the file changes nothing, and never what the user changed after.
fn unwritten<T: PartialEq>(slot: &mut T, marks: &mut Marks, key: &str, stamp: &Stamp, value: T) {
    if marks.get(key).is_none() {
        write(slot, marks, key, stamp, value);
    }
}

impl Organisation {
    // The folders keep their identifiers, the trash its dates. What does not fit today's bounds is left.
    fn took(&mut self, before: &Before, stamp: &Stamp, kept: impl Fn(&MeetingId) -> bool) {
        for folder in &before.folders {
            let unknown = !self.folders.contains_key(&folder.id) && !self.gone.contains_key(&folder.id);
            if let Ok(name) = named(&folder.name, LONGEST_NAME)
                && unknown
                && !folder.id.is_empty()
                && self.folders.len() < MOST_FOLDERS
            {
                let mut marks = Marks::default();
                marks.wrote(key::NAME, stamp);
                self.folders.insert(folder.id.clone(), Folder { name, marks, extra: Extra::new() });
            }
        }
        for (id, entry) in &before.meetings {
            let Some(id) = MeetingId::new(id.as_str()).ok().filter(|id| kept(id)) else { continue };
            let folder = entry.folder.clone().filter(|folder| self.folders.contains_key(folder));
            let tags: Vec<String> =
                entry.tags.iter().filter_map(|tag| named(tag, LONGEST_TAG).ok()).take(MOST_TAGS).collect();
            let trashed_at = entry.trashed_at.and_then(|at| UtcDateTime::from_unix_timestamp(at).ok());
            let filed = self.meetings.entry(id).or_default();
            if entry.pinned {
                unwritten(&mut filed.pinned, &mut filed.marks, key::PINNED, stamp, true);
            }
            if folder.is_some() {
                unwritten(&mut filed.folder, &mut filed.marks, key::FOLDER, stamp, folder);
            }
            if !tags.is_empty() {
                unwritten(&mut filed.tags, &mut filed.marks, key::TAGS, stamp, tags);
            }
            if trashed_at.is_some() {
                unwritten(&mut filed.trashed_at, &mut filed.marks, key::TRASHED, stamp, trashed_at);
            }
        }
        self.meetings.retain(|_, filed| !filed.marks.is_empty());
    }
}

impl BeforeEdits {
    // As the core takes them, each the change of a value of its meeting.
    fn edits(&self) -> Vec<Edit> {
        let summary = self.summary.clone().map(|text| Edit::RetypeSummary { text: Some(text) });
        let decisions = self.decisions.clone().map(|decisions| Edit::RetypeDecisions { decisions: Some(decisions) });
        let lines = self.lines.iter().filter_map(|(at_ms, text)| {
            Some(Edit::RetypeLine { at_ms: at_ms.parse().ok()?, text: Some(text.clone()) })
        });
        summary.into_iter().chain(decisions).chain(lines).collect()
    }
}

impl Library {
    /// What the computer kept beside the core before it held the organisation, taken once: the host opens its old file
    /// with its own seal and hands over the JSON. Only what was never written since is taken, so taking it again, after
    /// a launch that could not set the file aside, changes nothing. The app sets the file aside once this is `Ok`.
    pub(crate) fn take_organisation(&self, json: &[u8]) -> Result<(), OrganiseError> {
        let before: Before = serde_json::from_slice(json).map_err(|_| OrganiseError::Invalid)?;
        {
            let _changes = lock(&self.behind);
            let ids: Vec<MeetingId> =
                before.meetings.keys().filter_map(|id| MeetingId::new(id.as_str()).ok()).collect();
            let kept: BTreeSet<MeetingId> = ids.into_iter().filter(|id| self.keeps(id)).collect();
            let now = self.now();
            let mut held = self.kept_organisation();
            if !held.is_open() {
                return Err(OrganiseError::Locked);
            }
            let mut organisation = held.organisation.clone();
            organisation.took(&before, &self.stamper.next(now), |id| kept.contains(id));
            if organisation != held.organisation {
                self.store.keep_organisation(&organisation).map_err(|_| OrganiseError::Failed)?;
                held.organisation = organisation;
                held.unwritten = false;
                self.tell_organisation(held);
            }
        }
        for (id, entry) in &before.meetings {
            let Ok(meeting) = MeetingId::new(id.as_str()) else { continue };
            for edit in entry.edits.edits() {
                let named = edit.key();
                let marked = self.view(|meetings| {
                    meetings.iter().find(|held| held.id == meeting).map(|held| held.marks.get(&named).is_some())
                });
                if marked == Some(false) {
                    self.change(Change::Edit { meeting: meeting.clone(), edit });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use time::macros::utc_datetime;

    use super::*;
    use crate::meeting::stamps::stamp;
    use crate::meeting::testing::id;
    use crate::testing::each_damaged;

    // Two folders, one gone, a meeting pinned and filed, another in the trash: as the first app to file wrote it.
    const V1: &[u8] = include_bytes!("../../tests/fixtures/organisation-v1.json");
    // What the computer kept before the core held the organisation, as its host wrote it.
    const BEFORE: &[u8] = include_bytes!("../../tests/fixtures/desktop-organisation-v1.json");
    const NOW: UtcDateTime = utc_datetime!(2026-12-14 10:00);

    fn at(minute: i64, device: &str) -> Stamp {
        stamp(NOW + Duration::minutes(minute), 0, device)
    }

    fn change(value: Value) -> Organise {
        serde_json::from_value(value).unwrap()
    }

    // Applied by `device`, `minute` minutes after NOW.
    fn by(organisation: &mut Organisation, device: &str, minute: i64, value: Value) -> Vec<MeetingId> {
        organisation.apply(change(value), &at(minute, device), NOW + Duration::minutes(minute)).unwrap()
    }

    fn refused(organisation: &mut Organisation, value: Value) -> OrganiseError {
        let before = organisation.clone();
        let error = organisation.apply(change(value), &at(0, "device-1"), NOW).unwrap_err();
        assert_eq!(*organisation, before, "a refusal changes nothing");
        error
    }

    fn folder(organisation: &Organisation, name: &str) -> String {
        organisation.folders.iter().find(|(_, folder)| folder.name == name).map(|(id, _)| id.clone()).unwrap()
    }

    fn joined(a: &Organisation, b: &Organisation) -> Joined {
        merge(a.clone(), b.clone())
    }

    #[test]
    fn the_witness_of_the_first_version_is_read_and_written_back_to_the_byte() {
        let Decoded::Read(read) = decode(V1) else { panic!("not read") };
        assert_eq!(encode(&read).unwrap(), V1);
        assert_eq!(read.folders["3f9a1c2b4d5e6f70"].name, "Clients");
        assert!(read.gone.contains_key("a1b2c3d4e5f60718"));
        assert!(read.meetings[&id("recorded-1")].pinned);
        assert_eq!(read.meetings[&id("recorded-2")].trashed_at, Some(NOW));
    }

    #[test]
    fn a_newer_version_is_foreign_and_damaged_bytes_never_panic() {
        assert!(matches!(decode(br#"{"version":2}"#), Decoded::Foreign));
        assert!(matches!(
            decode(br#"{"version":1,"folders":{"a":{"name":"x"}},"gone":{"a":{"at":"2026-12-14T10:00:00Z"}}}"#),
            Decoded::Damaged
        ));
        each_damaged(&[V1], 2_000, |bytes| {
            if let Decoded::Read(read) = decode(bytes) {
                assert!(encode(&read).is_some());
            }
        });
    }

    // What the apps send and read, as tests/fixtures/bridge/organisation.json holds it: the event is the witness shown.
    #[test]
    fn the_changes_and_the_event_of_the_bridge_are_the_ones_the_apps_use() {
        let fixture: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/bridge/organisation.json")).unwrap();
        let changes: Vec<Organise> = fixture["requests"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|request| request["type"] == "organise")
            .map(|request| serde_json::from_value(request["change"].clone()).unwrap())
            .collect();
        let meeting = || id("recorded-1");
        let folder = || "3f9a1c2b4d5e6f70".to_owned();
        let expected = [
            Organise::Pin { meeting: meeting(), on: true },
            Organise::MoveToFolder { meeting: meeting(), folder: Some(folder()) },
            Organise::MoveToFolder { meeting: meeting(), folder: None },
            Organise::Tags { meeting: meeting(), tags: vec!["budget".into(), "RH".into()] },
            Organise::Trash { meetings: vec![meeting(), id("recorded-2")] },
            Organise::Restore { meetings: vec![id("recorded-2")] },
            Organise::Purge { meetings: Some(vec![meeting()]) },
            Organise::Purge { meetings: None },
            Organise::CreateFolder { name: "Clients".into() },
            Organise::RenameFolder { folder: folder(), name: "Clients 2027".into() },
            Organise::DeleteFolder { folder: folder() },
        ];
        assert_eq!(changes, expected);
        let Decoded::Read(witness) = decode(V1) else { panic!("not read") };
        let event = serde_json::to_value(Event::Organisation(witness.shown(true))).unwrap();
        assert_eq!(event, fixture["event"]);
    }

    #[test]
    fn a_meeting_is_pinned_tagged_and_filed_each_value_marked() {
        let mut org = Organisation::default();
        by(&mut org, "device-1", 0, json!({"type":"createFolder","name":"  Clients  "}));
        let clients = folder(&org, "Clients");
        by(&mut org, "device-1", 1, json!({"type":"pin","meeting":"recorded-1","on":true}));
        by(&mut org, "device-1", 2, json!({"type":"moveToFolder","meeting":"recorded-1","folder":clients}));
        by(&mut org, "device-1", 3, json!({"type":"tags","meeting":"recorded-1","tags":["budget"," Budget ","RH"]}));
        let filed = &org.meetings[&id("recorded-1")];
        assert!(filed.pinned);
        assert_eq!(filed.folder.as_deref(), Some(clients.as_str()));
        assert_eq!(filed.tags, ["budget", "RH"]);
        let marked: Vec<&String> = filed.marks.keys().collect();
        assert_eq!(marked, [key::FOLDER, key::PINNED, key::TAGS]);
    }

    #[test]
    fn a_change_that_changes_nothing_marks_nothing() {
        let mut org = Organisation::default();
        by(&mut org, "device-1", 0, json!({"type":"pin","meeting":"recorded-1","on":false}));
        by(&mut org, "device-1", 0, json!({"type":"restore","meetings":["recorded-2"]}));
        assert_eq!(org, Organisation::default());
    }

    #[test]
    fn a_blank_name_a_twin_a_folder_not_there_and_too_many_tags_are_refused() {
        let mut org = Organisation::default();
        by(&mut org, "device-1", 0, json!({"type":"createFolder","name":"Clients"}));
        let invalid = OrganiseError::Invalid;
        assert_eq!(refused(&mut org, json!({"type":"createFolder","name":"   "})), invalid);
        assert_eq!(refused(&mut org, json!({"type":"createFolder","name":"clients"})), invalid);
        assert_eq!(refused(&mut org, json!({"type":"createFolder","name":"x".repeat(61)})), invalid);
        assert_eq!(refused(&mut org, json!({"type":"moveToFolder","meeting":"recorded-1","folder":"nope"})), invalid);
        assert_eq!(refused(&mut org, json!({"type":"renameFolder","folder":"nope","name":"Autre"})), invalid);
        assert_eq!(refused(&mut org, json!({"type":"deleteFolder","folder":"nope"})), invalid);
        let tags: Vec<String> = (0..13).map(|n| format!("t{n}")).collect();
        assert_eq!(refused(&mut org, json!({"type":"tags","meeting":"recorded-1","tags":tags})), invalid);
        assert_eq!(refused(&mut org, json!({"type":"tags","meeting":"recorded-1","tags":["x".repeat(31)]})), invalid);
    }

    #[test]
    fn the_trash_keeps_its_first_date_and_purges_only_what_is_in_it() {
        let mut org = Organisation::default();
        by(&mut org, "device-1", 0, json!({"type":"trash","meetings":["recorded-1","recorded-2"]}));
        by(&mut org, "device-1", 5, json!({"type":"trash","meetings":["recorded-1"]}));
        assert_eq!(org.meetings[&id("recorded-1")].trashed_at, Some(NOW));
        by(&mut org, "device-1", 6, json!({"type":"restore","meetings":["recorded-2"]}));
        let purge = json!({"type":"purge","meetings":["recorded-1","recorded-2","recorded-3"]});
        assert_eq!(by(&mut org, "device-1", 7, purge), [id("recorded-1")]);
        assert_eq!(by(&mut org, "device-1", 7, json!({"type":"purge"})), [id("recorded-1")]);
        assert!(org.meetings.contains_key(&id("recorded-1")), "kept until the core says it is gone");
    }

    #[test]
    fn only_the_device_that_trashed_a_meeting_deletes_it_thirty_days_on() {
        let mut org = Organisation::default();
        by(&mut org, "device-1", 0, json!({"type":"trash","meetings":["recorded-1"]}));
        let day = Duration::days(1);
        assert!(org.due(NOW + 29 * day, "device-1").is_empty());
        assert_eq!(org.due(NOW + 30 * day, "device-1"), [id("recorded-1")]);
        assert!(org.due(NOW + 3_000 * day, "device-2").is_empty(), "a clock set in 2099 empties no other trash");
    }

    #[test]
    fn a_folder_deleted_files_nothing_and_its_meetings_are_left_as_they_are() {
        let mut org = Organisation::default();
        by(&mut org, "device-1", 0, json!({"type":"createFolder","name":"Clients"}));
        by(&mut org, "device-1", 0, json!({"type":"createFolder","name":"Achats"}));
        let clients = folder(&org, "Clients");
        by(&mut org, "device-1", 1, json!({"type":"moveToFolder","meeting":"recorded-1","folder":clients}));
        by(&mut org, "device-1", 2, json!({"type":"deleteFolder","folder":clients}));
        assert_eq!(org.meetings[&id("recorded-1")].folder.as_deref(), Some(clients.as_str()));
        assert_eq!(org.gone[&clients].at, NOW + Duration::minutes(2));
        let shown = serde_json::to_value(org.shown(true)).unwrap();
        assert_eq!(shown["folders"].as_array().unwrap().len(), 1);
        assert_eq!(shown["folders"][0]["name"], "Achats", "by name");
        assert_eq!(shown["meetings"], json!({}), "filed in a folder that is gone: plain");
    }

    #[test]
    fn values_written_on_two_sides_are_all_kept_whatever_the_order() {
        let mut phone = Organisation::default();
        let mut computer = Organisation::default();
        by(&mut phone, "device-1", 1, json!({"type":"pin","meeting":"recorded-1","on":true}));
        by(&mut computer, "device-2", 2, json!({"type":"tags","meeting":"recorded-1","tags":["RH"]}));
        by(&mut computer, "device-2", 2, json!({"type":"createFolder","name":"Clients"}));
        let one = joined(&phone, &computer);
        let other = joined(&computer, &phone);
        assert_eq!(one.organisation, other.organisation);
        assert!(one.filed.is_empty() && one.conflicts.is_empty());
        let filed = &one.organisation.meetings[&id("recorded-1")];
        assert!(filed.pinned && filed.tags == ["RH"]);
        assert_eq!(joined(&one.organisation, &one.organisation).organisation, one.organisation, "idempotent");
        assert_eq!(joined(&one.organisation, &phone).organisation, one.organisation);
    }

    #[test]
    fn the_same_value_written_unseen_on_two_sides_keeps_the_latest_and_tells_it_on_its_meeting() {
        let mut phone = Organisation::default();
        let mut computer = Organisation::default();
        by(&mut phone, "device-1", 1, json!({"type":"tags","meeting":"recorded-1","tags":["RH"]}));
        by(&mut computer, "device-2", 2, json!({"type":"tags","meeting":"recorded-1","tags":["Budget"]}));
        let one = joined(&phone, &computer);
        assert_eq!(one.organisation.meetings[&id("recorded-1")].tags, ["Budget"]);
        let conflict = Conflict { what: key::TAGS.into(), kept: "device-2".into(), lost: "device-1".into() };
        assert_eq!(one.filed, [(id("recorded-1"), conflict.clone())]);
        assert_eq!(joined(&computer, &phone).filed, [(id("recorded-1"), conflict)]);
        // Once merged, the value lost is seen: merged again, it tells nothing.
        assert!(joined(&one.organisation, &phone).filed.is_empty());
    }

    #[test]
    fn two_devices_that_trash_a_meeting_are_no_conflict_but_a_restore_unseen_is() {
        let mut phone = Organisation::default();
        let mut computer = Organisation::default();
        by(&mut phone, "device-1", 1, json!({"type":"trash","meetings":["recorded-1"]}));
        by(&mut computer, "device-2", 2, json!({"type":"trash","meetings":["recorded-1"]}));
        let both = joined(&phone, &computer);
        assert!(both.filed.is_empty());
        assert_eq!(both.organisation, joined(&computer, &phone).organisation);
        let filed = &both.organisation.meetings[&id("recorded-1")];
        assert_eq!(filed.trashed_at, Some(NOW + Duration::minutes(2)), "the date of the later write");
        assert_eq!(both.organisation.due(NOW + Duration::days(31), "device-2"), [id("recorded-1")]);
        assert!(both.organisation.due(NOW + Duration::days(31), "device-1").is_empty(), "one device deletes it");

        by(&mut phone, "device-1", 3, json!({"type":"restore","meetings":["recorded-1"]}));
        let restored = joined(&phone, &computer);
        assert_eq!(restored.organisation.meetings[&id("recorded-1")].trashed_at, None);
        let lost = Conflict { what: key::TRASHED.into(), kept: "device-1".into(), lost: "device-2".into() };
        assert_eq!(restored.filed, [(id("recorded-1"), lost)]);
    }

    #[test]
    fn a_folder_deleted_anywhere_stays_deleted_whatever_is_renamed_later() {
        let mut phone = Organisation::default();
        by(&mut phone, "device-1", 0, json!({"type":"createFolder","name":"Clients"}));
        let clients = folder(&phone, "Clients");
        let mut computer = phone.clone();
        by(&mut phone, "device-1", 1, json!({"type":"deleteFolder","folder":clients}));
        by(&mut computer, "device-2", 9, json!({"type":"renameFolder","folder":clients,"name":"Clients 2027"}));
        for both in [joined(&phone, &computer), joined(&computer, &phone)] {
            assert!(both.organisation.folders.is_empty());
            assert!(both.organisation.gone.contains_key(&clients));
        }
    }

    #[test]
    fn a_folder_deleted_on_two_sides_is_gone_since_the_first_whatever_the_order() {
        let mut phone = Organisation::default();
        by(&mut phone, "device-1", 0, json!({"type":"createFolder","name":"Clients"}));
        let clients = folder(&phone, "Clients");
        let mut computer = phone.clone();
        by(&mut phone, "device-1", 1, json!({"type":"deleteFolder","folder":clients}));
        by(&mut computer, "device-2", 5, json!({"type":"deleteFolder","folder":clients}));
        for both in [joined(&phone, &computer), joined(&computer, &phone)] {
            assert_eq!(both.organisation.gone[&clients].at, NOW + Duration::minutes(1));
        }
    }

    #[test]
    fn a_folder_renamed_on_two_sides_unseen_is_a_conflict_of_no_meeting() {
        let mut phone = Organisation::default();
        by(&mut phone, "device-1", 0, json!({"type":"createFolder","name":"Clients"}));
        let clients = folder(&phone, "Clients");
        let mut computer = phone.clone();
        by(&mut phone, "device-1", 1, json!({"type":"renameFolder","folder":clients,"name":"Clientèle"}));
        by(&mut computer, "device-2", 2, json!({"type":"renameFolder","folder":clients,"name":"Clients 2027"}));
        let both = joined(&phone, &computer);
        assert_eq!(both.organisation.folders[&clients].name, "Clients 2027");
        assert!(both.filed.is_empty());
        assert_eq!(both.conflicts.len(), 1);
        assert_eq!(both.conflicts[0].what, format!("folders/{clients}/name"));
    }

    #[test]
    fn what_is_deleted_for_good_is_forgotten() {
        let mut org = Organisation::default();
        by(&mut org, "device-1", 0, json!({"type":"pin","meeting":"recorded-1","on":true}));
        by(&mut org, "device-1", 0, json!({"type":"pin","meeting":"recorded-2","on":true}));
        assert!(org.forget(|meeting| *meeting == id("recorded-1")));
        assert!(!org.forget(|meeting| *meeting == id("recorded-1")));
        assert_eq!(org.meetings.keys().collect::<Vec<_>>(), [&id("recorded-2")]);
    }

    #[test]
    fn the_file_of_the_computer_is_taken_once_keeping_its_folders_and_its_dates() {
        let before: Before = serde_json::from_slice(BEFORE).unwrap();
        let kept = |meeting: &MeetingId| *meeting != id("recorded-9");
        let mut org = Organisation::default();
        org.took(&before, &at(0, "device-2"), kept);
        assert_eq!(org.folders["3f9a1c2b4d5e6f70"].name, "Clients");
        assert_eq!(org.folders["8b7c6d5e4f3a2b1c"].name, "Confidentiel RH");
        let filed = &org.meetings[&id("recorded-1")];
        assert!(filed.pinned);
        assert_eq!(
            (filed.folder.as_deref(), filed.tags.as_slice()),
            (Some("3f9a1c2b4d5e6f70"), &["budget".to_owned(), "RH".to_owned()][..])
        );
        let trashed = utc_datetime!(2027-01-15 08:00);
        assert_eq!(org.meetings[&id("recorded-2")].trashed_at, Some(trashed));
        assert_eq!(org.due(trashed + Duration::days(30), "device-2"), [id("recorded-2")]);
        let edits = before.meetings["recorded-1"].edits.edits();
        assert_eq!(edits.len(), 3);

        // Taken again, it changes nothing, and never what was written after it.
        by(&mut org, "device-2", 1, json!({"type":"pin","meeting":"recorded-1","on":false}));
        let after = org.clone();
        org.took(&before, &at(2, "device-2"), kept);
        assert_eq!(org, after);
    }

    #[test]
    fn the_file_of_the_computer_takes_no_meeting_this_device_does_not_keep() {
        let before: Before = serde_json::from_slice(BEFORE).unwrap();
        let mut org = Organisation::default();
        org.took(&before, &at(0, "device-2"), |_| false);
        assert!(org.meetings.is_empty());
        assert_eq!(org.folders.len(), 2);
    }
}
