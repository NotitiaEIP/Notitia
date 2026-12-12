use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fmt::Display;
use std::mem;

use serde::{Deserialize, Serialize};
use time::{Date, UtcDateTime};

use super::stamp::Mark;
use super::stamp::register::{Lost, Version};
use super::{Extra, Marks, Meeting, MeetingId, MinutesState, TranscriptLine, civil_date, instant, key};

// Two devices disagreed on a value, and the one kept had not seen the other: the key, and the two devices. Never a
// word of the meeting (product rule 1). Where and when the user learns of it is US-103's.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Conflict {
    pub what: String,
    pub kept: String,
    pub lost: String,
}

pub(crate) struct Merged {
    pub meeting: Meeting,
    pub conflicts: Vec<Conflict>,
}

// Two versions of one meeting as one, by the rules of docs/adr/0020-lien-entre-appareils.md. None for two meetings.
pub(crate) fn merge(a: Meeting, b: Meeting) -> Option<Merged> {
    if a.id != b.id {
        return None;
    }
    let mut merger = Merger::default();
    let meeting = merger.meeting(Parts::from(a), Parts::from(b));
    Some(Merged { meeting, conflicts: merger.conflicts() })
}

fn same<T>(_: &T, _: &T) -> Ordering {
    Ordering::Equal
}

// Values merged one by one, and the conflicts they gave.
#[derive(Default)]
pub(crate) struct Merger {
    conflicts: Vec<Conflict>,
}

impl Merger {
    pub(crate) fn conflicts(self) -> Vec<Conflict> {
        self.conflicts
    }

    pub(crate) fn register<T: PartialEq + Serialize>(
        &mut self,
        what: impl Display,
        a: Version<T>,
        b: Version<T>,
    ) -> Version<T> {
        self.ranked(what, a, b, same, same)
    }

    fn ranked<T: PartialEq + Serialize>(
        &mut self,
        what: impl Display,
        a: Version<T>,
        b: Version<T>,
        rank: impl Fn(&T, &T) -> Ordering,
        tiebreak: impl Fn(&T, &T) -> Ordering,
    ) -> Version<T> {
        let (kept, lost) = a.join(b, rank, tiebreak);
        if let Some(Lost { kept, lost }) = lost {
            self.conflicts.push(Conflict { what: what.to_string(), kept, lost });
        }
        kept
    }

    // What a newer app added: each key its own register, so that a device that never knew a field relays it as it
    // was (ADR 0020, decision 12).
    pub(crate) fn keyed(&mut self, within: &str, a: (Extra, Marks), b: (Extra, Marks)) -> (Extra, Marks) {
        let ((mut extra_a, mut marks_a), (mut extra_b, mut marks_b)) = (a, b);
        let keys: BTreeSet<String> =
            extra_a.keys().chain(extra_b.keys()).chain(marks_a.keys()).chain(marks_b.keys()).cloned().collect();
        // Without marks, a field kept wins over one never known: absent, it was not removed.
        let present = |a: &Option<_>, b: &Option<_>| a.is_some().cmp(&b.is_some());
        let (mut extra, mut marks) = (Extra::new(), Marks::default());
        for key in keys {
            let version =
                |extra: &mut Extra, marks: &mut Marks| Version { value: extra.remove(&key), mark: marks.take(&key) };
            let (a, b) = (version(&mut extra_a, &mut marks_a), version(&mut extra_b, &mut marks_b));
            let kept = self.ranked(format_args!("{within}{key}"), a, b, same, present);
            if let Some(value) = kept.value {
                extra.insert(key.clone(), value);
            }
            marks.put(&key, kept.mark);
        }
        (extra, marks)
    }

