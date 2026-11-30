use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::seal::{SALT_BYTES, Seal, SealError};

// What the app keeps about the meetings that the core does not: which are pinned, in which folder, under which tags,
// which are in the trash, and what the user retyped by hand. It lives in a file of its own, sealed under a key drawn
// from the key of the app (product rule 3), beside the meetings and never inside their format: the core, and so the
// phone and the Mac, keep reading the meetings as they were. What the user retyped is laid over the core's text when
// it is shown, and can be put back.

pub const TRASH_DAYS: i64 = 30;
const DAY: i64 = 86_400;
const PURPOSE: &str = "notitia-desktop/organisation";
const ABOUT: &[u8] = b"notitia-desktop/organisation/v1";
const VERSION: u8 = 1;
const LONGEST_NAME: usize = 60;
const MOST_TAGS: usize = 12;
const MOST_DECISIONS: usize = 50;
// Longer than any minutes the core writes: a bound, so a window gone wrong cannot fill the disk.
const LONGEST_TEXT: usize = 20_000;
const MOST_LINES: usize = 20_000;
const MOST_FOLDERS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decisions: Option<Vec<String>>,
    // By the place of the line in the audio, in milliseconds.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lines: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    // Seconds since 1970, when it went to the trash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed_at: Option<i64>,
    #[serde(default)]
    pub edits: Edits,
}

impl Entry {
    fn is_plain(&self) -> bool {
        *self == Entry::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Organisation {
    #[serde(default)]
    pub folders: Vec<Folder>,
    #[serde(default)]
    pub meetings: BTreeMap<String, Entry>,
}

// What the window asks. Meetings are named by the identifiers of the core.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Change {
    Pin { meeting: String, on: bool },
    MoveToFolder { meeting: String, folder: Option<String> },
    Tags { meeting: String, tags: Vec<String> },
    Trash { meetings: Vec<String> },
    Restore { meetings: Vec<String> },
    DeleteForever { meetings: Vec<String> },
    EmptyTrash,
    CreateFolder { name: String },
    RenameFolder { folder: String, name: String },
    DeleteFolder { folder: String },
    // `None` puts back what the core wrote.
    Summary { meeting: String, text: Option<String> },
    Decisions { meeting: String, decisions: Option<Vec<String>> },
    Line { meeting: String, at_ms: u64, text: Option<String> },
}

#[derive(Debug, PartialEq)]
pub enum OrganisationError {
    // Not a change the app knows, or one it must refuse: a fault of the window.
    Invalid,
    // The file cannot be written: no key, or a file that is not this key's and is not to be overwritten.
    Locked,
    Failed,
}

// What a change asks of the core, which alone deletes a meeting.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub delete: Vec<String>,
}

fn clean(text: &str, longest: usize) -> Result<String, OrganisationError> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > longest {
        return Err(OrganisationError::Invalid);
    }
    Ok(text.to_owned())
}

fn text(text: &str) -> Result<String, OrganisationError> {
    if text.chars().count() > LONGEST_TEXT {
        return Err(OrganisationError::Invalid);
    }
    Ok(text.to_owned())
}

fn id(id: &str) -> Result<String, OrganisationError> {
    notitia::MeetingId::new(id).map(|id| id.as_str().to_owned()).map_err(|_| OrganisationError::Invalid)
}

impl Organisation {
    fn entry(&mut self, meeting: &str) -> Result<&mut Entry, OrganisationError> {
        Ok(self.meetings.entry(id(meeting)?).or_default())
    }

    fn tidy(&mut self) {
        self.meetings.retain(|_, entry| !entry.is_plain());
    }

