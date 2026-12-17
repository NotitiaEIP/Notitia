use serde::Deserialize;
use time::{Date, UtcDateTime};

use super::{
    Action, ActionId, ActionSource, Edited, Extra, Marks, Meeting, MeetingId, Minutes, MinutesState, Stamp,
    TranscriptLine, civil_date, key,
};
use crate::{actions, people};

// Bounds on what the user retypes, longer than any minutes the core writes: a window gone wrong cannot fill the disk.
const LONGEST_TEXT: usize = 20_000;
const MOST_DECISIONS: usize = 50;
const MOST_LINES: usize = 20_000;

// What an app or the recorder asks of the meetings. A value, never a function: it crosses the bridge as text, and
// is read here as it stands. tests/fixtures/bridge/changes.json holds one of each kind, which every app writes in
// its own tests: a change of shape here is a change of the bridge.
#[derive(Deserialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Change {
    Edit {
        meeting: MeetingId,
        edit: Edit,
    },
    // For good, its file too.
    Delete {
        meetings: Vec<MeetingId>,
    },
    // Minutes that failed, or that an app older than the core never wrote: owed again, to the next writer.
    Rewrite {
        meeting: MeetingId,
    },
    // Samples: changed like the others for as long as the app runs, never written.
    Lend {
        meetings: Vec<Meeting>,
    },
    // The audio of the meetings past what the user keeps erased, their lines and minutes kept: sent by the app once it
    // opens, then every hour. The session's, which spares the meeting being recorded: it reaches the meetings as one
    // Erased each.
    Tidy,
    // The recorder's own, at its first sound and then as the audio grows: never read from an app.
    #[serde(skip)]
    Begin {
        id: MeetingId,
        started_at: UtcDateTime,
        offset_minutes: i16,
    },
    #[serde(skip)]
    Lasted {
        meeting: MeetingId,
        duration_ms: u64,
    },
    // What the core heard of a meeting, never read from an app: lines to add after the others, from the edge it had
    // reached. Made nothing of unless the meeting is heard up to `from_ms`, so a window is never added twice. `until_ms`
    // None: the transcript is whole.
    #[serde(skip)]
    Heard {
        meeting: MeetingId,
        lines: Vec<TranscriptLine>,
        from_ms: u64,
        until_ms: Option<u64>,
    },
    // The minutes the core wrote, never read from an app. Made nothing of unless they are still owed: a meeting heard
    // whole, kept in a file, its minutes writing.
    #[serde(skip)]
    Drafted {
        meeting: MeetingId,
        minutes: MinutesDraft,
    },
    // Minutes owed of a meeting never heard, left so by an app before the core's or by one without an engine: heard
    // from its start first, never written from no line at all. Made nothing of unless they are still owed and its audio
    // is still there.
    #[serde(skip)]
    Rehear {
        meeting: MeetingId,
    },
    // Its audio erased, never read from an app: what was heard of it is all its transcript will hold, and its minutes
    // are owed only if a line says something. Made nothing of for a meeting already erased, or a sample.
    #[serde(skip)]
    Erased {
        meeting: MeetingId,
    },
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Edit {
    Rename {
        title: String,
    },
    SetDone {
        action: ActionId,
        done: bool,
    },
    // Left out, the owner is nobody and the date is none.
    SetOwner {
        action: ActionId,
        owner: Option<String>,
    },
    // `today` is the app's, as the board's: the last day an action may be due on counts from it.
    SetDue {
        action: ActionId,
        #[serde(default, with = "civil_date")]
        due: Option<Date>,
        #[serde(with = "civil_date::required")]
        today: Date,
    },
    SetReminder {
        action: ActionId,
        on: bool,
    },
    // What the user retyped over the minutes or a line, laid over them (Meeting::edited). None shows the core's text
    // again. One that passes the bounds changes nothing.
    RetypeSummary {
        text: Option<String>,
    },
    RetypeDecisions {
        decisions: Option<Vec<String>>,
    },
    RetypeLine {
        #[serde(rename = "atMs")]
        at_ms: u64,
        text: Option<String>,
    },
}

// The minutes as the core's writer hands them over: an action as heard, before it has an identifier or a state.
#[cfg_attr(test, derive(Debug, PartialEq))]
pub enum MinutesDraft {
    Writing,
    Written { summary: String, decisions: Vec<String>, actions: Vec<ActionDraft> },
    Failed,
}

#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct ActionDraft {
    pub text: String,
    pub owner: Option<String>,
    pub due: Option<Date>,
    pub source: Option<ActionSource>,
}

