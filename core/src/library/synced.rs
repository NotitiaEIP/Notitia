use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use time::UtcDateTime;

use super::conflicts::{self, MeetingLines};
use super::pairing::Standing;
use super::store::{Decoded, Found};
use super::{Event, Library, Origin, lock};
use crate::format::versioned;
use crate::meeting::merge::Conflict;
use crate::meeting::{Extra, MeetingId, instant};
use crate::retold::Retold;
use crate::secret::noise::PublicKey;

// What the synchronisations left on this device alone (docs/adr/0020-lien-entre-appareils.md, rule 34): when each
// linked device last synced with it, and the values of a meeting two devices wrote of which it kept one, until the user
// has read them; the linked devices the user syncs with by hand (rule 41); and the meetings that came new from elsewhere,
// until the user opens them here (US-105). Never sent: each device says what happened to it, and chooses for itself.
// Sealed, as it names meetings and devices.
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
    // The linked devices this one syncs with only when the user asks (rule 41): absent while it syncs with each on its
    // own, as before it could be chosen. A choice of this device alone: shared, it could only travel by a sync, which
    // it may stop.
    #[serde(default, rename = "syncByHand", skip_serializing_if = "BTreeSet::is_empty")]
    pub by_hand: BTreeSet<PublicKey>,
    // The meetings a linked device or a file brought here new, that the user has not opened here yet. Added to version
    // 1 as the choice above was.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unopened: BTreeSet<MeetingId>,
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

// A conflict an app showed the user, named as it was told it: what else it was told is left.
#[derive(Clone, PartialEq, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(transparent)]
pub struct Shown(Conflict);

// The file as this device holds it.
pub(super) struct Notes {
    synced: Synced,
    // Read from a newer app, or not read at all: never written over, the notes living in memory alone.
    frozen: bool,
    // The conflicts as the apps last heard them named (src/library/conflicts.rs): never sent to another device, which
    // is told the conflicts as noted.
    named: Retold<Vec<MeetingLines>>,
}

impl Notes {
    pub(super) fn read(found: std::io::Result<Found<Synced>>) -> Self {
        let (synced, frozen) = match found {
            Ok(Found::Read(synced)) => (synced, false),
            // Damaged, or sealed by a key that was lost: what it said is gone, and the next note replaces it.
            Ok(Found::Absent | Found::Lost) => (Synced::default(), false),
            Ok(Found::Foreign) | Err(_) => (Synced::default(), true),
        };
        Self { synced, frozen, named: Retold::default() }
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

    // Whether it changed. Only the conflicts shown, so that one noted since stays unread; all of them when none is.
    fn dismiss(&mut self, meeting: &MeetingId, shown: Option<&[Shown]>) -> bool {
        let Some(told) = self.conflicts.get_mut(meeting) else { return false };
        let before = told.len();
        match shown {
            Some(shown) => told.retain(|conflict| !shown.iter().any(|Shown(seen)| seen == conflict)),
            None => told.clear(),
        }
        let changed = told.len() != before;
        if told.is_empty() {
            self.conflicts.remove(meeting);
        }
        changed
    }

    // Whether the conflicts changed, and whether the meetings unopened did.
    fn keep_meetings(&mut self, kept: impl Fn(&MeetingId) -> bool) -> (bool, bool) {
        let before = (self.conflicts.len(), self.unopened.len());
        self.conflicts.retain(|meeting, told| !told.is_empty() && kept(meeting));
        self.unopened.retain(|meeting| kept(meeting));
        (self.conflicts.len() != before.0, self.unopened.len() != before.1)
    }

    fn keep_devices(&mut self, linked: impl Fn(&PublicKey) -> bool) -> bool {
        let before = (self.devices.len(), self.by_hand.len());
        self.devices.retain(|key, _| linked(key));
        self.by_hand.retain(|key| linked(key));
        (self.devices.len(), self.by_hand.len()) != before
    }
}

pub(super) fn decode(bytes: &[u8]) -> Decoded<Synced> {
    Decoded::of(bytes, VERSION, |bytes| versioned::decode::<Synced>(bytes, VERSION))
}

pub(super) fn encode(synced: &Synced) -> Option<Vec<u8>> {
    versioned::encode(synced, VERSION)
}

// The events the notes tell follow the order of the notes: they are told under their lock (Rank::Notes), the names of
// the conflicts read there from the devices and the meetings, so that a line is never told from a name or a text that a
// change made meanwhile has replaced.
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

