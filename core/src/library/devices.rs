use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use time::UtcDateTime;

use super::store::Decoded;
use crate::format::versioned;
use crate::meeting::merge::{Conflict, Merger};
use crate::meeting::register::Version;
use crate::meeting::{Extra, Marks, Stamp, instant, key};
use crate::secret::noise::PublicKey;

// Which devices are linked and which the user forgot, as one document the devices share (docs/adr/0020-lien-entre-appareils.md,
// rules 16 to 19). A linked device is known by its key alone: `device` only tells which meetings it recorded. Sealed,
// as it holds names and keys.
const VERSION: u32 = 1;
// What a name or an identifier may be: the one who reads a card is not trusted with the room of the disk.
const MOST_CHARS: usize = 64;

// What a device says of itself when it is linked.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Card {
    pub device: String,
    pub name: String,
}

impl Card {
    // The name as it is kept: without what is not text, and cut where it is too long.
    pub fn new(device: &str, name: &str) -> Self {
        Self { device: device.to_owned(), name: name.chars().filter(|c| !c.is_control()).take(MOST_CHARS).collect() }
    }

    // A card as `new` makes it, and of a device that has an identifier.
    pub fn is_sound(&self) -> bool {
        let text = |text: &str| text.chars().count() <= MOST_CHARS && !text.chars().any(char::is_control);
        !self.device.is_empty() && text(&self.device) && text(&self.name)
    }
}

// A device the user linked, the name last given to it by whoever renamed it last.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Paired {
    pub device: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Marks::is_empty")]
    pub marks: Marks,
    // What a newer app keeps here and this one does not know: written back as it was.
    #[serde(flatten)]
    pub extra: Extra,
}

// A device the user forgot: refused for good, whatever any device says later.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Forgotten {
    pub device: String,
    pub name: String,
    #[serde(with = "instant")]
    pub at: UtcDateTime,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Devices {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub linked: BTreeMap<PublicKey, Paired>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub forgotten: BTreeMap<PublicKey, Forgotten>,
    #[serde(flatten)]
    pub extra: Extra,
}

// What linking a device changed.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub(crate) enum Linking {
    Added,
    Renamed,
    Unchanged,
    // Never linked again, by any pairing.
    Forgotten,
}

impl Devices {
    pub fn trusts(&self, key: &PublicKey) -> bool {
        self.linked.contains_key(key)
    }

    pub fn forgets(&self, key: &PublicKey) -> bool {
        self.forgotten.contains_key(key)
    }

    // A pairing with a key already linked is accepted as the first one: the name is the one just told, and the
    // identifier stays the first. That repairs a pairing whose verdict was lost on the way.
    pub fn link(&mut self, key: PublicKey, card: &Card, stamp: &Stamp) -> Linking {
        if self.forgets(&key) {
            return Linking::Forgotten;
        }
        match self.linked.get_mut(&key) {
            Some(paired) if paired.name == card.name => Linking::Unchanged,
            Some(paired) => {
                paired.name.clone_from(&card.name);
                paired.marks.wrote(key::NAME, stamp);
                Linking::Renamed
            }
            None => {
                let mut marks = Marks::default();
                marks.wrote(key::NAME, stamp);
                let paired =
                    Paired { device: card.device.clone(), name: card.name.clone(), marks, extra: Extra::new() };
                self.linked.insert(key, paired);
                Linking::Added
            }
        }
    }

    // Whether the key was not forgotten already. Taken out of the linked, whatever it was: the two never hold a key
    // together. `device` is the device that forgets: it stands for the key when none was linked here to say which
    // device it was.
    pub fn forget(&mut self, key: PublicKey, device: &str, at: UtcDateTime) -> bool {
        if self.forgets(&key) {
            return false;
        }
        let (device, name) = match self.linked.remove(&key) {
            Some(paired) => (paired.device, paired.name),
            None => (device.to_owned(), String::new()),
        };
        self.forgotten.insert(key, Forgotten { device, name, at, extra: Extra::new() });
        true
    }

    pub fn ticks(&self) -> impl Iterator<Item = u64> + '_ {
        self.linked.values().flat_map(|paired| paired.marks.ticks())
    }

    // What a decoded document must hold: a key is linked or forgotten, never both, and every card is one.
    fn is_sound(&self) -> bool {
        let card = |device: &str, name: &str| Card { device: device.into(), name: name.into() }.is_sound();
        self.linked.keys().all(|key| !self.forgets(key))
            && self.linked.values().all(|paired| card(&paired.device, &paired.name))
            && self.forgotten.values().all(|forgotten| card(&forgotten.device, &forgotten.name))
    }
}

