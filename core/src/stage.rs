// Where each meeting stands, the same in every app: heard now, waiting for a model, on the device that recorded it,
// or settled. It follows from the meeting, the engines of this device and the pace the core has seen, which only the
// core knows together. docs/adr/0025-etat-d-une-reunion.md.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use serde::Serialize;

use crate::engine::Catalogue;
use crate::meeting::{Meeting, MeetingId, Minutes, MinutesState, TranscriptLine};
use crate::retold::Retold;

/// What an app shows of a meeting, as data: the words are the app's. `Ready` is never written, so a table holds only
/// the meetings that are not.
#[derive(Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Stage {
    // `heard_ms` never past its duration, which a recording outruns between two of its changes. `left_ms` once the
    // pace is seen.
    Hearing {
        heard_ms: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        left_ms: Option<u64>,
    },
    WaitingToHear,
    Writing,
    WaitingToWrite,
    // Owed by the device that recorded it, which alone hears it and writes its minutes (docs/adr/0020, rule 15).
    // `device` as the meetings name it: the app finds its name among the devices linked.
    Elsewhere {
        device: String,
        owes: Owes,
    },
    Failed,
    NeverWritten,
    // Minutes of no word, and an engine that failed on every passage: not a meeting where nothing was said.
    NothingHeard,
    Ready,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(rename_all = "camelCase")]
pub enum Owes {
    Transcript,
    Minutes,
}

impl Stage {
    pub(crate) fn is_ready(&self) -> bool {
        matches!(self, Stage::Ready)
    }
}

/// What the engines in force can do: the same reading of the catalogue as the pipeline's.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct Able {
    pub hear: bool,
    pub write: bool,
}

impl Able {
    pub fn of(catalogue: &Catalogue) -> Self {
        Self { hear: catalogue.speech().is_some(), write: catalogue.text().is_some() }
    }
}

// Lines, and not one says anything: each passage failed, or was heard blank. No line at all is a silent meeting.
pub(crate) fn every_passage_failed(lines: &[TranscriptLine]) -> bool {
    !lines.is_empty() && lines.iter().all(|line| line.said().is_none())
}

fn says_nothing(minutes: &Minutes) -> bool {
    minutes.summary.trim().is_empty() && minutes.decisions.is_empty() && minutes.actions.is_empty()
}

// `here`: this device. `able`: None until the app offers its engines, when the core cannot know: what is owed is told
// under way, which the first offer confirms in the common case, and otherwise corrects in a few milliseconds.
fn of(meeting: &Meeting, unheard: bool, here: &str, able: Option<Able>) -> Stage {
    let able = able.unwrap_or(Able { hear: true, write: true });
    // A sample has no recorder: it follows the engines, as its owed minutes are shown.
    let elsewhere = meeting.recorded_on.as_deref().filter(|device| *device != here);
    let away = |owes| elsewhere.map(|device| Stage::Elsewhere { device: device.to_owned(), owes });
    if let Some(heard_ms) = meeting.transcribed_ms {
        return away(Owes::Transcript).unwrap_or(if able.hear {
            Stage::Hearing { heard_ms: heard_ms.min(meeting.duration_ms), left_ms: None }
        } else {
            Stage::WaitingToHear
        });
    }
    match &meeting.minutes {
        MinutesState::Writing => {
            away(Owes::Minutes).unwrap_or(if able.write { Stage::Writing } else { Stage::WaitingToWrite })
        }
        MinutesState::Failed => Stage::Failed,
        MinutesState::Unavailable => Stage::NeverWritten,
        MinutesState::Written { minutes } if unheard && says_nothing(minutes) => Stage::NothingHeard,
        MinutesState::Written { .. } => Stage::Ready,
    }
}

// When a meeting was seen, and how far it was heard then. `at` on a clock that never goes back.
#[derive(Clone, Copy)]
#[cfg_attr(test, derive(Debug, PartialEq))]
struct Point {
    at: Duration,
    heard_ms: u64,
}

// since: the last time it was seen still, before it first moved. moved: the last time it was seen further on.
#[derive(Clone, Copy)]
#[cfg_attr(test, derive(Debug, PartialEq))]
struct Mark {
    since: Point,
    moved: Option<Point>,
}

impl Mark {
    // A meeting heard again from its start begins a new mark: the pace of a former hearing says nothing.
    fn seen(mark: Option<Mark>, now: Point) -> Mark {
        let Some(mark) = mark else { return Mark { since: now, moved: None } };
        let last = mark.moved.unwrap_or(mark.since);
        if now.heard_ms < last.heard_ms {
            Mark { since: now, moved: None }
        } else if now.heard_ms > last.heard_ms {
            Mark { moved: Some(now), ..mark }
        } else if mark.moved.is_none() {
            Mark { since: now, moved: None }
        } else {
            mark
        }
    }