    // The user turned the automatic sync with `key` off, or on again: for a linked device only, so that a key forgotten
    // meanwhile leaves nothing. Told with the devices when it changed.
    pub(crate) fn choose_sync_by_hand(&self, key: PublicKey, on: bool) {
        if self.standing(&key) != Standing::Linked {
            return;
        }
        let mut notes = lock(&self.notes);
        let changed = if on { notes.synced.by_hand.insert(key) } else { notes.synced.by_hand.remove(&key) };
        if !changed {
            return;
        }
        self.keep_notes(&notes);
        drop(notes);
        self.tell_devices();
    }

    // What a meeting received lost, under `behind`, as the meeting it was merged into: a meeting deleted meanwhile is
    // not noted. Whether the notes changed, and were told.
    pub(super) fn note_conflicts(&self, meeting: &MeetingId, conflicts: &[Conflict]) -> bool {
        if conflicts.is_empty() || !self.keeps(meeting) {
            return false;
        }
        let mut notes = lock(&self.notes);
        let noted = notes.synced.note(meeting, conflicts);
        if noted {
            self.keep_notes(&notes);
            self.tell_conflicts(&mut notes);
        }
        noted
    }

    // What the other device of a connection noted when it merged what this one sent: the meeting is the one this device
    // took from it after. Held as a change holds it, so that a meeting deleted meanwhile is not noted.
    pub(crate) fn note_told_conflicts(&self, meeting: &MeetingId, conflicts: &[Conflict]) {
        let _changes = lock(&self.behind);
        self.note_conflicts(meeting, conflicts);
    }

    // The user read them: the ones the app showed, or all of them when it names none.
    pub(crate) fn dismiss_conflicts(&self, meeting: &MeetingId, shown: Option<&[Shown]>) {
        let mut notes = lock(&self.notes);
        if notes.synced.dismiss(meeting, shown) {
            self.keep_notes(&notes);
            self.tell_conflicts(&mut notes);
        }
    }

    // What comes from a file always arrives. What a linked device sends arrives only once it has synced with this one:
    // the first synchronisation copies its whole history, which is no news (US-105).
    pub(super) fn arrives_from(&self, origin: &Origin) -> bool {
        match origin {
            Origin::File => true,
            Origin::Link { key } => lock(&self.notes).synced.devices.contains_key(key),
        }
    }

    // Under `behind`, once the change that brought it is told.
    pub(super) fn note_unopened(&self, meeting: MeetingId) {
        let mut notes = lock(&self.notes);
        if notes.synced.unopened.insert(meeting) {
            self.keep_notes(&notes);
            self.tell_unopened(&notes);
        }
    }

    // The user opened it here: a meeting that never arrived, or was opened already, changes nothing.
    pub(crate) fn opened(&self, meeting: &MeetingId) {
        let mut notes = lock(&self.notes);
        if notes.synced.unopened.remove(meeting) {
            self.keep_notes(&notes);
            self.tell_unopened(&notes);
        }
    }

    // Under `behind`, once the meetings are gone: nothing is left to show their conflicts in, nor to open.
    pub(super) fn forget_notes(&self, meetings: &[MeetingId]) {
        let mut notes = lock(&self.notes);
        let (conflicts, unopened) = notes.synced.keep_meetings(|meeting| !meetings.contains(meeting));
        if conflicts || unopened {
            self.keep_notes(&notes);
        }
        if conflicts {
            self.tell_conflicts(&mut notes);
        }
        if unopened {
            self.tell_unopened(&notes);
        }
    }