    // `now` in seconds since 1970, handed in: nothing here reads the clock.
    pub fn apply(&mut self, change: Change, now: i64) -> Result<Outcome, OrganisationError> {
        let mut outcome = Outcome::default();
        match change {
            Change::Pin { meeting, on } => self.entry(&meeting)?.pinned = on,
            Change::MoveToFolder { meeting, folder } => {
                if let Some(folder) = &folder
                    && !self.folders.iter().any(|known| &known.id == folder)
                {
                    return Err(OrganisationError::Invalid);
                }
                self.entry(&meeting)?.folder = folder;
            }
            Change::Tags { meeting, tags } => {
                let mut seen = BTreeSet::new();
                let mut kept = Vec::new();
                for tag in tags {
                    let tag = clean(&tag, 30)?;
                    if seen.insert(tag.to_lowercase()) {
                        kept.push(tag);
                    }
                }
                if kept.len() > MOST_TAGS {
                    return Err(OrganisationError::Invalid);
                }
                self.entry(&meeting)?.tags = kept;
            }
            Change::Trash { meetings } => {
                for meeting in meetings {
                    self.entry(&meeting)?.trashed_at.get_or_insert(now);
                }
            }
            Change::Restore { meetings } => {
                for meeting in meetings {
                    self.entry(&meeting)?.trashed_at = None;
                }
            }
            Change::DeleteForever { meetings } => {
                // Only from the trash: what the user has not thrown away is never deleted by this.
                for meeting in meetings {
                    let meeting = id(&meeting)?;
                    if self.meetings.get(&meeting).is_some_and(|entry| entry.trashed_at.is_some()) {
                        outcome.delete.push(meeting);
                    }
                }
            }
            Change::EmptyTrash => {
                outcome.delete = self
                    .meetings
                    .iter()
                    .filter(|(_, entry)| entry.trashed_at.is_some())
                    .map(|(id, _)| id.clone())
                    .collect();
            }
            Change::CreateFolder { name } => {
                let name = clean(&name, LONGEST_NAME)?;
                if self.folders.len() >= MOST_FOLDERS
                    || self.folders.iter().any(|f| f.name.to_lowercase() == name.to_lowercase())
                {
                    return Err(OrganisationError::Invalid);
                }
                let mut bytes = [0_u8; 8];
                getrandom::fill(&mut bytes).map_err(|_| OrganisationError::Failed)?;
                let id = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
                self.folders.push(Folder { id, name });
            }
            Change::RenameFolder { folder, name } => {
                let name = clean(&name, LONGEST_NAME)?;
                if self.folders.iter().any(|f| f.id != folder && f.name.to_lowercase() == name.to_lowercase()) {
                    return Err(OrganisationError::Invalid);
                }
                self.folders.iter_mut().find(|f| f.id == folder).ok_or(OrganisationError::Invalid)?.name = name;
            }
            Change::DeleteFolder { folder } => {
                if !self.folders.iter().any(|f| f.id == folder) {
                    return Err(OrganisationError::Invalid);
                }
                self.folders.retain(|f| f.id != folder);
                for entry in self.meetings.values_mut().filter(|entry| entry.folder.as_deref() == Some(folder.as_str()))
                {
                    entry.folder = None;
                }
            }
            Change::Summary { meeting, text: edited } => {
                self.entry(&meeting)?.edits.summary = edited.as_deref().map(text).transpose()?;
            }
            Change::Decisions { meeting, decisions } => {
                let decisions = decisions
                    .map(|all| {
                        if all.len() > MOST_DECISIONS {
                            return Err(OrganisationError::Invalid);
                        }
                        all.iter().map(|decision| clean(decision, LONGEST_TEXT)).collect::<Result<Vec<_>, _>>()
                    })
                    .transpose()?;
                self.entry(&meeting)?.edits.decisions = decisions;
            }
            Change::Line { meeting, at_ms, text: edited } => {
                let edited = edited.as_deref().map(text).transpose()?;
                let entry = self.entry(&meeting)?;
                match edited {
                    Some(edited) => {
                        if entry.edits.lines.len() >= MOST_LINES {
                            return Err(OrganisationError::Invalid);
                        }
                        entry.edits.lines.insert(at_ms.to_string(), edited);
                    }
                    None => {
                        entry.edits.lines.remove(&at_ms.to_string());
                    }
                }
            }
        }
        self.tidy();
        Ok(outcome)
    }

    // The meetings that have been in the trash for thirty days: the core deletes them, audio included.
    pub fn due(&self, now: i64) -> Vec<String> {
        let due = |at: i64| now.saturating_sub(at) >= TRASH_DAYS * DAY;
        self.meetings.iter().filter(|(_, entry)| entry.trashed_at.is_some_and(due)).map(|(id, _)| id.clone()).collect()
    }

    // The core has deleted these: nothing is kept about them.
    pub fn forget(&mut self, meetings: &[String]) -> bool {
        let before = self.meetings.len();
        self.meetings.retain(|id, _| !meetings.contains(id));
        self.meetings.len() != before
    }