    fn meeting(&mut self, a: Parts, b: Parts) -> Meeting {
        let recording = self.ranked(key::RECORDING, a.recording, b.recording, same, further);
        let title = self.register(key::TITLE, a.title, b.title);
        let speakers = self.register(key::SPEAKERS, a.speakers, b.speakers);
        let minutes = self.minutes(a.minutes, b.minutes);
        let (modified_at, device) = a.changed.max(b.changed);
        let (extra, mut marks) = self.keyed("", a.unknown, b.unknown);
        marks.put(key::RECORDING, recording.mark);
        marks.put(key::TITLE, title.mark);
        marks.put(key::SPEAKERS, speakers.mark);
        marks.put(key::MINUTES, minutes.mark);
        let Recording { started_at, offset_minutes, duration_ms, transcribed_ms, transcript } = recording.value;
        Meeting {
            id: a.id,
            started_at,
            offset_minutes,
            duration_ms,
            transcribed_ms,
            // Erased on one side, erased in the merge (product rule 5), from the first erasure.
            audio_erased_at: match (a.erased, b.erased) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
            modified_at,
            device,
            // Never changed once set: the one that is there, and between two the smaller, which is the same whichever
            // is merged first.
            recorded_on: match (a.recorded_on, b.recorded_on) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
            marks,
            title: title.value,
            speakers: speakers.value,
            minutes: minutes.value,
            transcript,
            extra,
        }
    }

    // Written minutes win over any other state. The corrections of their actions merge only between versions of the
    // same write: a version of other minutes lends none, or the order of the merges would change what is kept.
    fn minutes(&mut self, a: Minutes, b: Minutes) -> Version<MinutesState> {
        let corrections = if a.written.same_write(&b.written) {
            let ids = ids(&a.written.value);
            let actions = ids.iter().zip(a.corrections.into_iter().zip(b.corrections));
            actions.map(|(id, (a, b))| self.corrections(id, a, b)).collect()
        } else if a.written.later(&b.written, written, same).is_lt() {
            b.corrections
        } else {
            a.corrections
        };
        let mut kept = self.ranked(key::MINUTES, a.written, b.written, written, same);
        if let MinutesState::Written { minutes } = &mut kept.value {
            minutes.actions.iter_mut().zip(corrections).for_each(|(action, corrections)| {
                let Corrections { done, owner, due, rest: (extra, mut marks) } = corrections;
                (action.done, action.owner, action.due, action.reminder) =
                    (done.value, owner.value, due.value.due, due.value.reminder);
                marks.put(key::DONE, done.mark);
                marks.put(key::OWNER, owner.mark);
                marks.put(key::DUE, due.mark);
                (action.marks, action.extra) = (marks, extra);
            });
        }
        kept
    }

    fn corrections(&mut self, id: &str, a: Corrections, b: Corrections) -> Corrections {
        let within = key::action(id);
        Corrections {
            done: self.register(format_args!("{within}{}", key::DONE), a.done, b.done),
            owner: self.register(format_args!("{within}{}", key::OWNER), a.owner, b.owner),
            due: self.register(format_args!("{within}{}", key::DUE), a.due, b.due),
            rest: self.keyed(&within, a.rest, b.rest),
        }
    }
}

// What the device that records writes of a meeting, as one value.
#[derive(PartialEq, Serialize)]
struct Recording {
    #[serde(with = "instant")]
    started_at: UtcDateTime,
    offset_minutes: Option<i16>,
    duration_ms: u64,
    transcribed_ms: Option<u64>,
    transcript: Vec<TranscriptLine>,
}

// Between two versions of one stamp, as two never marked: the one heard whole, then heard further, then longer, then
// with more lines.
fn further(a: &Recording, b: &Recording) -> Ordering {
    let progress = |recording: &Recording| {
        let heard = recording.transcribed_ms;
        (heard.is_none(), heard, recording.duration_ms, recording.transcript.len())
    };
    progress(a).cmp(&progress(b))
}

fn written(a: &MinutesState, b: &MinutesState) -> Ordering {
    is_written(a).cmp(&is_written(b))
}

// What ranks minutes over any date: written, they win over minutes still owed or failed.
pub(crate) fn is_written(minutes: &MinutesState) -> bool {
    matches!(minutes, MinutesState::Written { .. })
}

// The due date of an action and its reminder: one value, since a reminder leaves with its date.
#[derive(PartialEq, Serialize)]
struct Deadline {
    #[serde(with = "civil_date")]
    due: Option<Date>,
    reminder: bool,
}

// What the user corrects of an action, apart from what the writer wrote of it.
struct Corrections {
    done: Version<bool>,
    owner: Version<Option<String>>,
    due: Version<Deadline>,
    rest: (Extra, Marks),
}

// The minutes as their writer wrote them, the corrections of their actions taken out, in the same order.
struct Minutes {
    written: Version<MinutesState>,
    corrections: Vec<Corrections>,
}