pub(super) fn decode(bytes: &[u8]) -> Decoded<Devices> {
    Decoded::of(bytes, VERSION, |bytes| versioned::decode::<Devices>(bytes, VERSION).filter(Devices::is_sound))
}

pub(super) fn encode(devices: &Devices) -> Option<Vec<u8>> {
    versioned::encode(devices, VERSION)
}

// Two devices' documents as one: what is linked on either, less what either forgot (a join, whatever the order the
// documents meet in). Forgetting wins and never ends: a stolen device forgotten on the computer is refused by every
// device after the next sync, and cannot link itself again by writing a later date, as a register would let it.
pub(super) fn merge(a: Devices, b: Devices) -> (Devices, Vec<Conflict>) {
    let mut merger = Merger::default();
    let mut forgotten = a.forgotten;
    for (key, other) in b.forgotten {
        let joined = match forgotten.remove(&key) {
            Some(here) => join_forgotten(&key, here, other, &mut merger),
            None => other,
        };
        forgotten.insert(key, joined);
    }
    // Before the names are joined: a device that is forgotten has no name left to disagree on.
    let (mut linked, mut other_linked) = (a.linked, b.linked);
    for linked in [&mut linked, &mut other_linked] {
        linked.retain(|key, _| !forgotten.contains_key(key));
    }
    for (key, other) in other_linked {
        let joined = match linked.remove(&key) {
            Some(here) => join_paired(&key, here, other, &mut merger),
            None => other,
        };
        linked.insert(key, joined);
    }
    let (extra, _) = merger.keyed("", (a.extra, Marks::default()), (b.extra, Marks::default()));
    (Devices { linked, forgotten, extra }, merger.conflicts())
}

// The name is a register, as every value a user writes. The identifier never changes: of two, the smaller, which
// is the same whichever is merged first.
fn join_paired(key: &PublicKey, a: Paired, b: Paired, merger: &mut Merger) -> Paired {
    let (mut marks_a, mut marks_b) = (a.marks, b.marks);
    let name = merger.register(
        format_args!("linked/{key}/{}", key::NAME),
        Version { value: a.name, mark: marks_a.take(key::NAME) },
        Version { value: b.name, mark: marks_b.take(key::NAME) },
    );
    let (extra, mut marks) = merger.keyed(&format!("linked/{key}/"), (a.extra, marks_a), (b.extra, marks_b));
    marks.put(key::NAME, name.mark);
    Paired { device: a.device.min(b.device), name: name.value, marks, extra }
}