    // As the window receives it.
    pub fn event(&self, writable: bool) -> String {
        let mut event = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Value::Object(map) = &mut event {
            map.insert("type".into(), "organisation".into());
            map.insert("writable".into(), writable.into());
        }
        event.to_string()
    }
}

// The file, sealed, and what is known of it.
pub struct Store {
    pub organisation: Organisation,
    file: Option<Sealed>,
}

struct Sealed {
    path: PathBuf,
    seal: Seal,
    salt: [u8; SALT_BYTES],
}

impl Store {
    // Without the key of the app nothing can be read or written: what the window shows is empty and its changes are
    // refused, as recording is. A file that does not open with this key is left as it is, never overwritten: the key
    // that comes back would open it.
    pub fn open(path: &Path, app_key: Option<&[u8; 32]>) -> Self {
        let none = Store { organisation: Organisation::default(), file: None };
        let Some(app_key) = app_key else { return none };
        let bytes = match fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return none,
        };
        let Some(bytes) = bytes else {
            let mut salt = [0_u8; SALT_BYTES];
            if getrandom::fill(&mut salt).is_err() {
                return none;
            }
            let Ok(seal) = Seal::derive(app_key, PURPOSE, &salt) else { return none };
            return Store {
                organisation: Organisation::default(),
                file: Some(Sealed { path: path.to_path_buf(), seal, salt }),
            };
        };
        let opened = (|| {
            let (version, rest) = bytes.split_first()?;
            if *version != VERSION || rest.len() < SALT_BYTES {
                return None;
            }
            let (salt, sealed) = rest.split_at(SALT_BYTES);
            let salt: [u8; SALT_BYTES] = salt.try_into().ok()?;
            let seal = Seal::derive(app_key, PURPOSE, &salt).ok()?;
            let clear = seal.open(ABOUT, sealed).ok()?;
            let organisation: Organisation = serde_json::from_slice(&clear).ok()?;
            Some(Store { organisation, file: Some(Sealed { path: path.to_path_buf(), seal, salt }) })
        })();
        opened.unwrap_or(none)
    }

    pub fn writable(&self) -> bool {
        self.file.is_some()
    }

    // The change is written before it is kept: a disk that refuses leaves the organisation as it was.
    pub fn apply(&mut self, change: Change, now: i64) -> Result<Outcome, OrganisationError> {
        let file = self.file.as_ref().ok_or(OrganisationError::Locked)?;
        let mut next = self.organisation.clone();
        let outcome = next.apply(change, now)?;
        file.write(&next)?;
        self.organisation = next;
        Ok(outcome)
    }

    pub fn forget(&mut self, meetings: &[String]) -> Result<bool, OrganisationError> {
        let file = self.file.as_ref().ok_or(OrganisationError::Locked)?;
        let mut next = self.organisation.clone();
        if !next.forget(meetings) {
            return Ok(false);
        }
        file.write(&next)?;
        self.organisation = next;
        Ok(true)
    }

    pub fn event(&self) -> String {
        self.organisation.event(self.writable())
    }
}