fn ids(minutes: &MinutesState) -> Vec<&str> {
    match minutes {
        MinutesState::Written { minutes } => minutes.actions.iter().map(|action| action.id.as_str()).collect(),
        _ => Vec::new(),
    }
}

impl Minutes {
    fn split(mut minutes: MinutesState, mark: Option<Mark>) -> Self {
        let actions = match &mut minutes {
            MinutesState::Written { minutes } => minutes.actions.as_mut_slice(),
            _ => &mut [],
        };
        let corrections = actions
            .iter_mut()
            .map(|action| {
                let mut marks = mem::take(&mut action.marks);
                // Even a reminder written before it left with its date.
                let due = action.due.take();
                let reminder = mem::take(&mut action.reminder) && due.is_some();
                Corrections {
                    done: Version { value: mem::take(&mut action.done), mark: marks.take(key::DONE) },
                    owner: Version { value: action.owner.take(), mark: marks.take(key::OWNER) },
                    due: Version { value: Deadline { due, reminder }, mark: marks.take(key::DUE) },
                    rest: (mem::take(&mut action.extra), marks),
                }
            })
            .collect();
        Self { written: Version { value: minutes, mark }, corrections }
    }
}

// A meeting taken apart into its values.
struct Parts {
    id: MeetingId,
    recording: Version<Recording>,
    title: Version<Option<String>>,
    speakers: Version<Vec<String>>,
    minutes: Minutes,
    erased: Option<UtcDateTime>,
    changed: (UtcDateTime, String),
    recorded_on: Option<String>,
    // What a newer app added, and the marks of what this one does not know.
    unknown: (Extra, Marks),
}

impl From<Meeting> for Parts {
    // Every field named: a field added to the meeting does not compile until its merge is decided.
    fn from(meeting: Meeting) -> Self {
        let Meeting {
            id,
            started_at,
            offset_minutes,
            duration_ms,
            transcribed_ms,
            audio_erased_at,
            modified_at,
            device,
            recorded_on,
            mut marks,
            title,
            speakers,
            minutes,
            transcript,
            extra,
        } = meeting;
        let recording = Recording { started_at, offset_minutes, duration_ms, transcribed_ms, transcript };
        Self {
            id,
            recording: Version { value: recording, mark: marks.take(key::RECORDING) },
            title: Version { value: title, mark: marks.take(key::TITLE) },
            speakers: Version { value: speakers, mark: marks.take(key::SPEAKERS) },
            minutes: Minutes::split(minutes, marks.take(key::MINUTES)),
            erased: audio_erased_at,
            changed: (modified_at, device),
            recorded_on,
            unknown: (extra, marks),
        }
    }
}

#[cfg(test)]
mod history;

#[cfg(test)]
mod tests {
    use serde_json::json;
    use time::macros::{date, utc_datetime};

    use super::*;
    use crate::meeting::stamps::{mark, marks, stamp};
    use crate::meeting::testing::{meeting, written};
    use crate::meeting::{Action, ActionId, Stamp};

    const NOW: UtcDateTime = utc_datetime!(2026-12-02 10:00);

    fn at(minute: u8, device: &str) -> Stamp {
        stamp(NOW.replace_minute(minute).unwrap(), 0, device)
    }

    fn merged(a: &Meeting, b: &Meeting) -> Merged {
        merge(a.clone(), b.clone()).unwrap()
    }

    fn titled(title: &str, at: Stamp, seen: &[Stamp]) -> Meeting {
        Meeting { title: Some(title.into()), marks: marks(&[(key::TITLE, mark(at, seen))]), ..meeting("recorded-1") }
    }

    fn first(meeting: &mut Meeting) -> &mut Action {
        let MinutesState::Written { minutes } = &mut meeting.minutes else { panic!("not written") };
        &mut minutes.actions[0]
    }

    fn conflict(what: &str, kept: &str, lost: &str) -> Conflict {
        Conflict { what: what.into(), kept: kept.into(), lost: lost.into() }
    }