    // At the pace it has gone since it started moving. Nothing is guessed before.
    fn left_ms(&self, meeting: &Meeting) -> Option<u64> {
        let moved = self.moved?;
        let took = moved.at.checked_sub(self.since.at)?.as_nanos();
        let went = u128::from(moved.heard_ms.checked_sub(self.since.heard_ms)?);
        if took == 0 || went == 0 {
            return None;
        }
        let rest = u128::from(meeting.duration_ms.saturating_sub(meeting.transcribed_ms?));
        u64::try_from(rest * took / went / 1_000_000).ok()
    }
}

/// The stages as the apps last heard them, and the pace of each meeting being heard. Made again at each launch, never
/// stored: the pace of a former run says nothing of this one.
pub(crate) struct Stages {
    here: String,
    able: Option<Able>,
    marks: HashMap<MeetingId, Mark>,
    told: Retold<BTreeMap<MeetingId, Stage>>,
}

impl Stages {
    pub(crate) fn new(here: &str) -> Self {
        Self { here: here.to_owned(), able: None, marks: HashMap::new(), told: Retold::default() }
    }

    // Every meeting, as `listed` tells them: the table goes with the list.
    pub(crate) fn listed(
        &mut self,
        meetings: &[Meeting],
        unheard: &HashSet<MeetingId>,
        now: Duration,
    ) -> BTreeMap<MeetingId, Stage> {
        let all = meetings.iter().map(|meeting| (meeting, unheard.contains(&meeting.id)));
        let table = self.table(all, now);
        self.told.tell(table.clone());
        table
    }

    // The stage that goes with a meeting changed. Every other meeting being heard and still is seen again: a meeting
    // that waits for its turn behind another does not count its wait in its pace.
    pub(crate) fn changed(&mut self, meeting: &Meeting, unheard: bool, now: Duration) -> Stage {
        let others = self.marks.iter_mut().filter(|(other, mark)| **other != meeting.id && mark.moved.is_none());
        others.for_each(|(_, mark)| mark.since.at = now);
        let stage = self.stage(meeting, unheard, now);
        self.told.amend(|told| {
            if stage.is_ready() {
                told.remove(&meeting.id);
            } else {
                told.insert(meeting.id.clone(), stage.clone());
            }
        });
        stage
    }

    pub(crate) fn removed(&mut self, meetings: &[MeetingId]) {
        for id in meetings {
            self.marks.remove(id);
            self.told.amend(|told| told.remove(id));
        }
    }

    // The table once the engines changed, when it is not what the apps last heard.
    pub(crate) fn able<'a>(
        &mut self,
        able: Able,
        meetings: impl Iterator<Item = (&'a Meeting, bool)>,
        now: Duration,
    ) -> Option<BTreeMap<MeetingId, Stage>> {
        self.able = Some(able);
        let table = self.table(meetings, now);
        self.told.tell(table).cloned()
    }

    fn table<'a>(
        &mut self,
        meetings: impl Iterator<Item = (&'a Meeting, bool)>,
        now: Duration,
    ) -> BTreeMap<MeetingId, Stage> {
        let mut marks = HashMap::new();
        let mut table = BTreeMap::new();
        for (meeting, unheard) in meetings {
            let stage = self.stage(meeting, unheard, now);
            if let Some(mark) = self.marks.remove(&meeting.id) {
                marks.insert(meeting.id.clone(), mark);
            }
            if !stage.is_ready() {
                table.insert(meeting.id.clone(), stage);
            }
        }
        // Only the meetings still there keep a mark.
        self.marks = marks;
        table
    }