// A change made on this device: the hour it is made at, and the stamp of each value it writes.
pub(crate) struct Here {
    pub now: UtcDateTime,
    pub stamp: Stamp,
}

impl Here {
    // What an app reads of when and where the meeting last changed. The hour of the device, not its stamp: two changes
    // within a millisecond still tell the app twice that the meeting changed.
    pub(crate) fn changed(&self, meeting: &mut Meeting) {
        meeting.modified_at = self.now;
        self.stamp.device().clone_into(&mut meeting.device);
    }

    // The value `key` of the meeting written here: marked, and the meeting changed with it.
    pub(crate) fn wrote(&self, meeting: &mut Meeting, key: &str) {
        meeting.marks.wrote(key, &self.stamp);
        self.changed(meeting);
    }
}

impl Edit {
    // The name of the value it writes, as a mark holds it: `title`, `actions/<id>/done`, `edited/lines/724000`.
    pub(crate) fn key(&self) -> String {
        match self {
            Edit::Rename { .. } => key::TITLE.to_owned(),
            Edit::SetDone { action, .. } => format!("{}{}", key::action(action.as_str()), key::DONE),
            Edit::SetOwner { action, .. } => format!("{}{}", key::action(action.as_str()), key::OWNER),
            Edit::SetDue { action, .. } | Edit::SetReminder { action, .. } => {
                format!("{}{}", key::action(action.as_str()), key::DUE)
            }
            Edit::RetypeSummary { .. } => key::edited(key::SUMMARY),
            Edit::RetypeDecisions { .. } => key::edited(key::DECISIONS),
            Edit::RetypeLine { at_ms, .. } => key::edited_line(*at_ms),
        }
    }

    // false when the meeting is left as it was: nothing is then dated, told or written.
    pub(crate) fn apply(self, meeting: &mut Meeting, here: &Here) -> bool {
        let stamp = &here.stamp;
        let changed = match self {
            Edit::Rename { title } => {
                // A title typed with spaces around it keeps only its words; a blank one names nothing.
                let title = title.trim();
                let names = !title.is_empty() && meeting.title.as_deref() != Some(title);
                if names {
                    meeting.title = Some(title.to_owned());
                    meeting.marks.wrote(key::TITLE, stamp);
                }
                names
            }
            Edit::SetDone { action, done } => correct(meeting, &action, key::DONE, stamp, |action| action.done = done),
            Edit::SetOwner { action, owner } => {
                let owner = owner.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
                let owner = owner.map(|name| people::spelling(name, meeting, &action));
                correct(meeting, &action, key::OWNER, stamp, |action| action.owner = owner)
            }
            // A reminder has a day: it leaves with its date, and does not come back on its own with the next one. A day
            // the board does not offer is refused; no day at all never is.
            Edit::SetDue { action, due, today } => {
                due.is_none_or(|due| actions::may_be_due(meeting, due, today))
                    && correct(meeting, &action, key::DUE, stamp, |action| {
                        action.due = due;
                        action.reminder &= due.is_some();
                    })
            }
            Edit::SetReminder { action, on } => {
                correct(meeting, &action, key::DUE, stamp, |action| action.reminder = on && action.due.is_some())
            }
            Edit::RetypeSummary { text } => match fitting(text, bounded) {
                Some(text) => retype(meeting, &key::edited(key::SUMMARY), stamp, |edited| &mut edited.summary, text),
                None => false,
            },
            Edit::RetypeDecisions { decisions } => match fitting(decisions, listed) {
                Some(decisions) => {
                    retype(meeting, &key::edited(key::DECISIONS), stamp, |edited| &mut edited.decisions, decisions)
                }
                None => false,
            },
            Edit::RetypeLine { at_ms, text } => match fitting(text, bounded) {
                Some(text) => retype_line(meeting, at_ms, stamp, text),
                None => false,
            },
        };
        if changed {
            here.changed(meeting);
        }
        changed
    }
}

// What a retyped value becomes: Some(None) puts the core's text back, None is refused.
fn fitting<T>(value: Option<T>, fits: impl FnOnce(T) -> Option<T>) -> Option<Option<T>> {
    value.map_or(Some(None), |value| fits(value).map(Some))
}

fn bounded(text: String) -> Option<String> {
    (text.chars().count() <= LONGEST_TEXT).then_some(text)
}

