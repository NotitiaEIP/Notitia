use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use time::UtcDateTime;

use super::pairing::Standing;
use super::store::{Decoded, Found};
use super::{Event, Library, lock};
use crate::format::versioned;
use crate::meeting::merge::Conflict;
use crate::meeting::{Extra, MeetingId, instant};
use crate::secret::noise::PublicKey;

// What the synchronisations left on this device alone (docs/adr/0020-lien-entre-appareils.md, rule 34): when each
// linked device last synced with it, and the values of a meeting two devices wrote of which it kept one, until the user
// has read them. Never sent: each device says what happened to it. Sealed, as it names meetings and devices.
const VERSION: u32 = 1;
// The longest name of a value: `actions/`, an identifier of an action and the name of its value.
const MOST_WHAT: usize = 128;
// As long as the identifier of a device is kept in "My devices" (src/library/devices.rs).
const MOST_DEVICE: usize = 64;
// Longer than any address an app dials: an IPv6 with its port and its zone fits.
const MOST_ADDRESS: usize = 64;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Synced {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub devices: BTreeMap<PublicKey, Last>,
    // The last word on each value: a value lost again replaces what was told of it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub conflicts: BTreeMap<MeetingId, Vec<Conflict>>,
    // What a newer app keeps here and this one does not know: written back as it was.
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(rename_all = "camelCase")]
pub(crate) struct Last {
    #[serde(with = "instant")]
    pub synced_at: UtcDateTime,
    // Where the app that dials reached it last (rule 37): written by the app, never read here. Not checked when read
    // back, so that what a newer app writes there cannot cost the notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

// Where an app reached a linked device, as it says it: a short text without control characters, which this core keeps
// and tells back without reading it. Anything else is a fault of the app.
#[derive(Clone, PartialEq, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(try_from = "String")]
pub struct Address(String);

impl TryFrom<String> for Address {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let sound = !text.is_empty() && text.chars().count() <= MOST_ADDRESS && !text.chars().any(char::is_control);
        if sound { Ok(Self(text)) } else { Err("no address an app dials") }
    }
}

// A value of a meeting that two devices wrote and one of them kept of only one, as the apps are told it, and as the
// device that merged it tells the other at the end of a connection (rule 34).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub struct Noted {
    pub(crate) meeting: MeetingId,
    #[serde(flatten)]
    pub(crate) conflict: Conflict,
}

impl Noted {
    // What another device tells may be taken in: the name of a value and two identifiers of devices, as short as this
    // core writes them, and no text that is not one.
    pub(crate) fn is_sound(&self) -> bool {
        let text = |text: &str, most: usize| text.chars().count() <= most && !text.chars().any(char::is_control);
        let Conflict { what, kept, lost } = &self.conflict;
        !what.is_empty() && text(what, MOST_WHAT) && text(kept, MOST_DEVICE) && text(lost, MOST_DEVICE)
    }
}

// The file as this device holds it.
pub(super) struct Notes {
    synced: Synced,
    // Read from a newer app, or not read at all: never written over, the notes living in memory alone.
    frozen: bool,
}

impl Notes {
    pub(super) fn read(found: std::io::Result<Found<Synced>>) -> Self {
        let (synced, frozen) = match found {
            Ok(Found::Read(synced)) => (synced, false),
            // Damaged, or sealed by a key that was lost: what it said is gone, and the next note replaces it.
            Ok(Found::Absent | Found::Lost) => (Synced::default(), false),
            Ok(Found::Foreign) | Err(_) => (Synced::default(), true),
        };
        Self { synced, frozen }
    }
}

impl Synced {
    // Whether it changed.
    fn note(&mut self, meeting: &MeetingId, conflicts: &[Conflict]) -> bool {
        let told = self.conflicts.entry(meeting.clone()).or_default();
        let before = told.clone();
        for conflict in conflicts {
            told.retain(|known| known.what != conflict.what);
            told.push(conflict.clone());
        }
        *told != before
    }

    fn keep_meetings(&mut self, kept: impl Fn(&MeetingId) -> bool) -> bool {
        let before = self.conflicts.len();
        self.conflicts.retain(|meeting, told| !told.is_empty() && kept(meeting));
        self.conflicts.len() != before
    }