// The first date a key was forgotten at, which each device took on its own: no register, nothing to overwrite.
fn join_forgotten(key: &PublicKey, a: Forgotten, b: Forgotten, merger: &mut Merger) -> Forgotten {
    let (extra, _) =
        merger.keyed(&format!("forgotten/{key}/"), (a.extra, Marks::default()), (b.extra, Marks::default()));
    Forgotten { device: a.device.min(b.device), name: a.name.min(b.name), at: a.at.min(b.at), extra }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::{Value, json};
    use time::macros::utc_datetime;

    use super::*;
    use crate::meeting::stamps::stamp;
    use crate::secret::noise::Identity;
    use crate::testing::{Draw, cases, each_damaged};

    // Two devices linked, one forgotten, a name marked: as the first app to keep the devices wrote it.
    const V1: &[u8] = include_bytes!("../../tests/fixtures/devices-v1.json");
    const START: UtcDateTime = utc_datetime!(2026-12-03 10:00);

    fn key(byte: u8) -> PublicKey {
        Identity::parse(&format!("{byte:02x}").repeat(32)).unwrap().public()
    }

    fn card(device: &str, name: &str) -> Card {
        Card { device: device.into(), name: name.into() }
    }

    fn at(minute: i64, device: &str) -> Stamp {
        stamp(START + time::Duration::minutes(minute), 0, device)
    }

    fn read(value: Value) -> Decoded<Devices> {
        decode(value.to_string().as_bytes())
    }

    fn read_devices(value: Value) -> Devices {
        devices(value.to_string().as_bytes())
    }

    fn devices(bytes: &[u8]) -> Devices {
        match decode(bytes) {
            Decoded::Read(devices) => devices,
            _ => panic!("the devices are read"),
        }
    }

    #[test]
    fn the_witness_of_the_first_version_is_read_and_written_back_to_the_byte() {
        let read = devices(V1);
        assert_eq!(encode(&read).unwrap(), V1);
        assert_eq!((read.linked.len(), read.forgotten.len()), (2, 1));
        let alice = read.linked.values().next().unwrap();
        assert_eq!((alice.device.as_str(), alice.name.as_str()), ("device-1", "Pixel 7"));
        assert!(alice.marks.get(key::NAME).is_some());
    }

    #[test]
    fn what_a_newer_app_added_is_written_back_as_it_was() {
        let a = "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a";
        let newer = json!({
            "version": 1,
            "linked": {a: {"device": "device-1", "name": "Pixel 7", "nickname": "Léa"}},
            "forgotten": {},
            "sync": {"every": 5},
        });
        let read = devices(newer.to_string().as_bytes());
        let written: Value = serde_json::from_slice(&encode(&read).unwrap()).unwrap();
        assert_eq!(
            written,
            json!({
                "version": 1,
                "linked": {a: {"device": "device-1", "name": "Pixel 7", "nickname": "Léa"}},
                "sync": {"every": 5},
            })
        );
    }

    #[test]
    fn a_document_that_is_not_sound_is_not_read() {
        let (a, b) = (key(1).to_string(), key(2).to_string());
        let sound = |name: &str| json!({"device": "device-1", "name": name});
        assert!(matches!(read(json!({"version": 1})), Decoded::Read(_)), "no device at all is a document");
        assert!(matches!(read(json!({"version": 2, "linked": 7})), Decoded::Foreign));
        for damaged in [
            // Linked and forgotten together.
            json!({"version": 1, "linked": {a.clone(): sound("x")}, "forgotten": {a.clone(): {"device": "d", "name": "x", "at": "2026-12-03T10:00:00Z"}}}),
            // A key that is not one, in capitals, or too short.
            json!({"version": 1, "linked": {a.to_uppercase(): sound("x")}}),
            json!({"version": 1, "linked": {a[2..].to_string(): sound("x")}}),
            // A card that is not one.
            json!({"version": 1, "linked": {a.clone(): {"device": "", "name": "x"}}}),
            json!({"version": 1, "linked": {a.clone(): sound(&"x".repeat(65))}}),
            json!({"version": 1, "linked": {a.clone(): sound("a\nb")}}),
            json!({"version": 1, "linked": {a.clone(): {"name": "x"}}}),
            json!({"version": 1, "forgotten": {b.clone(): {"device": "d", "name": "x"}}}),
            json!({"version": 1, "forgotten": {b: {"device": "d", "name": "x", "at": "yesterday"}}}),
            json!({"version": 0}),
            json!({"linked": {}}),
            json!([]),
        ] {
            assert!(matches!(read(damaged.clone()), Decoded::Damaged), "{damaged}");
        }
        assert!(matches!(read(json!({"version": 1, "linked": {a: sound(&"é".repeat(64))}})), Decoded::Read(_)));
    }

    #[test]
    fn a_card_is_cut_to_the_size_a_card_may_be() {
        let made = Card::new("device-1", &format!("Pixel\n7{}", "é".repeat(100)));
        assert_eq!(made.name.chars().count(), 64);
        assert!(made.name.starts_with("Pixel7é") && made.is_sound());
        assert!(!card("", "x").is_sound() && !card(&"d".repeat(65), "x").is_sound());
        assert!(card("device-1", "").is_sound(), "a device may have no name yet");
    }

    #[test]
    fn linking_a_key_again_tells_its_new_name_and_keeps_its_device() {
        let mut devices = Devices::default();
        assert_eq!(devices.link(key(1), &card("device-1", "Pixel"), &at(0, "device-2")), Linking::Added);
        assert_eq!(devices.link(key(1), &card("device-1", "Pixel"), &at(1, "device-2")), Linking::Unchanged);
        assert_eq!(devices.link(key(1), &card("device-9", "Pixel 7"), &at(2, "device-2")), Linking::Renamed);
        let paired = &devices.linked[&key(1)];
        assert_eq!((paired.device.as_str(), paired.name.as_str()), ("device-1", "Pixel 7"));
        assert!(devices.trusts(&key(1)) && !devices.trusts(&key(2)));
        assert_eq!(devices.ticks().count(), 1);
    }

    #[test]
    fn a_key_forgotten_is_never_linked_again_and_forgetting_takes_it_out_of_the_linked() {
        let mut devices = Devices::default();
        devices.link(key(1), &card("device-1", "Pixel"), &at(0, "device-2"));
        assert!(devices.forget(key(1), "device-2", START));
        assert!(!devices.trusts(&key(1)) && devices.forgets(&key(1)));
        assert_eq!(
            devices.forgotten[&key(1)].name,
            "Pixel",
            "what it was called is kept, for the list of the forgotten"
        );
        assert!(!devices.forget(key(1), "device-2", START), "once");
        assert_eq!(devices.link(key(1), &card("device-1", "Pixel"), &at(5, "device-2")), Linking::Forgotten);
        assert!(!devices.trusts(&key(1)));
        // A key never linked here is forgotten all the same, as the one of this device is.
        assert!(devices.forget(key(2), "device-7", START));
        assert_eq!(devices.forgotten[&key(2)].device, "device-7");
    }

    // The same document from two devices in another order is the same document.
    fn same(a: &(Devices, Vec<Conflict>), b: &(Devices, Vec<Conflict>)) {
        assert_eq!(a.0, b.0);
        let sorted = |conflicts: &[Conflict]| {
            let mut sorted = conflicts.to_vec();
            sorted.sort();
            sorted
        };
        assert_eq!(sorted(&a.1), sorted(&b.1));
    }

    #[test]
    fn two_devices_documents_merge_name_by_name_and_forgetting_wins() {
        let (mut phone, mut computer) = (Devices::default(), Devices::default());
        phone.link(key(1), &card("device-1", "Pixel"), &at(0, "device-2"));
        phone.link(key(2), &card("device-3", "Tablette"), &at(0, "device-2"));
        computer.link(key(1), &card("device-1", "Pixel"), &at(1, "device-4"));
        computer.link(key(3), &card("device-5", "Portable"), &at(1, "device-4"));
        computer.forget(key(2), "device-4", START + time::Duration::hours(1));
        phone.forget(key(2), "device-2", START + time::Duration::hours(2));
        phone.link(key(1), &card("device-1", "Pixel de Léa"), &at(10, "device-2"));
        let (both, conflicts) = merge(phone.clone(), computer.clone());
        same(&(both.clone(), conflicts), &merge(computer, phone));
        assert_eq!(both.linked.keys().copied().collect::<BTreeSet<_>>(), BTreeSet::from([key(1), key(3)]));
        assert_eq!(both.linked[&key(1)].name, "Pixel de Léa", "the later name, by a device that had seen the first");
        assert_eq!(both.forgotten[&key(2)].at, START + time::Duration::hours(1), "the first date it was forgotten");
        assert_eq!(merge(both.clone(), both.clone()), (both, Vec::new()));
    }

    #[test]
    fn two_names_told_by_two_devices_that_had_not_seen_each_other_are_a_conflict() {
        let (mut phone, mut computer) = (Devices::default(), Devices::default());
        phone.link(key(1), &card("device-1", "Pixel"), &at(0, "device-2"));
        computer.link(key(1), &card("device-1", "Mon Pixel"), &at(1, "device-4"));
        let (merged, conflicts) = merge(phone, computer);
        assert_eq!(merged.linked[&key(1)].name, "Mon Pixel");
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].what, format!("linked/{}/name", key(1)), "where it is in the JSON");
        assert!(!conflicts[0].what.contains("Pixel"), "never a name in a conflict");
    }

    // What a newer app added is named where the JSON holds it, as a name is.
    #[test]
    fn a_conflict_over_what_a_newer_app_added_says_where_it_is_in_the_json() {
        let a = key(1);
        let document = |device: &str, nickname: &str| {
            let at = format!("2026-12-03T10:00:00.000Z/0/{device}");
            read_devices(json!({
                "version": 1,
                "linked": {a.to_string(): {
                    "device": "device-1", "name": "Pixel", "nickname": nickname,
                    "marks": {"nickname": {"at": at}},
                }},
            }))
        };
        let (merged, conflicts) = merge(document("device-2", "Léa"), document("device-4", "Max"));
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].what, format!("linked/{a}/nickname"));
        assert_eq!(merged.linked[&a].extra["nickname"], "Max");
    }

    // A device in both lists is not one `decode` reads, but a device that goes has no name left to disagree on.
    #[test]
    fn a_device_that_is_forgotten_gives_no_conflict() {
        let (mut phone, mut computer) = (Devices::default(), Devices::default());
        phone.link(key(1), &card("device-1", "Pixel"), &at(0, "device-2"));
        computer.link(key(1), &card("device-1", "Mon Pixel"), &at(1, "device-4"));
        let mut forgotten = Devices::default();
        forgotten.forget(key(1), "device-1", START);
        phone.forgotten = forgotten.forgotten;
        let (merged, conflicts) = merge(phone, computer);
        assert!(conflicts.is_empty() && merged.linked.is_empty() && merged.forgets(&key(1)));
    }

    // Who a device forgot, no later write brings back: not by a name, a stamp, nor a copy that held it linked.
    #[test]
    fn nothing_written_later_brings_back_a_forgotten_key() {
        let (mut stolen, mut computer) = (Devices::default(), Devices::default());
        stolen.link(key(1), &card("device-1", "Pixel"), &at(0, "device-2"));
        computer.link(key(1), &card("device-1", "Pixel"), &at(0, "device-4"));
        computer.forget(key(1), "device-4", START);
        // Renamed far in the future, after the forgetting, by a device that never heard of it.
        stolen.link(key(1), &card("device-1", "Pixel"), &at(60 * 24 * 365, "device-2"));
        stolen.link(key(1), &card("device-1", "Not stolen"), &at(60 * 24 * 365 + 1, "device-2"));
        assert!(merge(stolen.clone(), computer.clone()).0.forgets(&key(1)));
        assert!(!merge(computer, stolen).0.trusts(&key(1)));
    }

    // Three devices link, rename and forget in any order and meet in any order: the same document at the end, a join,
    // and a key forgotten anywhere is linked nowhere.
    #[test]
    fn documents_meet_in_any_order_to_one_that_never_holds_a_key_both_linked_and_forgotten() {
        for case in 0..cases(300) {
            let mut draw = Draw(case as u64 + 1);
            let names = ["Pixel", "Bureau", "Tablette"];
            let mut docs = [Devices::default(), Devices::default(), Devices::default()];
            let (mut linked_somewhere, mut forgotten_somewhere) = (BTreeSet::new(), BTreeSet::new());
            for step in 0..40 {
                let on = draw.below(3);
                let key = key(1 + draw.below(4) as u8);
                match draw.below(4) {
                    0 | 1 => {
                        let device = format!("device-{on}");
                        let name = names[draw.below(3)];
                        if docs[on].link(key, &card("device-9", name), &at(step, &device)) != Linking::Forgotten {
                            linked_somewhere.insert(key);
                        }
                    }
                    2 => {
                        if docs[on].forget(key, "device-9", START + time::Duration::minutes(draw.below(100) as i64)) {
                            forgotten_somewhere.insert(key);
                        }
                    }
                    _ => {
                        let other = (on + 1 + draw.below(2)) % 3;
                        let merged = merge(docs[on].clone(), docs[other].clone()).0;
                        docs[on] = merged;
                    }
                }
                for doc in &docs {
                    assert!(doc.linked.keys().all(|key| !doc.forgets(key)), "case {case}, step {step}");
                }
            }
            let [a, b, c] = docs;
            let (ab, ba) = (merge(a.clone(), b.clone()), merge(b.clone(), a.clone()));
            same(&ab, &ba);
            let left = merge(merge(a.clone(), b.clone()).0, c.clone());
            let right = merge(a.clone(), merge(b.clone(), c.clone()).0);
            assert_eq!(left.0, right.0, "associative, case {case}");
            assert_eq!(merge(a.clone(), a.clone()).0, a, "idempotent, case {case}");
            let all = merge(merge(c, a).0, b).0;
            assert_eq!(all, left.0, "the order of the meetings changes nothing, case {case}");
            for key in &forgotten_somewhere {
                assert!(all.forgets(key) && !all.trusts(key), "case {case}: a key forgotten anywhere");
            }
            for key in linked_somewhere.difference(&forgotten_somewhere) {
                assert!(all.trusts(key), "case {case}: a key linked and never forgotten");
            }
        }
    }

    #[test]
    fn damaged_documents_are_refused_or_read_without_a_panic() {
        each_damaged(&[V1], 5_000, |bytes| {
            if let Decoded::Read(read) = decode(bytes) {
                let written = encode(&read).unwrap();
                assert!(matches!(decode(&written), Decoded::Read(again) if again == read));
            }
        });
    }
}