// Each decision keeps only its words, and none is blank.
fn listed(decisions: Vec<String>) -> Option<Vec<String>> {
    if decisions.len() > MOST_DECISIONS {
        return None;
    }
    let cleaned = decisions.iter().map(|decision| decision.trim()).map(|decision| {
        let fits = !decision.is_empty() && decision.chars().count() <= LONGEST_TEXT;
        fits.then(|| decision.to_owned())
    });
    cleaned.collect()
}

fn retype<T: PartialEq>(
    meeting: &mut Meeting,
    key: &str,
    stamp: &Stamp,
    slot: impl FnOnce(&mut Edited) -> &mut Option<T>,
    value: Option<T>,
) -> bool {
    let held = slot(&mut meeting.edited);
    if *held == value {
        return false;
    }
    *held = value;
    meeting.marks.wrote(key, stamp);
    true
}

fn retype_line(meeting: &mut Meeting, at_ms: u64, stamp: &Stamp, text: Option<String>) -> bool {
    let lines = &mut meeting.edited.lines;
    if lines.get(&at_ms) == text.as_ref() || (!lines.contains_key(&at_ms) && lines.len() >= MOST_LINES) {
        return false;
    }
    match text {
        Some(text) => lines.insert(at_ms, text),
        None => lines.remove(&at_ms),
    };
    meeting.marks.wrote(&key::edited_line(at_ms), stamp);
    true
}

// Minutes not written yet have no action to correct.
fn correct(
    meeting: &mut Meeting,
    id: &ActionId,
    key: &str,
    stamp: &Stamp,
    correction: impl FnOnce(&mut Action),
) -> bool {
    let MinutesState::Written { minutes } = &mut meeting.minutes else { return false };
    let Some(action) = minutes.actions.iter_mut().find(|action| &action.id == id) else { return false };
    let before = action.clone();
    correction(action);
    let changed = *action != before;
    if changed {
        action.marks.wrote(key, stamp);
    }
    changed
}

impl MinutesDraft {
    // What a whole transcript owes: minutes to write, or none at all when nothing was said, which no model is asked.
    pub(crate) fn owed(transcript: &[TranscriptLine]) -> Self {
        if transcript.iter().any(|line| line.said().is_some()) {
            Self::Writing
        } else {
            Self::Written { summary: String::new(), decisions: Vec::new(), actions: Vec::new() }
        }
    }

    // What the user gave while the meeting was transcribed stays: its title, and minutes already corrected. Whether the
    // minutes changed: only then are they marked, so a device that settles them as they were takes nothing from another.
    pub(crate) fn settle(self, meeting: &mut Meeting, stamp: &Stamp) -> bool {
        if matches!(meeting.minutes, MinutesState::Written { .. }) {
            return false;
        }
        let settled = MinutesState::from(self);
        if meeting.minutes == settled {
            return false;
        }
        meeting.minutes = settled;
        meeting.marks.wrote(key::MINUTES, stamp);
        true
    }
}

impl From<MinutesDraft> for MinutesState {
    fn from(draft: MinutesDraft) -> Self {
        match draft {
            MinutesDraft::Writing => Self::Writing,
            MinutesDraft::Failed => Self::Failed,
            MinutesDraft::Written { summary, decisions, actions } => Self::Written {
                minutes: Minutes {
                    summary,
                    decisions,
                    actions: actions.into_iter().map(Action::from).collect(),
                    extra: Extra::new(),
                },
            },
        }
    }
}

impl From<ActionDraft> for Action {
    fn from(draft: ActionDraft) -> Self {
        Self {
            id: ActionId::random(),
            text: draft.text,
            owner: draft.owner,
            due: draft.due,
            done: false,
            reminder: false,
            source: draft.source,
            marks: Marks::default(),
            extra: Extra::new(),
        }
    }
}

impl Meeting {
    // Heard for the first time: nothing transcribed yet, and the core hears it from its start.
    pub(crate) fn begun(id: MeetingId, started_at: UtcDateTime, offset_minutes: Option<i16>, here: &Here) -> Self {
        let mut meeting = Meeting {
            id,
            started_at,
            offset_minutes,
            duration_ms: 0,
            transcribed_ms: Some(0),
            audio_erased_at: None,
            modified_at: here.now,
            device: String::new(),
            recorded_on: Some(here.stamp.device().to_owned()),
            marks: Marks::default(),
            title: None,
            speakers: Vec::new(),
            edited: Edited::default(),
            minutes: MinutesState::Writing,
            transcript: Vec::new(),
            extra: Extra::new(),
        };
        here.wrote(&mut meeting, key::RECORDING);
        meeting
    }
}

impl Meeting {
    // What the recorder and the core's writer change of a meeting, each false when it leaves the meeting as it was.
    // Here and not in the library, which only finds the meeting and tells of it: the link merges what these write.