    #[test]
    fn the_device_that_recorded_a_meeting_is_the_one_that_is_known_and_the_smaller_of_two_whatever_the_order() {
        let recorded = |device: Option<&str>| Meeting { recorded_on: device.map(Into::into), ..meeting("recorded-1") };
        let (nobody, one, two) = (recorded(None), recorded(Some("phone-1")), recorded(Some("phone-2")));
        let kept = |a: &Meeting, b: &Meeting| merged(a, b).meeting.recorded_on;
        for (a, b, expected) in [(&nobody, &one, &one), (&one, &two, &one), (&nobody, &nobody, &nobody)] {
            assert_eq!(kept(a, b), expected.recorded_on);
            assert_eq!(kept(b, a), expected.recorded_on);
        }
        let left = merged(&merged(&two, &nobody).meeting, &one).meeting;
        let right = merged(&two, &merged(&nobody, &one).meeting).meeting;
        assert_eq!((left.recorded_on.as_deref(), right.recorded_on.as_deref()), (Some("phone-1"), Some("phone-1")));
    }

    #[test]
    fn two_meetings_are_not_merged() {
        assert!(merge(meeting("recorded-1"), meeting("recorded-2")).is_none());
    }

    #[test]
    fn a_meeting_merged_with_itself_is_itself() {
        let mut marked = titled("Point produit", at(5, "phone-1"), &[at(1, "computer-1")]);
        first(&mut marked).marks = marks(&[(key::DONE, mark(at(2, "computer-1"), &[]))]);
        first(&mut marked).done = true;
        let itself = merged(&marked, &marked);
        assert_eq!((itself.meeting, itself.conflicts), (marked, Vec::new()));
    }

    #[test]
    fn two_values_changed_on_two_sides_are_both_kept() {
        let renamed = titled("Point produit", at(5, "computer-1"), &[]);
        let mut checked = meeting("recorded-1");
        first(&mut checked).done = true;
        first(&mut checked).marks = marks(&[(key::DONE, mark(at(6, "phone-1"), &[]))]);
        let both = merged(&renamed, &checked);
        let mut expected = renamed.clone();
        *first(&mut expected) = first(&mut checked).clone();
        assert_eq!((both.meeting, both.conflicts), (expected, Vec::new()));
    }

    // The gap of a register on the whole minutes: two corrections of two actions of the same minutes.
    #[test]
    fn two_actions_of_the_same_minutes_corrected_on_two_sides_keep_both_corrections() {
        let base = Meeting { minutes: written(&["Préparer la démo", "Réserver la salle"]), ..meeting("recorded-1") };
        let (mut checked, mut owned) = (base.clone(), base.clone());
        first(&mut checked).done = true;
        first(&mut checked).marks = marks(&[(key::DONE, mark(at(6, "phone-1"), &[]))]);
        let MinutesState::Written { minutes } = &mut owned.minutes else { panic!("not written") };
        minutes.actions[1].owner = Some("Nathan".into());
        minutes.actions[1].marks = marks(&[(key::OWNER, mark(at(5, "computer-1"), &[]))]);
        let both = merged(&checked, &owned).meeting;
        let MinutesState::Written { minutes } = &both.minutes else { panic!("not written") };
        assert!(minutes.actions[0].done);
        assert_eq!(minutes.actions[1].owner.as_deref(), Some("Nathan"));
    }

    #[test]
    fn the_same_value_changed_on_two_sides_unseen_keeps_the_latest_and_tells() {
        let (early, late) = (titled("Point produit", at(5, "computer-1"), &[]), titled("Revue", at(6, "phone-1"), &[]));
        for (a, b) in [(&early, &late), (&late, &early)] {
            let both = merged(a, b);
            assert_eq!(both.meeting.title.as_deref(), Some("Revue"));
            assert_eq!(both.conflicts, [conflict(key::TITLE, "phone-1", "computer-1")]);
            // What was overwritten is now seen: merged again, it tells nothing more.
            assert_eq!(merged(&both.meeting, &early).conflicts, []);
        }
    }

    #[test]
    fn a_value_seen_before_it_was_replaced_gives_no_conflict() {
        let early = titled("Point produit", at(5, "computer-1"), &[]);
        let late = titled("Revue", at(6, "phone-1"), &[at(5, "computer-1")]);
        assert_eq!(merged(&early, &late).conflicts, []);
    }

    // A single date « seen up to » would say 10:05, and lose the computer's title of 10:00 without a word.
    #[test]
    fn a_device_that_wrote_twice_without_seeing_the_other_still_gives_a_conflict() {
        let computer = titled("Point produit", at(0, "computer-1"), &[]);
        let phone = titled("Revue de sprint", at(6, "phone-1"), &[]);
        assert_eq!(merged(&computer, &phone).conflicts, [conflict(key::TITLE, "phone-1", "computer-1")]);
    }