    // At launch: a meeting deleted while the notes could not be written takes its notes with it now.
    pub(super) fn tell_notes(&self) {
        let noted: Vec<MeetingId> = {
            let synced = &lock(&self.notes).synced;
            synced.conflicts.keys().chain(&synced.unopened).cloned().collect()
        };
        let gone: Vec<MeetingId> = noted.into_iter().filter(|meeting| !self.keeps(meeting)).collect();
        let mut notes = lock(&self.notes);
        if notes.synced.keep_meetings(|meeting| !gone.contains(meeting)) != (false, false) {
            self.keep_notes(&notes);
        }
        self.tell_conflicts(&mut notes);
        self.tell_unopened(&notes);
    }

    // When each linked device last synced, where it was reached, and those the user syncs with by hand, for the devices
    // event: a device no longer linked is dropped from the notes. `linked` is None while the devices cannot be read,
    // which drops nothing.
    pub(super) fn lasts(&self, linked: Option<&[PublicKey]>) -> (BTreeMap<PublicKey, Last>, BTreeSet<PublicKey>) {
        let mut notes = lock(&self.notes);
        if let Some(linked) = linked
            && notes.synced.keep_devices(|key| linked.contains(key))
        {
            self.keep_notes(&notes);
        }
        (notes.synced.devices.clone(), notes.synced.by_hand.clone())
    }

    // Once the devices changed: a side named by a device linked, renamed or forgotten. Not before the conflicts are
    // first told at launch, which would put them before the devices.
    pub(super) fn rename_conflicts(&self) {
        let mut notes = lock(&self.notes);
        if notes.named.was_told() {
            self.tell_conflicts(&mut notes);
        }
    }

    // Once `meeting` changed, under `behind`: the text of an action it names. Nothing is made for a meeting without
    // conflicts, so that a sync of a thousand meetings names nothing a thousand times.
    pub(super) fn reread_conflicts(&self, meeting: &MeetingId) {
        let mut notes = lock(&self.notes);
        if notes.synced.conflicts.contains_key(meeting) {
            self.tell_conflicts(&mut notes);
        }
    }

    // Told only as far as the lines differ from what the apps last heard.
    fn tell_conflicts(&self, notes: &mut Notes) {
        let lines = self.conflict_lines(&notes.synced.conflicts);
        if let Some(meetings) = notes.named.tell(lines) {
            self.listener.on_event(&Event::Conflicts { meetings: meetings.clone() });
        }
    }

    // Under the notes: the names first, then the texts, each for an instant. A device is named only while "My devices"
    // can be read, as the devices event tells them.
    fn conflict_lines(&self, noted: &BTreeMap<MeetingId, Vec<Conflict>>) -> Vec<MeetingLines> {
        if noted.is_empty() {
            return Vec::new();
        }
        let names: HashMap<String, String> = {
            let known = self.known();
            let linked = known.devices.linked.values().map(|paired| (paired.device.clone(), paired.name.clone()));
            if known.is_open() { linked.collect() } else { HashMap::new() }
        };
        let meetings = lock(&self.meetings);
        conflicts::lines(
            noted,
            self.device(),
            |device| names.get(device).cloned(),
            |meeting, action| meetings.action_text(meeting, action),
        )
    }

    fn tell_unopened(&self, notes: &Notes) {
        let meetings = notes.synced.unopened.iter().cloned().collect();
        self.listener.on_event(&Event::Unopened { meetings });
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
        assert!(read.by_hand.is_empty(), "written before it could be chosen: each device syncs on its own");
        let written: serde_json::Value = serde_json::from_slice(&encode(&read).unwrap()).unwrap();
        assert_eq!(written, serde_json::from_slice::<serde_json::Value>(V1).unwrap());
    }