    pub(crate) fn lasted(&mut self, duration_ms: u64, here: &Here) -> bool {
        if self.duration_ms == duration_ms {
            return false;
        }
        self.duration_ms = duration_ms;
        here.wrote(self, key::RECORDING);
        true
    }

    // Lines added to `held` only if the meeting is heard up to `from_ms`, so a window is never added twice.
    pub(crate) fn heard(
        &mut self,
        held: &mut Vec<TranscriptLine>,
        lines: Vec<TranscriptLine>,
        from_ms: u64,
        until_ms: Option<u64>,
        here: &Here,
    ) -> bool {
        if self.transcribed_ms != Some(from_ms) {
            return false;
        }
        held.extend(lines);
        self.transcribed_ms = until_ms;
        here.wrote(self, key::RECORDING);
        if until_ms.is_none() {
            // The transcript whole, its minutes are owed: written as soon as a writer is there, now or once a model
            // comes. Never unavailable, which says what this device lacks, not what the meeting is.
            MinutesDraft::owed(held).settle(self, &here.stamp);
        }
        true
    }

    // Minutes settled meanwhile, or a meeting heard again, are not settled by a draft of the transcript before. A
    // draft still writing leaves them as they are.
    pub(crate) fn drafted(&mut self, minutes: MinutesDraft, here: &Here) -> bool {
        let settled = minutes.settle(self, &here.stamp);
        if settled {
            here.changed(self);
        }
        settled
    }

    // Heard again from its start, while its audio is there.
    pub(crate) fn rehear(&mut self, here: &Here) -> bool {
        if self.audio_erased_at.is_some() {
            return false;
        }
        self.transcribed_ms = Some(0);
        here.wrote(self, key::RECORDING);
        true
    }

    // Only minutes that ended without being written, of a transcript whole: minutes written were perhaps corrected.
    pub(crate) fn rewrite(&mut self, here: &Here) -> bool {
        let ended = matches!(self.minutes, MinutesState::Failed | MinutesState::Unavailable);
        if !ended || self.transcribed_ms.is_some() {
            return false;
        }
        self.minutes = MinutesState::Writing;
        here.wrote(self, key::MINUTES);
        true
    }

    // Its audio erased: marked, and its transcript closed on what was heard, as the end of its audio would close it.
    // `heard` None when its lines could not be read, which leaves its minutes owed.
    pub(crate) fn erased(&mut self, heard: Option<&[TranscriptLine]>, here: &Here) -> bool {
        if self.audio_erased_at.is_some() {
            return false;
        }
        self.audio_erased_at = Some(here.now);
        here.changed(self);
        self.closed(heard, here);
        true
    }

    // `closed` on the lines the meeting holds, which is whole: what a merge gives.
    pub(crate) fn closed_on_its_lines(&mut self, here: &Here) -> bool {
        let lines = std::mem::take(&mut self.transcript);
        let closed = self.closed(Some(&lines), here);
        self.transcript = lines;
        closed
    }

    // A transcript still heard ends where it is: what was heard is all it will hold. Also what the audio erased on
    // another device leaves of a meeting this one was still hearing.
    pub(crate) fn closed(&mut self, heard: Option<&[TranscriptLine]>, here: &Here) -> bool {
        if self.transcribed_ms.take().is_none() {
            return false;
        }
        here.wrote(self, key::RECORDING);
        heard.map_or(MinutesDraft::Writing, MinutesDraft::owed).settle(self, &here.stamp);
        true
    }
}

#[cfg(test)]
mod tests {
    use time::macros::{date, utc_datetime};

    use super::*;
    use crate::meeting::stamps::{keys, mark, marks, stamp};
    use crate::meeting::testing::{heard, id, line, meeting, written};

    // One change of each kind, as the apps write them.
    const BY_THE_APPS: &str = include_str!("../../tests/fixtures/bridge/changes.json");

    const NOW: UtcDateTime = utc_datetime!(2026-11-11 8:00);

    fn here() -> Here {
        Here { now: NOW, stamp: stamp(NOW, 0, "phone-2") }
    }

    fn first() -> ActionId {
        ActionId::of_rank(0)
    }

    // The first action due on that day, or on none, asked on the day of NOW.
    fn due(due: Option<Date>) -> Edit {
        Edit::SetDue { action: first(), due, today: NOW.date() }
    }

    fn actions(meeting: &Meeting) -> &[Action] {
        let MinutesState::Written { minutes } = &meeting.minutes else { panic!("not written") };
        &minutes.actions
    }