    #[test]
    fn two_values_of_one_stamp_are_a_conflict() {
        let (a, b) = (titled("Point produit", at(5, "phone-1"), &[]), titled("Revue", at(5, "phone-1"), &[]));
        let both = merged(&a, &b);
        assert_eq!(both.conflicts.len(), 1);
        assert_eq!(merged(&b, &a).meeting, both.meeting);
    }

    #[test]
    fn a_value_never_marked_loses_to_a_marked_one_without_a_conflict() {
        let legacy = Meeting { title: Some("Point produit".into()), ..meeting("recorded-1") };
        let marked = titled("Revue", stamp(UtcDateTime::UNIX_EPOCH, 0, "tablet-1"), &[]);
        let both = merged(&legacy, &marked);
        assert_eq!((both.meeting.title.as_deref(), both.conflicts), (Some("Revue"), Vec::new()));
    }

    #[test]
    fn written_minutes_are_never_replaced_by_minutes_still_owed() {
        let written = Meeting { marks: marks(&[(key::MINUTES, mark(at(1, "phone-1"), &[]))]), ..meeting("recorded-1") };
        let owed = Meeting {
            minutes: MinutesState::Writing,
            marks: marks(&[(key::MINUTES, mark(at(9, "computer-1"), &[]))]),
            ..meeting("recorded-1")
        };
        let both = merged(&written, &owed);
        assert_eq!((&both.meeting.minutes, both.conflicts), (&written.minutes, Vec::new()));
        // What the owed minutes' writer had seen stays known.
        assert_eq!(both.meeting.marks, marks(&[(key::MINUTES, mark(at(1, "phone-1"), &[at(9, "computer-1")]))]));
    }

    #[test]
    fn of_two_written_minutes_the_latest_wins_and_tells_if_the_other_was_unseen() {
        let older = Meeting { marks: marks(&[(key::MINUTES, mark(at(1, "phone-1"), &[]))]), ..meeting("recorded-1") };
        let newer = Meeting {
            minutes: written(&["Réserver la salle"]),
            marks: marks(&[(key::MINUTES, mark(at(2, "computer-1"), &[]))]),
            ..meeting("recorded-1")
        };
        let mut corrected = older.clone();
        first(&mut corrected).done = true;
        first(&mut corrected).marks = marks(&[(key::DONE, mark(at(3, "phone-1"), &[]))]);
        let both = merged(&corrected, &newer);
        assert_eq!(both.meeting.minutes, newer.minutes);
        assert_eq!(both.conflicts, [conflict(key::MINUTES, "computer-1", "phone-1")]);
    }

    // The same minutes written twice, with other minutes between: the earlier write lends nothing to the later one,
    // or what is kept would depend on the order of the merges.
    #[test]
    fn only_the_same_write_of_the_minutes_lends_its_corrections() {
        let minutes = |at| marks(&[(key::MINUTES, mark(at, &[]))]);
        let mut first_write = Meeting { marks: minutes(at(1, "phone-1")), ..meeting("recorded-1") };
        first(&mut first_write).done = true;
        first(&mut first_write).marks = marks(&[(key::DONE, mark(at(2, "phone-1"), &[]))]);
        let other = Meeting {
            minutes: written(&["Réserver la salle"]),
            marks: minutes(at(3, "computer-1")),
            ..meeting("recorded-1")
        };
        let again = Meeting { marks: minutes(at(4, "phone-1")), ..meeting("recorded-1") };
        let left = merged(&merged(&first_write, &other).meeting, &again).meeting;
        let right = merged(&first_write, &merged(&other, &again).meeting).meeting;
        assert_eq!(left, right);
        assert!(!first(&mut left.clone()).done);
    }

    #[test]
    fn a_meeting_heard_again_does_not_go_back_to_an_older_copy() {
        let whole = meeting("recorded-1");
        let again = Meeting {
            transcribed_ms: Some(0),
            minutes: MinutesState::Writing,
            marks: marks(&[(key::RECORDING, mark(at(5, "phone-1"), &[]))]),
            ..meeting("recorded-1")
        };
        assert_eq!(merged(&whole, &again).meeting.transcribed_ms, Some(0));
    }

