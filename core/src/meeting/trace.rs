use std::cmp::Ordering;
use std::mem;

use serde::{Deserialize, Serialize};

use super::merge::{Conflict, Merger, is_written};
use super::stamp::register::{Version, joined};
use super::{Extra, Marks, Meeting, Stamp, key};
use crate::format::versioned;

// Raised when a change would make an older app misread a newer trace. A field only added does not raise it.
const VERSION: u32 = 1;

// What a deletion leaves of a meeting (docs/adr/0020-lien-entre-appareils.md, rule 14): when and where it was deleted,
// and the mark of each value the deleting device held, under the path a conflict names it by. Value by value, not one
// stamp per device: a write comes after the value it replaces without taking the clock there, so the stamps of one
// device do not rise from one value to the next. Stamps and names, never a word of the meeting (product rule 1).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Trace {
    at: Stamp,
    // Whether its minutes were written, which ranks them over any date as in a merge. Its marks hold the actions of
    // these minutes alone: an action is named by its rank, and the first action of other minutes is another value.
    #[serde(default, skip_serializing_if = "is_false")]
    written: bool,
    #[serde(default, skip_serializing_if = "Marks::is_empty")]
    marks: Marks,
    // What a newer app says of a deletion: kept, and joined as any field it adds to a meeting.
    #[serde(flatten)]
    extra: Extra,
}

impl Trace {
    // Of the meeting as this device deletes it.
    pub(crate) fn of(meeting: &Meeting, at: Stamp) -> Self {
        let mut marks = Marks::default();
        meeting.marked().for_each(|(path, mark)| marks.put(&path, Some(mark.clone())));
        Self { at, written: is_written(&meeting.minutes), marks, extra: Extra::new() }
    }

    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        versioned::encode(self, VERSION)
    }

    // None for a trace damaged or of another version: it stays as it is, its meeting deleted.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        versioned::decode(bytes, VERSION)
    }

    pub(crate) fn ticks(&self) -> impl Iterator<Item = u64> + '_ {
        self.marks.ticks().chain([self.at.tick()])
    }

    // A copy of the meeting, which the deletion wins over: each of its values the trace had not seen is lost unseen,
    // the device that deleted kept over the one that wrote it. The actions of other minutes are lost with them, as in a
    // merge. Seen from now on, so that the copy, sent again before its device learns of the deletion, tells nothing.
    pub(crate) fn took(&mut self, meeting: &Meeting) -> Vec<Conflict> {
        let copy = Self::of(meeting, self.at.clone());
        let same_minutes = self.minutes().same_write(&copy.minutes());
        let conflicts = meeting
            .marked()
            .filter(|(path, _)| same_minutes || !is_action(path))
            .filter(|(path, mark)| mark.unseen_by(self.marks.get(path)))
            .map(|(what, mark)| Conflict { what, kept: self.at.device().to_owned(), lost: mark.device().to_owned() })
            .collect();
        self.absorb(copy);
        conflicts
    }

    // Two traces of one meeting as one: the latest deletion, and all that either had seen. Commutative, associative
    // and idempotent, as every merge.
    pub(crate) fn join(mut self, other: Self) -> Self {
        self.absorb(other);
        self
    }

    fn absorb(&mut self, other: Self) {
        let Self { at, written, mut marks, extra } = other;
        let theirs = Version { value: written, mark: marks.take(key::MINUTES) };
        let mine = Version { value: self.written, mark: self.marks.take(key::MINUTES) };
        // As Merger::minutes does: the actions of one write of the minutes merge, those of other minutes go with them.
        if !mine.same_write(&theirs) {
            let lost = if mine.later(&theirs, Ord::cmp, same) == Ordering::Less { &mut self.marks } else { &mut marks };
            lost.retain(|path| !is_action(path));
        }
        let (minutes, _) = mine.join(theirs, Ord::cmp, same);
        let paths: Vec<String> = marks.keys().cloned().collect();
        for path in paths {
            let known = self.marks.take(&path);
            self.marks.put(&path, joined(known, marks.take(&path)));
        }
        self.written = minutes.value;
        self.marks.put(key::MINUTES, minutes.mark);
        self.at = self.at.clone().max(at);
        let mine = mem::take(&mut self.extra);
        (self.extra, _) = Merger::default().keyed("", (mine, Marks::default()), (extra, Marks::default()));
    }

    fn minutes(&self) -> Version<bool> {
        Version { value: self.written, mark: self.marks.get(key::MINUTES).cloned() }
    }
}