    fn draft(texts: &[&str]) -> MinutesDraft {
        let action = |text: &&str| ActionDraft { text: (*text).into(), owner: None, due: None, source: None };
        MinutesDraft::Written {
            summary: String::new(),
            decisions: Vec::new(),
            actions: texts.iter().map(action).collect(),
        }
    }

    #[test]
    fn what_the_user_retypes_is_laid_over_the_minutes_marked_and_put_back_keeps_its_mark() {
        let mut retyped = meeting("recorded-1");
        let before = retyped.minutes.clone();
        assert!(Edit::RetypeSummary { text: Some("Mon résumé".into()) }.apply(&mut retyped, &here()));
        let decisions = Some(vec!["  Une ".into(), "Deux".into()]);
        assert!(Edit::RetypeDecisions { decisions }.apply(&mut retyped, &here()));
        assert!(Edit::RetypeLine { at_ms: 724_000, text: Some("Bonjour".into()) }.apply(&mut retyped, &here()));
        assert_eq!(retyped.edited.summary.as_deref(), Some("Mon résumé"));
        assert_eq!(retyped.edited.decisions, Some(vec!["Une".to_owned(), "Deux".to_owned()]));
        assert_eq!(retyped.edited.lines[&724_000], "Bonjour");
        assert_eq!(retyped.minutes, before, "never written into the minutes");
        assert_eq!(keys(&retyped.marks), ["edited/decisions", "edited/lines/724000", "edited/summary"]);
        assert_eq!((retyped.modified_at, retyped.device.as_str()), (NOW, "phone-2"));

        assert!(Edit::RetypeSummary { text: None }.apply(&mut retyped, &here()));
        assert!(Edit::RetypeDecisions { decisions: None }.apply(&mut retyped, &here()));
        assert!(Edit::RetypeLine { at_ms: 724_000, text: None }.apply(&mut retyped, &here()));
        assert!(retyped.edited.is_empty());
        assert_eq!(keys(&retyped.marks).len(), 3, "put back is a value too, which the other devices must learn");
    }

    #[test]
    fn a_retyped_value_past_its_bounds_or_unchanged_changes_nothing() {
        let mut retyped = meeting("recorded-1");
        let long = "x".repeat(20_001);
        let many: Vec<String> = (0..51).map(|n| n.to_string()).collect();
        for edit in [
            Edit::RetypeSummary { text: Some(long.clone()) },
            Edit::RetypeLine { at_ms: 0, text: Some(long) },
            Edit::RetypeDecisions { decisions: Some(many) },
            Edit::RetypeDecisions { decisions: Some(vec!["Une".into(), "   ".into()]) },
            Edit::RetypeSummary { text: None },
            Edit::RetypeLine { at_ms: 0, text: None },
        ] {
            assert!(!edit.apply(&mut retyped, &here()));
        }
        assert_eq!(retyped, meeting("recorded-1"));
    }

    #[test]
    fn each_edit_names_the_value_it_writes_as_its_mark_does() {
        let action = || first();
        let named = [
            (Edit::Rename { title: "x".into() }, "title"),
            (Edit::SetDone { action: action(), done: true }, "actions/0/done"),
            (Edit::SetOwner { action: action(), owner: None }, "actions/0/owner"),
            (Edit::SetReminder { action: action(), on: true }, "actions/0/due"),
            (Edit::RetypeLine { at_ms: 12, text: None }, "edited/lines/12"),
        ];
        for (edit, key) in named {
            assert_eq!(edit.key(), key);
        }
    }

    #[test]
    fn a_title_keeps_only_its_words_and_the_change_is_dated() {
        let mut renamed = meeting("recorded-1");
        assert!(Edit::Rename { title: "  Point produit  ".into() }.apply(&mut renamed, &here()));
        let expected = Meeting {
            title: Some("Point produit".into()),
            modified_at: NOW,
            device: "phone-2".into(),
            marks: marks(&[(key::TITLE, mark(here().stamp, &[]))]),
            ..meeting("recorded-1")
        };
        assert_eq!(renamed, expected);
    }

    #[test]
    fn a_blank_or_unchanged_title_changes_nothing() {
        let titled = Meeting { title: Some("Point produit".into()), ..meeting("recorded-1") };
        for title in ["   ", "", "Point produit "] {
            let mut same = titled.clone();
            assert!(!Edit::Rename { title: title.into() }.apply(&mut same, &here()));
            assert_eq!(same, titled);
        }
    }