impl Sealed {
    // Durable before it is used: a temporary file, synced, then renamed over the old one.
    fn write(&self, organisation: &Organisation) -> Result<(), OrganisationError> {
        let clear = serde_json::to_vec(organisation).map_err(|_| OrganisationError::Failed)?;
        let sealed = self.seal.seal(ABOUT, &clear).map_err(|error: SealError| match error {
            SealError::NoRandom | SealError::Forged => OrganisationError::Failed,
        })?;
        let bytes = [&[VERSION][..], &self.salt, &sealed].concat();
        let temporary = self.path.with_extension("seal.tmp");
        let written = (|| {
            let mut file = fs::File::create(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(&temporary, &self.path)
        })();
        written.map_err(|_| OrganisationError::Failed)
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    const NOW: i64 = 1_800_000_000;
    const A: &str = "meeting-a";
    const B: &str = "meeting-b";

    fn apply(organisation: &mut Organisation, change: serde_json::Value) -> Result<Outcome, OrganisationError> {
        organisation.apply(serde_json::from_value(change).unwrap(), NOW)
    }

    #[test]
    fn a_meeting_is_pinned_tagged_and_filed() {
        let mut org = Organisation::default();
        apply(&mut org, serde_json::json!({"type":"createFolder","name":"  Clients  "})).unwrap();
        let folder = org.folders[0].id.clone();
        assert_eq!(org.folders[0].name, "Clients");
        apply(&mut org, serde_json::json!({"type":"pin","meeting":A,"on":true})).unwrap();
        apply(&mut org, serde_json::json!({"type":"moveToFolder","meeting":A,"folder":folder})).unwrap();
        apply(&mut org, serde_json::json!({"type":"tags","meeting":A,"tags":["budget"," Budget ","RH"]})).unwrap();
        let entry = &org.meetings[A];
        assert!(entry.pinned);
        assert_eq!(entry.folder.as_deref(), Some(folder.as_str()));
        assert_eq!(entry.tags, ["budget", "RH"]);
    }

    #[test]
    fn what_is_back_to_plain_is_not_kept() {
        let mut org = Organisation::default();
        apply(&mut org, serde_json::json!({"type":"pin","meeting":A,"on":true})).unwrap();
        apply(&mut org, serde_json::json!({"type":"pin","meeting":A,"on":false})).unwrap();
        assert!(org.meetings.is_empty());
    }

    #[test]
    fn a_folder_that_does_not_exist_a_blank_name_and_a_twin_are_refused() {
        let mut org = Organisation::default();
        let invalid = Err(OrganisationError::Invalid);
        assert_eq!(
            apply(&mut org, serde_json::json!({"type":"moveToFolder","meeting":A,"folder":"nope"})).map(|_| ()),
            invalid
        );
        assert_eq!(apply(&mut org, serde_json::json!({"type":"createFolder","name":"   "})).map(|_| ()), invalid);
        apply(&mut org, serde_json::json!({"type":"createFolder","name":"Clients"})).unwrap();
        assert_eq!(apply(&mut org, serde_json::json!({"type":"createFolder","name":"clients"})).map(|_| ()), invalid);
        assert_eq!(apply(&mut org, serde_json::json!({"type":"pin","meeting":"../x","on":true})).map(|_| ()), invalid);
    }

    #[test]
    fn deleting_a_folder_empties_it_and_keeps_its_meetings() {
        let mut org = Organisation::default();
        apply(&mut org, serde_json::json!({"type":"createFolder","name":"Clients"})).unwrap();
        let folder = org.folders[0].id.clone();
        apply(&mut org, serde_json::json!({"type":"moveToFolder","meeting":A,"folder":folder})).unwrap();
        apply(&mut org, serde_json::json!({"type":"deleteFolder","folder":folder})).unwrap();
        assert!(org.folders.is_empty());
        assert!(org.meetings.is_empty());
    }

    #[test]
    fn the_trash_keeps_a_meeting_thirty_days_and_only_the_core_deletes_it() {
        let mut org = Organisation::default();
        apply(&mut org, serde_json::json!({"type":"trash","meetings":[A,B]})).unwrap();
        assert_eq!(org.meetings[A].trashed_at, Some(NOW));
        apply(&mut org, serde_json::json!({"type":"restore","meetings":[B]})).unwrap();
        assert!(!org.meetings.contains_key(B));

        assert!(org.due(NOW + 29 * DAY).is_empty());
        assert_eq!(org.due(NOW + 30 * DAY), [A]);

        // Trashed twice, it keeps its first date: the thirty days do not start again.
        org.apply(serde_json::from_value(serde_json::json!({"type":"trash","meetings":[A]})).unwrap(), NOW + 5 * DAY)
            .unwrap();
        assert_eq!(org.meetings[A].trashed_at, Some(NOW));

        // Deleting for good is for what is in the trash, and the core is asked: the entry goes when the core says it is gone.
        let out = apply(&mut org, serde_json::json!({"type":"deleteForever","meetings":[A,B]})).unwrap();
        assert_eq!(out.delete, [A]);
        assert!(org.meetings.contains_key(A));
        assert!(org.forget(&[A.to_owned()]));
        assert!(org.meetings.is_empty());
    }

    #[test]
    fn emptying_the_trash_asks_for_every_trashed_meeting() {
        let mut org = Organisation::default();
        apply(&mut org, serde_json::json!({"type":"trash","meetings":[A]})).unwrap();
        apply(&mut org, serde_json::json!({"type":"pin","meeting":B,"on":true})).unwrap();
        assert_eq!(apply(&mut org, serde_json::json!({"type":"emptyTrash"})).unwrap().delete, [A]);
    }

    #[test]
    fn what_the_user_retyped_is_kept_and_can_be_put_back() {
        let mut org = Organisation::default();
        apply(&mut org, serde_json::json!({"type":"summary","meeting":A,"text":"Mon résumé"})).unwrap();
        apply(&mut org, serde_json::json!({"type":"decisions","meeting":A,"decisions":["  Une ", "Deux"]})).unwrap();
        apply(&mut org, serde_json::json!({"type":"line","meeting":A,"atMs":724000,"text":"Bonjour"})).unwrap();
        let edits = &org.meetings[A].edits;
        assert_eq!(edits.summary.as_deref(), Some("Mon résumé"));
        assert_eq!(edits.decisions.as_deref(), Some(&["Une".to_owned(), "Deux".to_owned()][..]));
        assert_eq!(edits.lines["724000"], "Bonjour");

        apply(&mut org, serde_json::json!({"type":"summary","meeting":A,"text":null})).unwrap();
        apply(&mut org, serde_json::json!({"type":"decisions","meeting":A,"decisions":null})).unwrap();
        apply(&mut org, serde_json::json!({"type":"line","meeting":A,"atMs":724000,"text":null})).unwrap();
        assert!(org.meetings.is_empty());
    }

    #[test]
    fn a_text_that_is_far_too_long_is_refused() {
        let mut org = Organisation::default();
        let long = "x".repeat(LONGEST_TEXT + 1);
        assert_eq!(
            apply(&mut org, serde_json::json!({"type":"summary","meeting":A,"text":long})).map(|_| ()),
            Err(OrganisationError::Invalid)
        );
    }

    fn key(byte: u8) -> [u8; 32] {
        [byte; 32]
    }

    #[test]
    fn the_file_is_sealed_and_read_back_with_the_same_key() {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("organisation.seal");
        let mut store = Store::open(&path, Some(&key(1)));
        assert!(store.writable());
        store
            .apply(
                serde_json::from_value(serde_json::json!({"type":"createFolder","name":"Confidentiel RH"})).unwrap(),
                NOW,
            )
            .unwrap();
        store
            .apply(
                serde_json::from_value(
                    serde_json::json!({"type":"summary","meeting":A,"text":"Licenciement de Dupont"}),
                )
                .unwrap(),
                NOW,
            )
            .unwrap();

        let on_disk = fs::read(&path).unwrap();
        assert!(!on_disk.windows(9).any(|w| w == b"Dupont") && !on_disk.windows(3).any(|w| w == b"RH"));

        let again = Store::open(&path, Some(&key(1)));
        assert_eq!(again.organisation, store.organisation);
    }

    #[test]
    fn another_key_or_no_key_reads_nothing_and_never_overwrites() {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("organisation.seal");
        let mut store = Store::open(&path, Some(&key(1)));
        store
            .apply(serde_json::from_value(serde_json::json!({"type":"pin","meeting":A,"on":true})).unwrap(), NOW)
            .unwrap();
        let before = fs::read(&path).unwrap();

        for other in [Store::open(&path, Some(&key(2))), Store::open(&path, None)] {
            let mut other = other;
            assert!(!other.writable());
            assert!(other.organisation.meetings.is_empty());
            let change = serde_json::from_value(serde_json::json!({"type":"pin","meeting":B,"on":true})).unwrap();
            assert_eq!(other.apply(change, NOW).map(|_| ()), Err(OrganisationError::Locked));
        }
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_change_the_disk_refuses_is_not_kept() {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("missing").join("organisation.seal");
        let mut store = Store::open(&path, Some(&key(1)));
        let change = serde_json::from_value(serde_json::json!({"type":"pin","meeting":A,"on":true})).unwrap();
        assert_eq!(store.apply(change, NOW).map(|_| ()), Err(OrganisationError::Failed));
        assert!(store.organisation.meetings.is_empty());
    }

    #[test]
    fn the_event_says_whether_it_can_be_changed() {
        let event: Value = serde_json::from_str(&Organisation::default().event(false)).unwrap();
        assert_eq!(event["type"], "organisation");
        assert_eq!(event["writable"], false);
        assert_eq!(event["folders"], serde_json::json!([]));
    }
}