    fn keep_devices(&mut self, linked: impl Fn(&PublicKey) -> bool) -> bool {
        let before = self.devices.len();
        self.devices.retain(|key, _| linked(key));
        self.devices.len() != before
    }

    fn noted(&self) -> Vec<Noted> {
        self.conflicts
            .iter()
            .flat_map(|(meeting, told)| {
                told.iter().map(|conflict| Noted { meeting: meeting.clone(), conflict: conflict.clone() })
            })
            .collect()
    }
}

pub(super) fn decode(bytes: &[u8]) -> Decoded<Synced> {
    Decoded::of(bytes, VERSION, |bytes| versioned::decode::<Synced>(bytes, VERSION))
}

pub(super) fn encode(synced: &Synced) -> Option<Vec<u8>> {
    versioned::encode(synced, VERSION)
}

// The notes are under their own lock, taken after `behind` or `announcing` and never before another: the events they
// tell follow the order of the notes.
impl Library {
    // A connection with `key` ended synced. Told with the devices; nothing for a key that is not linked any more. The
    // rest of what is kept of the device stays: its address, and what a newer app keeps there.
    pub(crate) fn note_synced(&self, key: PublicKey) {
        if self.standing(&key) != Standing::Linked {
            return;
        }
        let synced_at = self.now();
        let mut notes = lock(&self.notes);
        notes.synced.devices.entry(key).and_modify(|last| last.synced_at = synced_at).or_insert(Last {
            synced_at,
            address: None,
            extra: Extra::new(),
        });
        self.keep_notes(&notes);
        drop(notes);
        self.tell_devices();
    }

    // The app reached `key` at this address, after a connection that ended synced: kept for a linked device that has
    // synced, so that a key never linked, or forgotten meanwhile, leaves nothing. Told with the devices when it changed.
    pub(crate) fn note_reached(&self, key: PublicKey, address: Address) {
        if self.standing(&key) != Standing::Linked {
            return;
        }
        let mut notes = lock(&self.notes);
        let Some(last) = notes.synced.devices.get_mut(&key) else { return };
        if last.address.as_ref() == Some(&address.0) {
            return;
        }
        last.address = Some(address.0);
        self.keep_notes(&notes);
        drop(notes);
        self.tell_devices();
    }

    // What a meeting received lost, under `behind`, as the meeting it was merged into: a meeting deleted meanwhile is
    // not noted.
    pub(super) fn note_conflicts(&self, meeting: &MeetingId, conflicts: &[Conflict]) {
        if conflicts.is_empty() || !self.keeps(meeting) {
            return;
        }
        let mut notes = lock(&self.notes);
        if notes.synced.note(meeting, conflicts) {
            self.keep_notes(&notes);
            self.tell_conflicts(&notes);
        }
    }

    // What the other device of a connection noted when it merged what this one sent: the meeting is the one this device
    // took from it after. Held as a change holds it, so that a meeting deleted meanwhile is not noted.
    pub(crate) fn note_told_conflicts(&self, meeting: &MeetingId, conflicts: &[Conflict]) {
        let _changes = lock(&self.behind);
        self.note_conflicts(meeting, conflicts);
    }

    // The user read them.
    pub(crate) fn dismiss_conflicts(&self, meeting: &MeetingId) {
        let mut notes = lock(&self.notes);
        if notes.synced.conflicts.remove(meeting).is_some() {
            self.keep_notes(&notes);
            self.tell_conflicts(&notes);
        }
    }

    // Under `behind`, once the meetings are gone: nothing is left to show their conflicts in.
    pub(super) fn forget_conflicts(&self, meetings: &[MeetingId]) {
        let mut notes = lock(&self.notes);
        if notes.synced.keep_meetings(|meeting| !meetings.contains(meeting)) {
            self.keep_notes(&notes);
            self.tell_conflicts(&notes);
        }
    }

    // At launch: a meeting deleted while the notes could not be written takes its conflicts with it now.
    pub(super) fn tell_notes(&self) {
        let noted: Vec<MeetingId> = lock(&self.notes).synced.conflicts.keys().cloned().collect();
        let gone: Vec<MeetingId> = noted.into_iter().filter(|meeting| !self.keeps(meeting)).collect();
        let mut notes = lock(&self.notes);
        if notes.synced.keep_meetings(|meeting| !gone.contains(meeting)) {
            self.keep_notes(&notes);
        }
        self.tell_conflicts(&notes);
    }