    #[test]
    fn an_action_is_corrected_one_value_at_a_time() {
        let mut corrected = meeting("recorded-1");
        let day = date!(2026 - 11 - 20);
        for edit in [
            Edit::SetDone { action: first(), done: true },
            Edit::SetOwner { action: first(), owner: Some(" Nathan ".into()) },
            due(Some(day)),
            Edit::SetReminder { action: first(), on: true },
        ] {
            assert!(edit.apply(&mut corrected, &here()));
        }
        let action = &actions(&corrected)[0];
        assert_eq!(
            (action.done, action.owner.as_deref(), action.due, action.reminder),
            (true, Some("Nathan"), Some(day), true)
        );
        assert_eq!((action.text.as_str(), corrected.modified_at), ("Préparer la démo", NOW));
    }

    // As every app types it: the meeting's spelling wins, so that one person is never two (docs/adr/0024-personnes.md).
    #[test]
    fn an_owner_typed_takes_the_spelling_the_meeting_knows() {
        let mut corrected = Meeting { speakers: vec!["Clément".into()], ..meeting("recorded-1") };
        assert!(Edit::SetOwner { action: first(), owner: Some(" clement ".into()) }.apply(&mut corrected, &here()));
        assert_eq!(actions(&corrected)[0].owner.as_deref(), Some("Clément"));
        let unchanged = Edit::SetOwner { action: first(), owner: Some("CLÉMENT".into()) };
        assert!(!unchanged.apply(&mut corrected, &here()), "the same person, the same spelling: nothing changed");
    }

    #[test]
    fn each_correction_marks_its_own_value_and_a_reminder_its_date() {
        let mut corrected = meeting("recorded-1");
        let stamped = |count| Here { now: NOW, stamp: stamp(NOW, count, "phone-2") };
        Edit::SetDone { action: first(), done: true }.apply(&mut corrected, &stamped(1));
        Edit::SetOwner { action: first(), owner: Some("Nathan".into()) }.apply(&mut corrected, &stamped(2));
        due(Some(date!(2026 - 11 - 20))).apply(&mut corrected, &stamped(3));
        Edit::SetReminder { action: first(), on: true }.apply(&mut corrected, &stamped(4));
        let at = |count| mark(stamped(count).stamp, &[]);
        let expected = marks(&[(key::DONE, at(1)), (key::OWNER, at(2)), (key::DUE, at(4))]);
        assert_eq!(actions(&corrected)[0].marks, expected);
        // The meeting changed, not its own values.
        assert!(corrected.marks.is_empty());
    }

    #[test]
    fn a_blank_owner_is_nobody() {
        let mut owned = meeting("recorded-1");
        Edit::SetOwner { action: first(), owner: Some("Nathan".into()) }.apply(&mut owned, &here());
        for nobody in [Some("  ".to_owned()), None] {
            let mut meeting = owned.clone();
            assert!(Edit::SetOwner { action: first(), owner: nobody }.apply(&mut meeting, &here()));
            assert_eq!(actions(&meeting)[0].owner, None);
        }
    }

    #[test]
    fn a_reminder_goes_with_its_date() {
        let mut meeting = meeting("recorded-1");
        for edit in [
            due(Some(date!(2026 - 11 - 20))),
            Edit::SetReminder { action: first(), on: true },
            due(None),
            due(Some(date!(2026 - 11 - 27))),
        ] {
            assert!(edit.apply(&mut meeting, &here()));
        }
        assert!(!actions(&meeting)[0].reminder);
    }

    // The meeting of `meeting()` is on 10 November, NOW on the 11th: a year after is 11 November 2027.
    #[test]
    fn a_due_date_out_of_the_days_the_board_offers_is_refused_and_none_never_is() {
        let mut dated = meeting("recorded-1");
        for day in [date!(2026 - 11 - 09), date!(2027 - 11 - 12)] {
            assert!(!due(Some(day)).apply(&mut dated, &here()), "{day}");
            assert_eq!(dated, meeting("recorded-1"));
        }
        for day in [date!(2026 - 11 - 10), date!(2027 - 11 - 11)] {
            assert!(due(Some(day)).apply(&mut dated, &here()), "{day}");
        }
        // Whatever the day of the app, a date already out of bounds can always be taken off.
        let long_ago = Edit::SetDue { action: first(), due: None, today: date!(2030 - 01 - 01) };
        assert!(long_ago.apply(&mut dated, &here()));
        assert_eq!(actions(&dated)[0].due, None);
    }