    // Only a meeting heard here keeps a mark: one that waited for a model starts again from where it is.
    fn stage(&mut self, meeting: &Meeting, unheard: bool, now: Duration) -> Stage {
        let stage = of(meeting, unheard, &self.here, self.able);
        let Stage::Hearing { heard_ms, .. } = stage else {
            self.marks.remove(&meeting.id);
            return stage;
        };
        let heard = meeting.transcribed_ms.unwrap_or(heard_ms);
        let mark = Mark::seen(self.marks.remove(&meeting.id), Point { at: now, heard_ms: heard });
        self.marks.insert(meeting.id.clone(), mark);
        Stage::Hearing { heard_ms, left_ms: mark.left_ms(meeting) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::testing::{id, line, meeting, written};
    use crate::meeting::{Extra, Minutes};

    const ALL: Option<Able> = Some(Able { hear: true, write: true });
    const NONE: Able = Able { hear: false, write: false };
    const HERE: &str = "phone-1";

    fn owed(name: &str) -> Meeting {
        Meeting { minutes: MinutesState::Writing, recorded_on: Some(HERE.into()), ..meeting(name) }
    }

    fn heard(name: &str, heard_ms: Option<u64>) -> Meeting {
        Meeting { duration_ms: 60 * 60_000, transcribed_ms: heard_ms, ..owed(name) }
    }

    fn empty() -> MinutesState {
        MinutesState::Written {
            minutes: Minutes { summary: " ".into(), decisions: Vec::new(), actions: Vec::new(), extra: Extra::new() },
        }
    }

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    const MINUTE: u64 = 60_000;

    // Kotlin's MinutesNoticeTest, and owedMinutes of the computer: the transcript first, whatever the writer.
    #[test]
    fn each_state_says_where_the_minutes_stand() {
        let hearing = heard("recorded-1", Some(0));
        let writing = owed("recorded-1");
        let hear_only = Some(Able { hear: true, write: false });
        let write_only = Some(Able { hear: false, write: true });
        let cases = [
            (of(&hearing, false, HERE, ALL), Stage::Hearing { heard_ms: 0, left_ms: None }),
            (of(&hearing, false, HERE, write_only), Stage::WaitingToHear),
            (of(&writing, false, HERE, ALL), Stage::Writing),
            (of(&writing, false, HERE, hear_only), Stage::WaitingToWrite),
            (of(&Meeting { minutes: MinutesState::Failed, ..writing.clone() }, false, HERE, Some(NONE)), Stage::Failed),
            (
                of(&Meeting { minutes: MinutesState::Unavailable, ..writing.clone() }, false, HERE, Some(NONE)),
                Stage::NeverWritten,
            ),
        ];
        for (stage, expected) in cases {
            assert_eq!(stage, expected);
        }
    }

    #[test]
    fn minutes_written_of_nothing_heard_say_so_only_when_every_passage_failed() {
        let silent = Meeting { minutes: empty(), ..owed("recorded-1") };
        assert_eq!(of(&silent, true, HERE, ALL), Stage::NothingHeard);
        assert_eq!(of(&silent, false, HERE, ALL), Stage::Ready);
        let said = Meeting { minutes: written(&["Préparer la démo"]), ..silent };
        assert_eq!(of(&said, true, HERE, ALL), Stage::Ready);
    }

    #[test]
    fn a_passage_failed_is_one_without_text() {
        let failed = TranscriptLine { text: None, ..line(0, "") };
        assert!(every_passage_failed(&[failed.clone(), line(30_000, " ")]));
        assert!(!every_passage_failed(&[failed, line(30_000, "Bonjour à tous.")]));
        // Nothing heard at all is a silent meeting, not a failure.
        assert!(!every_passage_failed(&[]));
    }

    #[test]
    fn a_meeting_heard_says_how_far_and_the_time_left_once_known() {
        let mut stages = Stages::new(HERE);
        assert_eq!(stages.changed(&heard("recorded-1", Some(12 * MINUTE)), false, seconds(0)), hearing(12, None));
        let on = stages.changed(&heard("recorded-1", Some(13 * MINUTE)), false, seconds(6));
        // A minute in 6 s: 47 minutes left in 4 min 42 s.
        assert_eq!(on, hearing(13, Some(282_000)));
    }

    fn hearing(minutes: u64, left_ms: Option<u64>) -> Stage {
        Stage::Hearing { heard_ms: minutes * MINUTE, left_ms }
    }

    // While it is recorded, the core may have heard past the duration it last told.
    #[test]
    fn the_part_heard_stays_between_nothing_and_all() {
        let ahead = Meeting { duration_ms: 20_000, transcribed_ms: Some(28_000), ..owed("recorded-1") };
        assert_eq!(of(&ahead, false, HERE, ALL), Stage::Hearing { heard_ms: 20_000, left_ms: None });
        let empty = Meeting { duration_ms: 0, transcribed_ms: Some(0), ..ahead };
        assert_eq!(of(&empty, false, HERE, ALL), Stage::Hearing { heard_ms: 0, left_ms: None });
    }

    #[test]
    fn what_no_engine_can_do_waits_for_a_model() {
        let hearing = heard("recorded-1", Some(0));
        let writing = owed("recorded-2");
        assert_eq!(of(&hearing, false, HERE, Some(Able { hear: false, write: true })), Stage::WaitingToHear);
        assert_eq!(of(&writing, false, HERE, Some(Able { hear: false, write: true })), Stage::Writing);
        assert_eq!(of(&writing, false, HERE, Some(Able { hear: true, write: false })), Stage::WaitingToWrite);
        assert_eq!(of(&writing, false, HERE, Some(NONE)), Stage::WaitingToWrite);
    }

    #[test]
    fn minutes_settled_are_ready_whatever_the_engines() {
        for minutes in [MinutesState::Failed, MinutesState::Unavailable, written(&[])] {
            let settled = of(&Meeting { minutes, ..owed("recorded-1") }, false, HERE, Some(NONE));
            assert!(matches!(settled, Stage::Failed | Stage::NeverWritten | Stage::Ready), "{settled:?}");
        }
        assert_eq!(of(&meeting("recorded-1"), false, HERE, Some(NONE)), Stage::Ready);
    }

    // Before the app offers its engines, what is owed is under way: the first offer confirms it, or corrects it.
    #[test]
    fn what_is_owed_is_under_way_until_the_engines_are_known() {
        assert_eq!(of(&heard("recorded-1", Some(0)), false, HERE, None), hearing(0, None));
        assert_eq!(of(&owed("recorded-2"), false, HERE, None), Stage::Writing);
    }

    #[test]
    fn a_copy_owed_is_on_the_device_that_recorded_it() {
        let elsewhere = |meeting: Meeting| Meeting { recorded_on: Some("computer-1".into()), ..meeting };
        let away = |owes| Stage::Elsewhere { device: "computer-1".into(), owes };
        assert_eq!(of(&elsewhere(heard("recorded-1", Some(0))), false, HERE, ALL), away(Owes::Transcript));
        // Asked again here, its minutes are still written there.
        assert_eq!(of(&elsewhere(owed("recorded-1")), false, HERE, Some(NONE)), away(Owes::Minutes));
        let failed = elsewhere(Meeting { minutes: MinutesState::Failed, ..owed("recorded-1") });
        assert_eq!(of(&failed, false, HERE, ALL), Stage::Failed);
    }

    // A sample has no recorder: its minutes owed follow the engines, as they always showed.
    #[test]
    fn a_sample_owing_minutes_follows_the_engines() {
        let sample = Meeting { recorded_on: None, ..owed("sample-2") };
        assert_eq!(of(&sample, false, HERE, ALL), Stage::Writing);
        assert_eq!(of(&sample, false, HERE, Some(NONE)), Stage::WaitingToWrite);
    }

    #[test]
    fn nothing_is_guessed_before_a_meeting_moves() {
        let mut stages = Stages::new(HERE);
        stages.changed(&heard("recorded-1", Some(10 * MINUTE)), false, seconds(0));
        assert_eq!(stages.changed(&heard("recorded-1", Some(10 * MINUTE)), false, seconds(5)), hearing(10, None));
    }

    // Heard ten times faster than it was said: 30 s of audio in 3 s, 50 minutes left in 5.
    #[test]
    fn the_time_left_is_at_the_pace_seen_since_it_was_last_still() {
        let mut stages = Stages::new(HERE);
        stages.changed(&heard("recorded-1", Some(9 * MINUTE + 30_000)), false, seconds(0));
        // Still for a while, waiting for its turn: the pace is not counted from here.
        stages.changed(&heard("recorded-1", Some(9 * MINUTE + 30_000)), false, seconds(60));
        let on = stages.changed(&heard("recorded-1", Some(10 * MINUTE)), false, seconds(63));
        assert_eq!(on, hearing(10, Some(5 * MINUTE)));
        // Then frozen where it was first seen still: the average of each step since.
        let later = stages.changed(&heard("recorded-1", Some(11 * MINUTE)), false, seconds(69));
        assert_eq!(later, hearing(11, Some(4 * MINUTE + 54_000)));
    }

    // The core sees a meeting only when it changes: one waiting behind another is seen again at each change of any.
    #[test]
    fn a_meeting_waiting_its_turn_counts_its_pace_from_when_it_moves() {
        let mut stages = Stages::new(HERE);
        let both = [heard("recorded-1", Some(0)), heard("recorded-2", Some(0))];
        stages.listed(&both, &HashSet::new(), seconds(0));
        // The first is heard for ten minutes, the second waits.
        for step in 1..=20 {
            stages.changed(&heard("recorded-1", Some(step * 30_000)), false, seconds(step * 30));
        }
        stages.changed(&heard("recorded-1", None), false, seconds(601));
        // Then the second goes as fast as the first did: 30 s in 30 s.
        let on = stages.changed(&heard("recorded-2", Some(30_000)), false, seconds(631));
        assert_eq!(on, Stage::Hearing { heard_ms: 30_000, left_ms: Some(60 * MINUTE - 30_000) });
    }

    #[test]
    fn a_meeting_that_waited_for_a_model_starts_its_pace_again() {
        let mut stages = Stages::new(HERE);
        stages.changed(&heard("recorded-1", Some(0)), false, seconds(0));
        stages.changed(&heard("recorded-1", Some(MINUTE)), false, seconds(6));
        stages.able(NONE, [(&heard("recorded-1", Some(MINUTE)), false)].into_iter(), seconds(7));
        stages.able(
            Able { hear: true, write: true },
            [(&heard("recorded-1", Some(MINUTE)), false)].into_iter(),
            seconds(600),
        );
        // Ten minutes waiting count for nothing: a minute in 6 s again.
        let on = stages.changed(&heard("recorded-1", Some(2 * MINUTE)), false, seconds(606));
        assert_eq!(on, hearing(2, Some(58 * 6_000)));
    }

    #[test]
    fn a_meeting_heard_whole_is_forgotten_and_one_heard_again_starts_over() {
        let mut stages = Stages::new(HERE);
        stages.changed(&heard("recorded-1", Some(0)), false, seconds(0));
        stages.changed(&heard("recorded-1", Some(MINUTE)), false, seconds(6));
        assert_eq!(stages.changed(&heard("recorded-1", None), false, seconds(7)), Stage::Writing);
        assert_eq!(stages.changed(&heard("recorded-1", Some(0)), false, seconds(8)), hearing(0, None));
        // Heard again from its start: a new mark, whatever the pace before.
        stages.changed(&heard("recorded-1", Some(MINUTE)), false, seconds(9));
        assert_eq!(stages.changed(&heard("recorded-1", Some(0)), false, seconds(10)), hearing(0, None));
    }

    #[test]
    fn the_table_holds_only_what_is_not_ready_and_follows_each_change() {
        let mut stages = Stages::new(HERE);
        let listed = [heard("recorded-1", Some(0)), meeting("recorded-2"), owed("recorded-3")];
        let table = stages.listed(&listed, &HashSet::new(), seconds(0));
        assert_eq!(Vec::from_iter(table.keys()), [&id("recorded-1"), &id("recorded-3")]);
        stages.changed(&meeting("recorded-3"), false, seconds(1));
        stages.removed(&[id("recorded-1")]);
        assert!(stages.told.heard().is_none_or(BTreeMap::is_empty) && stages.marks.is_empty());
    }

    #[test]
    fn an_offer_tells_the_table_only_when_it_changed() {
        let mut stages = Stages::new(HERE);
        let listed = [heard("recorded-1", Some(0)), meeting("recorded-2")];
        stages.listed(&listed, &HashSet::new(), seconds(0));
        let offer =
            |stages: &mut Stages, able| stages.able(able, listed.iter().map(|meeting| (meeting, false)), seconds(1));
        // Under way before the first offer, which confirms it.
        assert_eq!(offer(&mut stages, Able { hear: true, write: false }), None);
        let waiting = offer(&mut stages, NONE).unwrap();
        assert_eq!(waiting.into_iter().collect::<Vec<_>>(), [(id("recorded-1"), Stage::WaitingToHear)]);
        assert_eq!(offer(&mut stages, NONE), None);
    }

    const FOR_THE_APPS: &str = include_str!("../tests/fixtures/bridge/stages.json");

    // Every kind, as each app reads it in its own tests.
    #[test]
    fn the_stages_are_written_as_every_app_reads_them() {
        let away = |owes| Stage::Elsewhere { device: "computer-1".into(), owes };
        let every = [
            hearing(10, Some(2 * MINUTE)),
            Stage::Hearing { heard_ms: 0, left_ms: None },
            Stage::WaitingToHear,
            Stage::Writing,
            Stage::WaitingToWrite,
            away(Owes::Transcript),
            away(Owes::Minutes),
            Stage::Failed,
            Stage::NeverWritten,
            Stage::NothingHeard,
        ];
        let meetings =
            every.into_iter().enumerate().map(|(rank, stage)| (id(&format!("recorded-{}", rank + 1)), stage));
        let told = [
            crate::library::Event::Stages { meetings: meetings.collect() },
            crate::library::Event::Stages { meetings: BTreeMap::new() },
        ];
        let fixture: serde_json::Value = serde_json::from_str(FOR_THE_APPS).unwrap();
        assert_eq!(serde_json::to_value(told).unwrap(), serde_json::json!([fixture["event"], fixture["ready"]]));
    }
}