    // When each linked device last synced, and where it was reached, for the devices event: a device no longer linked
    // is dropped from the notes. `linked` is None while the devices cannot be read, which drops nothing.
    pub(super) fn lasts(&self, linked: Option<&[PublicKey]>) -> BTreeMap<PublicKey, Last> {
        let mut notes = lock(&self.notes);
        if let Some(linked) = linked
            && notes.synced.keep_devices(|key| linked.contains(key))
        {
            self.keep_notes(&notes);
        }
        notes.synced.devices.clone()
    }

    fn tell_conflicts(&self, notes: &Notes) {
        let device = self.device().to_owned();
        self.listener.on_event(&Event::Conflicts { device, conflicts: notes.synced.noted() });
    }

    // Without a key, or on a full disk, they live in memory until the next note: they are what a sync said, which
    // the next sync says again in part.
    fn keep_notes(&self, notes: &Notes) {
        if !notes.frozen {
            let _ = self.store.keep_synced(&notes.synced);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::meeting::testing::id;

    const V1: &[u8] = include_bytes!("../../tests/fixtures/synced-v1.json");
    const KEY: &str = "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a";

    fn lost(what: &str, kept: &str, lost: &str) -> Conflict {
        Conflict { what: what.into(), kept: kept.into(), lost: lost.into() }
    }

    #[test]
    fn the_witness_of_version_1_reads_and_writes_back_the_same() {
        let Decoded::Read(read) = decode(V1) else { panic!("version 1 is read") };
        let key = PublicKey::parse(KEY).unwrap();
        assert_eq!(read.devices[&key].synced_at, time::macros::utc_datetime!(2026-12-12 14:32));
        assert_eq!(read.conflicts[&id("recorded-1")], [lost("title", "device-2", "device-1")]);
        let written: serde_json::Value = serde_json::from_slice(&encode(&read).unwrap()).unwrap();
        assert_eq!(written, serde_json::from_slice::<serde_json::Value>(V1).unwrap());
    }

    #[test]
    fn a_newer_version_is_told_from_a_damaged_file() {
        assert!(matches!(decode(br#"{"version":2,"devices":7}"#), Decoded::Foreign));
        for damaged in [b"".as_slice(), b"{", br#"{"version":1,"devices":7}"#, br#"{"version":0}"#] {
            assert!(matches!(decode(damaged), Decoded::Damaged), "{damaged:?}");
        }
    }

    #[test]
    fn what_another_device_tells_is_taken_only_as_this_core_writes_it() {
        let noted =
            |what: &str, kept: &str| Noted { meeting: id("recorded-1"), conflict: lost(what, kept, "device-1") };
        assert!(noted("actions/6f1c2d3e-4a5b-4c6d-8e7f-0a1b2c3d4e5f/done", &"d".repeat(MOST_DEVICE)).is_sound());
        for unsound in [
            noted("", "device-2"),
            noted(&"w".repeat(MOST_WHAT + 1), "device-2"),
            noted("title", &"d".repeat(MOST_DEVICE + 1)),
            noted("ti\ntle", "device-2"),
            noted("title", "device\u{0}"),
        ] {
            assert!(!unsound.is_sound(), "{unsound:?}");
        }
    }

    #[test]
    fn a_value_lost_again_replaces_what_was_told_of_it() {
        let mut synced = Synced::default();
        assert!(synced.note(&id("recorded-1"), &[lost("title", "device-2", "device-1")]));
        assert!(!synced.note(&id("recorded-1"), &[lost("title", "device-2", "device-1")]), "told once");
        assert!(synced.note(&id("recorded-1"), &[lost("summary", "device-1", "device-2")]));
        assert!(synced.note(&id("recorded-1"), &[lost("title", "device-1", "device-2")]));
        let told = serde_json::to_value(synced.noted()).unwrap();
        let noted =
            |what: &str, kept: &str, lost: &str| json!({"meeting":"recorded-1","what":what,"kept":kept,"lost":lost});
        assert_eq!(told, json!([noted("summary", "device-1", "device-2"), noted("title", "device-1", "device-2")]));
    }
}