    #[test]
    fn a_reminder_without_a_date_is_not_set() {
        let mut undated = meeting("recorded-1");
        assert!(!Edit::SetReminder { action: first(), on: true }.apply(&mut undated, &here()));
        assert_eq!(undated, meeting("recorded-1"));
    }

    #[test]
    fn a_correction_that_changes_nothing_is_not_dated() {
        let mut same = meeting("recorded-1");
        for edit in [
            Edit::SetDone { action: first(), done: false },
            Edit::SetOwner { action: first(), owner: None },
            due(None),
            Edit::SetReminder { action: first(), on: false },
        ] {
            assert!(!edit.apply(&mut same, &here()));
        }
        assert_eq!(same, meeting("recorded-1"));
    }

    #[test]
    fn an_unknown_action_or_minutes_not_written_change_nothing() {
        let mut written_minutes = meeting("recorded-1");
        assert!(!Edit::SetDone { action: ActionId::of_rank(7), done: true }.apply(&mut written_minutes, &here()));
        let mut writing = Meeting { minutes: MinutesState::Writing, ..meeting("recorded-1") };
        assert!(!Edit::SetDone { action: first(), done: true }.apply(&mut writing, &here()));
    }

    #[test]
    fn a_meeting_begun_says_which_device_recorded_it_and_nothing_else_does_after() {
        let mut begun = Meeting::begun(id("recorded-2"), NOW, Some(60), &here());
        assert_eq!(begun.recorded_on.as_deref(), Some("phone-2"));
        let elsewhere = Here { now: NOW, stamp: stamp(NOW, 5, "computer-1") };
        assert!(Edit::Rename { title: "Revue".into() }.apply(&mut begun, &elsewhere));
        assert!(begun.lasted(9_000, &elsewhere) && begun.erased(None, &elsewhere));
        assert_eq!(begun.recorded_on.as_deref(), Some("phone-2"));
    }

    #[test]
    fn an_audio_erased_elsewhere_closes_a_transcript_still_heard_and_only_one_still_heard() {
        let still_heard =
            Meeting { transcribed_ms: Some(30_000), minutes: MinutesState::Writing, ..heard("recorded-1") };
        let mut closed = still_heard.clone();
        assert!(closed.closed(Some(&still_heard.transcript), &here()));
        assert_eq!((closed.transcribed_ms, closed.minutes.clone()), (None, MinutesState::Writing));
        assert_eq!(keys(&closed.marks), [key::RECORDING]);
        // Whole already: nothing left to close, and nothing is marked.
        let mut whole = Meeting { minutes: MinutesState::Writing, ..heard("recorded-1") };
        assert!(!whole.closed(Some(&whole.transcript.clone()), &here()));
        assert!(whole.marks.is_empty());
    }

    #[test]
    fn minutes_not_written_yet_are_settled_by_the_writer_and_marked() {
        let mut writing = Meeting { minutes: MinutesState::Writing, ..meeting("recorded-1") };
        assert!(draft(&["Préparer la démo"]).settle(&mut writing, &here().stamp));
        assert_eq!(actions(&writing)[0].text, "Préparer la démo");
        assert_eq!(writing.marks, marks(&[(key::MINUTES, mark(here().stamp, &[]))]));
    }

    #[test]
    fn minutes_already_written_are_not_taken_back() {
        let mut corrected = meeting("recorded-1");
        Edit::SetDone { action: first(), done: true }.apply(&mut corrected, &here());
        for late in [draft(&["Préparer la démo"]), MinutesDraft::Failed, MinutesDraft::Writing] {
            let mut kept = corrected.clone();
            assert!(!late.settle(&mut kept, &here().stamp));
            assert_eq!(kept, corrected);
        }
    }

    #[test]
    fn minutes_settled_as_they_were_are_neither_changed_nor_marked() {
        for state in [MinutesState::Writing, MinutesState::Failed] {
            let mut owed = Meeting { minutes: state.clone(), ..meeting("recorded-1") };
            let same = if state == MinutesState::Writing { MinutesDraft::Writing } else { MinutesDraft::Failed };
            assert!(!same.settle(&mut owed, &here().stamp));
            assert_eq!(owed, Meeting { minutes: state, ..meeting("recorded-1") });
        }
    }

    #[test]
    fn each_action_of_new_minutes_gets_its_own_identifier() {
        let MinutesState::Written { minutes } =
            MinutesState::from(draft(&["Préparer la démo", "Envoyer le compte rendu"]))
        else {
            panic!("not written")
        };
        let [first, second] = minutes.actions.as_slice() else { panic!("not two actions") };
        assert_ne!(first.id, second.id);
        assert!(!first.done && !first.reminder);
    }