// What the simulation of the link reads of a trace, apart from its code.
#[cfg(test)]
impl Trace {
    pub(crate) fn at(&self) -> &Stamp {
        &self.at
    }

    // Whether its minutes were written, and when.
    pub(crate) fn minutes_written(&self) -> (bool, Option<Stamp>) {
        (self.written, self.marks.get(key::MINUTES).map(|mark| mark.at().clone()))
    }
}

fn is_action(path: &str) -> bool {
    path.starts_with(key::ACTIONS)
}

fn is_false(value: &bool) -> bool {
    !value
}

fn same(_: &bool, _: &bool) -> Ordering {
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use time::UtcDateTime;
    use time::macros::utc_datetime;

    use super::*;
    use crate::meeting::stamps::{mark, marks, stamp};
    use crate::meeting::testing::meeting;
    use crate::meeting::{Action, ActionId, MinutesState, key};
    use crate::testing::{Draw, cases, each_damaged};

    // What the first app to keep the deletions wrote: a deletion by the phone of a meeting whose title the computer
    // gave after seeing the phone's, and whose first action the phone checked.
    const V1: &[u8] = include_bytes!("../../tests/fixtures/trace-v1.json");
    const NOW: UtcDateTime = utc_datetime!(2026-12-02 10:00);

    fn at(minute: u8, device: &str) -> Stamp {
        stamp(NOW.replace_minute(minute).unwrap(), 0, device)
    }

    fn done_path() -> String {
        format!("{}{}", key::action(ActionId::of_rank(0).as_str()), key::DONE)
    }

    fn first_action(meeting: &mut Meeting) -> &mut Action {
        let MinutesState::Written { minutes } = &mut meeting.minutes else { panic!("not written") };
        &mut minutes.actions[0]
    }

    // The witness's meeting, before its deletion.
    fn deleted() -> Meeting {
        let mut deleted = Meeting {
            title: Some("Revue".into()),
            marks: marks(&[(key::TITLE, mark(at(5, "computer-1"), &[at(1, "phone-1")]))]),
            ..meeting("recorded-1")
        };
        first_action(&mut deleted).marks = marks(&[(key::DONE, mark(at(3, "phone-1"), &[]))]);
        deleted
    }

    fn conflict(what: &str, kept: &str, lost: &str) -> Conflict {
        Conflict { what: what.into(), kept: kept.into(), lost: lost.into() }
    }

    #[test]
    fn the_witness_of_the_first_version_is_the_trace_of_its_meeting_and_written_back_to_the_byte() {
        let read = Trace::decode(V1).unwrap();
        assert_eq!(read, Trace::of(&deleted(), at(9, "phone-1")));
        assert_eq!(read.encode().unwrap(), V1);
    }

    #[test]
    fn a_meeting_never_marked_nor_written_leaves_its_date_alone() {
        let owed = Meeting { minutes: MinutesState::Writing, ..meeting("recorded-1") };
        let trace = Trace::of(&owed, at(9, "phone-1"));
        assert_eq!(trace.encode().unwrap(), br#"{"version":1,"at":"2026-12-02T10:09:00.000Z/0/phone-1"}"#);
    }

    #[test]
    fn what_a_newer_app_added_to_a_trace_is_kept_and_joined() {
        let mut newer: serde_json::Value = serde_json::from_slice(V1).unwrap();
        newer["by"] = json!("Lucas");
        let read = Trace::decode(newer.to_string().as_bytes()).unwrap();
        assert_eq!(read.extra.get("by"), Some(&json!("Lucas")));
        let joined = Trace::of(&deleted(), at(9, "phone-1")).join(read.clone());
        assert_eq!(joined, read);
    }

    #[test]
    fn a_trace_damaged_or_of_another_version_is_not_read() {
        for unread in [&br#"{"version":2,"at":"2026-12-02T10:09:00.000Z/0/phone-1"}"#[..], br#"{"version":1}"#, b""] {
            assert_eq!(Trace::decode(unread), None);
        }
        each_damaged(&[V1], 5_000, |bytes| {
            if let Some(read) = Trace::decode(bytes) {
                assert_eq!(Trace::decode(&read.encode().unwrap()), Some(read));
            }
        });
    }

    #[test]
    fn a_copy_tells_the_values_the_deletion_had_not_seen_once() {
        let mut trace = Trace::of(&deleted(), at(9, "phone-1"));
        let mut copy = deleted();
        // Renamed again on the computer, the action's owner given on the tablet, unseen by the phone; the check of
        // the phone and a value never marked, seen or never lost.
        copy.marks = marks(&[(key::TITLE, mark(at(7, "computer-1"), &[at(1, "phone-1")]))]);
        first_action(&mut copy).marks.put(key::OWNER, Some(mark(at(8, "tablet-1"), &[])));
        copy.title = Some("Point produit".into());
        let told = trace.took(&copy);
        let owner = format!("{}{}", key::action(ActionId::of_rank(0).as_str()), key::OWNER);
        assert_eq!(told, [conflict(key::TITLE, "phone-1", "computer-1"), conflict(&owner, "phone-1", "tablet-1")]);
        assert_eq!(trace.took(&copy), []);
        // What it saw of the title is the computer's two writes: the first one, sent late, tells nothing either.
        assert_eq!(trace.took(&deleted()), []);
    }

    #[test]
    fn a_copy_of_what_the_deletion_held_tells_nothing() {
        let mut trace = Trace::of(&deleted(), at(9, "phone-1"));
        let mut earlier = deleted();
        earlier.marks = marks(&[(key::TITLE, mark(at(1, "phone-1"), &[]))]);
        assert_eq!(trace.took(&earlier), []);
        assert_eq!(trace.took(&meeting("recorded-1")), []);
        assert_eq!(trace, Trace::of(&deleted(), at(9, "phone-1")));
    }

    // Traces drawn among a few marks of a few devices, as deletions on several devices of copies merged in any order.
    fn drawn(draw: &mut Draw) -> Trace {
        let devices = ["phone-1", "computer-1", "tablet-1"];
        let any = |draw: &mut Draw| at(draw.below(4) as u8, devices[draw.below(3)]);
        let mut copy = meeting("recorded-1");
        for key in [key::TITLE, key::RECORDING, key::MINUTES] {
            if draw.below(3) > 0 {
                let seen: Vec<Stamp> = (0..draw.below(3)).map(|_| any(draw)).collect();
                copy.marks.put(key, Some(mark(any(draw), &seen)));
            }
        }
        if draw.below(2) == 0 {
            first_action(&mut copy).marks.put(key::DONE, Some(mark(any(draw), &[])));
        }
        if draw.below(4) == 0 {
            copy.minutes = MinutesState::Writing;
        }
        let mut trace = Trace::of(&copy, any(draw));
        if draw.below(3) == 0 {
            trace.extra.insert("by".into(), json!(devices[draw.below(3)]));
        }
        trace
    }

    #[test]
    fn traces_join_as_a_merge_does_whatever_the_order() {
        let mut draw = Draw(0x0074_7261_6365);
        for _ in 0..cases(2_000) {
            let (a, b, c) = (drawn(&mut draw), drawn(&mut draw), drawn(&mut draw));
            assert_eq!(a.clone().join(b.clone()), b.clone().join(a.clone()), "commutative");
            assert_eq!(a.clone().join(a.clone()), a, "idempotent");
            let left = a.clone().join(b.clone()).join(c.clone());
            assert_eq!(left, a.join(b.join(c)), "associative");
            assert_eq!(Trace::decode(&left.encode().unwrap()), Some(left));
        }
    }

    // The phone renames over the computer's title, three days ahead: its write takes the stamp after it, without taking
    // the clock there, and its next write, of another value, comes long before. A deletion that saw the first had not
    // seen the second: one stamp per device would hide it.
    #[test]
    fn a_write_seen_of_one_value_hides_none_of_another_by_the_same_device() {
        let ahead = NOW + time::Duration::days(3);
        let mut renamed = deleted();
        renamed.marks = marks(&[(key::TITLE, mark(stamp(ahead, 1, "phone-1"), &[stamp(ahead, 0, "computer-1")]))]);
        let mut trace = Trace::of(&renamed, at(9, "tablet-1"));
        first_action(&mut renamed).marks.put(key::OWNER, Some(mark(at(8, "phone-1"), &[])));
        let owner = format!("{}{}", key::action(ActionId::of_rank(0).as_str()), key::OWNER);
        assert_eq!(trace.took(&renamed), [conflict(&owner, "tablet-1", "phone-1")]);
    }

    // The minutes of the witness, as `marks` puts it: drafted on the phone, the first action checked on the tablet.
    fn drafted(minutes: Stamp, seen: &[Stamp], done: Stamp) -> Meeting {
        let mut copy = Meeting { marks: marks(&[(key::MINUTES, mark(minutes, seen))]), ..meeting("recorded-1") };
        first_action(&mut copy).marks = marks(&[(key::DONE, mark(done, &[]))]);
        copy
    }

    // The tablet, in 1970, checked the first action of the first minutes over the computer's check, three days ahead:
    // its stamp follows the computer's, its clock left behind. The minutes written again, its checks of the new first
    // action come long before. Two actions of the same rank are two values: one stamp the tablet gave the first never
    // hides that it had not seen the second.
    #[test]
    fn the_actions_of_other_minutes_never_hide_one_of_the_minutes_kept() {
        let ahead = stamp(NOW + time::Duration::days(3), 1, "tablet-1");
        let (then, later) =
            (stamp(UtcDateTime::UNIX_EPOCH, 0, "tablet-1"), stamp(UtcDateTime::UNIX_EPOCH, 9, "tablet-1"));
        let mut trace = Trace::of(&drafted(at(1, "phone-1"), &[], ahead), at(9, "phone-1"));
        // The minutes written again, which the phone had not seen: their loss is told once, not that of their actions.
        let again = drafted(at(5, "phone-1"), &[at(1, "phone-1")], then);
        let minutes = conflict(key::MINUTES, "phone-1", "phone-1");
        assert_eq!(trace.took(&again), [minutes]);
        assert_eq!(
            trace.took(&drafted(at(5, "phone-1"), &[at(1, "phone-1")], later)),
            [conflict(&done_path(), "phone-1", "tablet-1")]
        );
        // The first minutes, sent late: lost to the second, as a merge loses them, whatever their actions say.
        assert_eq!(
            trace.took(&drafted(at(1, "phone-1"), &[], stamp(NOW + time::Duration::days(3), 9, "tablet-1"))),
            []
        );
    }

    // Minutes asked again later lose to the minutes written, which keep their actions: a check of them unseen is told.
    #[test]
    fn written_minutes_keep_their_actions_over_minutes_asked_again() {
        let mut trace = Trace::of(&drafted(at(1, "phone-1"), &[], at(2, "phone-1")), at(9, "phone-1"));
        let asked = Meeting {
            minutes: MinutesState::Writing,
            marks: marks(&[(key::MINUTES, mark(at(6, "computer-1"), &[at(1, "phone-1")]))]),
            ..meeting("recorded-1")
        };
        assert_eq!(trace.took(&asked), [conflict(key::MINUTES, "phone-1", "computer-1")]);
        let checked = drafted(at(1, "phone-1"), &[], at(7, "tablet-1"));
        assert_eq!(trace.took(&checked), [conflict(&done_path(), "phone-1", "tablet-1")]);
    }

    #[test]
    fn a_joined_trace_has_seen_what_either_had() {
        let phone = Trace::of(&deleted(), at(9, "phone-1"));
        let mut renamed = deleted();
        renamed.marks = marks(&[(key::TITLE, mark(at(8, "tablet-1"), &[at(5, "computer-1")]))]);
        let mut both = phone.join(Trace::of(&renamed, at(9, "tablet-1")));
        assert_eq!(both.at, at(9, "tablet-1"));
        for copy in [deleted(), renamed] {
            assert_eq!(both.took(&copy), []);
        }
        assert!(both.marks.keys().any(|path| *path == done_path()));
    }
}