    // Added to version 1 without raising it: an older app keeps it, as anything it does not know.
    #[test]
    fn the_devices_synced_by_hand_are_written_only_once_chosen_and_read_back() {
        let chosen = Synced { by_hand: BTreeSet::from([PublicKey::parse(KEY).unwrap()]), ..Synced::default() };
        let written = encode(&chosen).unwrap();
        assert_eq!(written, format!(r#"{{"version":1,"syncByHand":["{KEY}"]}}"#).as_bytes());
        assert!(matches!(decode(&written), Decoded::Read(read) if read == chosen));
        assert_eq!(encode(&Synced::default()).unwrap(), br#"{"version":1}"#);
        for damaged in [br#"{"version":1,"syncByHand":true}"#.as_slice(), br#"{"version":1,"syncByHand":["abc"]}"#] {
            assert!(matches!(decode(damaged), Decoded::Damaged), "{damaged:?}");
        }
    }

    #[test]
    fn a_device_forgotten_leaves_the_devices_synced_by_hand() {
        let (kept, gone) = (PublicKey::parse(KEY).unwrap(), PublicKey::parse(&"ab".repeat(32)).unwrap());
        let mut synced = Synced { by_hand: BTreeSet::from([kept, gone]), ..Synced::default() };
        assert!(synced.keep_devices(|key| *key == kept));
        assert_eq!(synced.by_hand, BTreeSet::from([kept]));
        assert!(!synced.keep_devices(|key| *key == kept));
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

    // The other device of a connection is told the conflicts as noted: never the text of an action, nor a name, which
    // only the apps of this device are told (src/library/conflicts.rs).
    #[test]
    fn another_device_is_told_a_conflict_without_a_word_of_the_meeting() {
        let noted = Noted { meeting: id("recorded-1"), conflict: lost("actions/0/owner", "device-2", "device-1") };
        assert_eq!(
            serde_json::to_value(noted).unwrap(),
            json!({"meeting":"recorded-1","what":"actions/0/owner","kept":"device-2","lost":"device-1"})
        );
    }

    #[test]
    fn the_conflicts_shown_are_dismissed_and_one_noted_since_stays() {
        let mut synced = Synced::default();
        let (meeting, other) = (id("recorded-1"), id("recorded-2"));
        synced.note(&meeting, &[lost("title", "device-2", "device-1"), lost("actions/0/done", "device-1", "device-2")]);
        synced.note(&other, &[lost("title", "device-1", "device-2")]);
        // As the app was told them: what else it says is left.
        let shown = |conflicts: serde_json::Value| serde_json::from_value::<Vec<Shown>>(conflicts).unwrap();
        let first = shown(json!([
            {"meeting":"recorded-1","what":"title","kept":"device-2","lost":"device-1","field":"title"},
            {"what":"actions/0/done","kept":"device-1","lost":"device-2","field":"done","action":"0"},
        ]));
        // Lost again after the app showed it, by the other device this time: unread.
        synced.note(&meeting, &[lost("actions/0/done", "device-2", "device-1")]);
        assert!(synced.dismiss(&meeting, Some(&first)));
        assert_eq!(synced.conflicts[&meeting], [lost("actions/0/done", "device-2", "device-1")]);
        assert!(!synced.dismiss(&meeting, Some(&first)), "nothing shown is left");
        let then = shown(json!([{"what":"actions/0/done","kept":"device-2","lost":"device-1"}]));
        assert!(synced.dismiss(&meeting, Some(&then)));
        assert!(!synced.conflicts.contains_key(&meeting), "a meeting with nothing left to read is let go");
        assert!(synced.dismiss(&other, None), "all of them when none is named");
        assert!(synced.conflicts.is_empty());
        assert!(!synced.dismiss(&other, None));
    }

    #[test]
    fn a_value_lost_again_replaces_what_was_told_of_it() {
        let mut synced = Synced::default();
        assert!(synced.note(&id("recorded-1"), &[lost("title", "device-2", "device-1")]));
        assert!(!synced.note(&id("recorded-1"), &[lost("title", "device-2", "device-1")]), "told once");
        assert!(synced.note(&id("recorded-1"), &[lost("summary", "device-1", "device-2")]));
        assert!(synced.note(&id("recorded-1"), &[lost("title", "device-1", "device-2")]));
        let told = &synced.conflicts[&id("recorded-1")];
        assert_eq!(*told, [lost("summary", "device-1", "device-2"), lost("title", "device-1", "device-2")]);
    }
}