    #[test]
    fn of_two_copies_never_marked_the_one_heard_further_wins() {
        let ahead = Meeting { transcribed_ms: Some(60_000), ..meeting("recorded-1") };
        let behind = Meeting { transcribed_ms: Some(30_000), duration_ms: 90 * 60_000, ..meeting("recorded-1") };
        let whole = meeting("recorded-1");
        assert_eq!(merged(&ahead, &behind).meeting.transcribed_ms, Some(60_000));
        assert_eq!(merged(&behind, &whole).meeting.transcribed_ms, None);
    }

    #[test]
    fn an_audio_erased_on_one_side_is_erased_in_the_merge_from_the_first_erasure() {
        let kept = meeting("recorded-1");
        let erased = |at| Meeting { audio_erased_at: Some(at), ..meeting("recorded-1") };
        assert_eq!(merged(&kept, &erased(NOW)).meeting.audio_erased_at, Some(NOW));
        let earlier = NOW - time::Duration::DAY;
        assert_eq!(merged(&erased(NOW), &erased(earlier)).meeting.audio_erased_at, Some(earlier));
    }

    #[test]
    fn a_merge_never_gives_a_reminder_without_a_date() {
        // Left so by an app before a reminder left with its date.
        let mut legacy = meeting("recorded-1");
        first(&mut legacy).reminder = true;
        assert!(!first(&mut merged(&legacy, &legacy).meeting).reminder);
        // Marked, the date and its reminder leave together.
        let mut dated = meeting("recorded-1");
        (first(&mut dated).due, first(&mut dated).reminder) = (Some(date!(2026 - 12 - 14)), true);
        first(&mut dated).marks = marks(&[(key::DUE, mark(at(4, "phone-1"), &[]))]);
        let mut undated = meeting("recorded-1");
        first(&mut undated).marks = marks(&[(key::DUE, mark(at(5, "computer-1"), &[]))]);
        let action = first(&mut merged(&dated, &undated).meeting).clone();
        assert_eq!((action.due, action.reminder), (None, false));
    }

    #[test]
    fn what_a_newer_app_added_is_relayed_by_a_device_that_never_knew_it() {
        let mut newer = meeting("recorded-1");
        newer.extra.insert("color".into(), json!("blue"));
        newer.extra.insert("pinned".into(), json!(true));
        newer.marks = marks(&[("pinned", mark(at(3, "tablet-1"), &[]))]);
        // Changed since, by an app that knows neither field.
        let older = Meeting { modified_at: NOW, ..titled("Revue", at(9, "phone-1"), &[]) };
        let both = merged(&newer, &older);
        assert_eq!((both.meeting.modified_at, both.meeting.title.as_deref()), (NOW, Some("Revue")));
        assert_eq!((both.meeting.extra, both.conflicts), (newer.extra.clone(), Vec::new()));
    }

    #[test]
    fn a_field_a_newer_app_marks_is_merged_as_any_value() {
        let mut pinned = meeting("recorded-1");
        pinned.extra.insert("pinned".into(), json!(true));
        pinned.marks = marks(&[("pinned", mark(at(3, "tablet-1"), &[]))]);
        let mut unpinned = meeting("recorded-1");
        unpinned.marks = marks(&[("pinned", mark(at(5, "computer-1"), &[]))]);
        // Marked, an absent field was removed: the latest write wins, and the one it had not seen is told.
        let both = merged(&pinned, &unpinned);
        assert_eq!(both.meeting.extra.get("pinned"), None);
        assert_eq!(both.conflicts, [conflict("pinned", "computer-1", "tablet-1")]);
    }

    #[test]
    fn a_conflict_names_the_key_and_the_devices_never_the_meeting() {
        let mut a = meeting("recorded-1");
        first(&mut a).owner = Some("Nathan".into());
        first(&mut a).marks = marks(&[(key::OWNER, mark(at(5, "phone-1"), &[]))]);
        let mut b = meeting("recorded-1");
        first(&mut b).owner = Some("Lucas".into());
        first(&mut b).marks = marks(&[(key::OWNER, mark(at(6, "computer-1"), &[]))]);
        let id = ActionId::of_rank(0);
        let what = format!("actions/{}/owner", id.as_str());
        assert_eq!(merged(&a, &b).conflicts, [conflict(&what, "computer-1", "phone-1")]);
    }
}