    #[test]
    fn a_whole_transcript_owes_minutes_unless_nothing_was_said() {
        assert_eq!(MinutesDraft::owed(&[line(0, "Bonjour à tous.")]), MinutesDraft::Writing);
        let silent = TranscriptLine { at_ms: 0, text: None, speaker: None, extra: Extra::new() };
        let empty = draft(&[]);
        assert_eq!(MinutesDraft::owed(&[]), empty);
        assert_eq!(MinutesDraft::owed(&[silent, line(30_000, "  ")]), empty);
        assert_eq!(written(&[]), MinutesState::from(empty));
    }

    #[test]
    fn the_changes_the_apps_write_are_read() {
        let edit = |edit| Change::Edit { meeting: id("recorded-1"), edit };
        let expected = vec![
            edit(Edit::Rename { title: "Point produit".into() }),
            edit(Edit::SetDone { action: first(), done: true }),
            edit(Edit::SetOwner { action: first(), owner: Some("Nathan".into()) }),
            edit(Edit::SetOwner { action: first(), owner: None }),
            edit(due(Some(date!(2026 - 11 - 20)))),
            edit(due(None)),
            edit(Edit::SetReminder { action: first(), on: true }),
            Change::Delete { meetings: vec![id("recorded-1"), id("recorded-3")] },
            Change::Rewrite { meeting: id("recorded-1") },
            Change::Lend { meetings: vec![heard("sample-1")] },
            Change::Tidy,
        ];
        assert_eq!(serde_json::from_str::<Vec<Change>>(BY_THE_APPS).unwrap(), expected);
    }

    #[test]
    fn what_is_not_a_change_is_refused() {
        let edit = |edit: &str| format!("{{\"type\":\"edit\",\"meeting\":\"recorded-1\",\"edit\":{edit}}}");
        for text in [
            String::new(),
            "[]".into(),
            "{}".into(),
            "{\"type\":\"forget\"}".into(),
            "{\"type\":\"delete\"}".into(),
            // The Kotlin recorder's, gone with it.
            "{\"type\":\"record\",\"id\":\"recorded-9\",\"startedAt\":\"2026-11-11T07:00:00Z\",\"durationMs\":60000,\"minutes\":{\"type\":\"writing\"}}"
                .into(),
            // The recorder's own: an app that sends them is refused.
            "{\"type\":\"begin\",\"id\":\"recorded-1\",\"startedAt\":\"2026-11-11T07:00:00Z\",\"offsetMinutes\":60}"
                .into(),
            "{\"type\":\"lasted\",\"meeting\":\"recorded-1\",\"durationMs\":60000}".into(),
            "{\"type\":\"lasted\",\"meeting\":\"recorded-1\",\"duration_ms\":60000}".into(),
            // The Kotlin transcription's, gone with it: the core hears every meeting.
            "{\"type\":\"transcribed\",\"meeting\":\"recorded-1\",\"transcript\":[],\"minutes\":{\"type\":\"writing\"}}"
                .into(),
            "{\"type\":\"rehear\",\"meeting\":\"recorded-1\"}".into(),
            "{\"type\":\"heard\",\"meeting\":\"recorded-1\",\"lines\":[],\"fromMs\":0,\"untilMs\":null}".into(),
            "{\"type\":\"drafted\",\"meeting\":\"recorded-1\",\"minutes\":{\"type\":\"failed\"}}".into(),
            "{\"type\":\"rewrite\"}".into(),
            "{\"type\":\"erased\",\"meeting\":\"recorded-1\"}".into(),
            // An identifier names a file: one that would leave the folder never reaches the meetings.
            "{\"type\":\"delete\",\"meetings\":[\"../recorded-1\"]}".into(),
            edit("{\"type\":\"rename\"}"),
            edit("{\"type\":\"setDone\",\"action\":\"0/1\",\"done\":true}"),
            edit("{\"type\":\"setDue\",\"action\":\"0\",\"due\":\"demain\",\"today\":\"2026-11-11\"}"),
            // The last day an action may be due on counts from the app's day, which the core never guesses.
            edit("{\"type\":\"setDue\",\"action\":\"0\",\"due\":\"2026-11-20\"}"),
            edit("{\"type\":\"setDue\",\"action\":\"0\"}"),
            edit("{\"type\":\"setDue\",\"action\":\"0\",\"today\":\"11/11/2026\"}"),
        ] {
            assert!(serde_json::from_str::<Change>(&text).is_err(), "{text}");
        }
    }
}
