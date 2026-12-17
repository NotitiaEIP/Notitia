// The merge proved on histories: three devices, each with its own hour, change one meeting and merge their copies in
// any order. As many as wished, in release: NOTITIA_CASES=200000 cargo test --release -p notitia history
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::panic::{self, AssertUnwindSafe};

use serde_json::{Value, json};
use time::macros::{date, utc_datetime};
use time::{Duration, UtcDateTime};

use super::{Conflict, Merged, merge};
use crate::meeting::stamps::stamp;
use crate::meeting::testing::{id, line, meeting, written};
use crate::meeting::{ActionDraft, ActionId, Edit, Here, Meeting, MinutesDraft, MinutesState, Stamp, Stamper, Trace};
use crate::testing::{Draw, cases};

const START: UtcDateTime = utc_datetime!(2026-12-02 10:00);
const STEPS: usize = 40;

struct Device {
    // Its hour from the true one: the computer three days ahead, past what a clock takes from another, the tablet
    // still in 1970.
    hour: fn(UtcDateTime) -> UtcDateTime,
    clock: Stamper,
    meeting: Option<Meeting>,
    // Every write of each value this device has heard of, by its own writes and by what it merged: what the marks'
    // `seen` must tell, kept here apart from them.
    known: BTreeSet<(String, Stamp)>,
}

impl Device {
    fn new(name: &'static str, hour: fn(UtcDateTime) -> UtcDateTime) -> Self {
        Self { hour, clock: Stamper::new(name.into()), meeting: None, known: BTreeSet::new() }
    }

    fn here(&self, now: UtcDateTime) -> Here {
        let now = (self.hour)(now);
        Here { now, stamp: self.clock.next(now) }
    }
}

fn devices() -> [Device; 3] {
    [
        Device::new("phone-1", |now| now),
        Device::new("computer-1", |now| now + Duration::days(3)),
        Device::new("tablet-1", |now| UtcDateTime::UNIX_EPOCH + (now - START)),
    ]
}

// Each value of a meeting as ADR 0020 names it, with its stamp: read from its JSON, apart from the merge's code.
fn values(meeting: &Meeting) -> BTreeMap<String, (Value, Option<Stamp>)> {
    let json = serde_json::to_value(meeting).unwrap();
    let field = |object: &Value, name: &str| object.get(name).cloned().unwrap_or(Value::Null);
    let stamp = |marks: &Value, key: &str| {
        marks.get(key).map(|mark| serde_json::from_value::<Stamp>(mark["at"].clone()).unwrap())
    };
    let mut values = BTreeMap::new();
    let marks = field(&json, "marks");
    let recording = ["startedAt", "offsetMinutes", "durationMs", "transcribedMs", "transcript"];
    let recording: serde_json::Map<String, Value> =
        recording.iter().map(|name| ((*name).to_owned(), field(&json, name))).collect();
    values.insert("recording".into(), (Value::Object(recording), stamp(&marks, "recording")));
    values.insert("title".into(), (field(&json, "title"), stamp(&marks, "title")));
    values.insert("speakers".into(), (field(&json, "speakers"), stamp(&marks, "speakers")));
    // What a newer app added: one field it marks, one it never does.
    values.insert("pinned".into(), (field(&json, "pinned"), stamp(&marks, "pinned")));
    values.insert("color".into(), (field(&json, "color"), None));
    // What the user retyped, each value on its own: the summary, and the two lines a test retypes.
    let edited = field(&json, "edited");
    values.insert("edited/summary".into(), (field(&edited, "summary"), stamp(&marks, "edited/summary")));
    for at_ms in ["0", "30000"] {
        let key = format!("edited/lines/{at_ms}");
        values.insert(key.clone(), (field(&field(&edited, "lines"), at_ms), stamp(&marks, &key)));
    }
    let mut minutes = field(&json, "minutes");
    if let Some(actions) = minutes.pointer_mut("/minutes/actions").and_then(Value::as_array_mut) {
        for action in actions {
            let object = action.as_object_mut().unwrap();
            let id = object["id"].as_str().unwrap().to_owned();
            let marks = object.remove("marks").unwrap_or(Value::Null);
            let due = object.remove("due").unwrap_or(Value::Null);
            let reminder = object.remove("reminder") == Some(Value::Bool(true)) && !due.is_null();
            let corrections = [
                ("done", object.remove("done").unwrap()),
                ("owner", object.remove("owner").unwrap_or(Value::Null)),
                ("due", json!({"due": due, "reminder": reminder})),
            ];
            for (key, value) in corrections {
                values.insert(format!("actions/{id}/{key}"), (value, stamp(&marks, key)));
            }
        }
    }
    values.insert("minutes".into(), (minutes, stamp(&marks, "minutes")));
    values
}

fn is_written(minutes: &Value) -> bool {
    minutes["type"] == "written"
}

// The conflicts a merge of `x` with `y` must give, no more and no fewer, and the value each key must keep.
fn check(x: &Device, y: &Device, merged: &Merged) {
    let (mine, theirs, kept) = (values(x.meeting()), values(y.meeting()), values(&merged.meeting));
    // The actions of other minutes are not merged: their loss is that of the minutes.
    let same_minutes = mine["minutes"] == theirs["minutes"];
    let mut expected = BTreeSet::new();
    for (key, a) in &mine {
        let Some(b) = theirs.get(key) else { continue };
        if a.0 == b.0 || (key.starts_with("actions/") && !same_minutes) {
            continue;
        }
        if key == "color" && (a.0.is_null() || b.0.is_null()) {
            assert!(!kept[key].0.is_null(), "a field never marked is relayed by a device that never knew it");
        }
        let ranked = if key == "minutes" { is_written(&a.0).cmp(&is_written(&b.0)) } else { Ordering::Equal };
        let (winner, loser, holder) = match ranked.then_with(|| a.1.cmp(&b.1)) {
            Ordering::Greater => (a, b, x),
            Ordering::Less => (b, a, y),
            // Never marked, or the anomaly of one stamp for two values: their order is the tiebreak's.
            Ordering::Equal => continue,
        };
        assert_eq!(kept[key].0, winner.0, "{key}: the later value is kept");
        let Some(lost) = &loser.1 else { continue };
        if ranked.is_eq() && !holder.known.contains(&(key.clone(), lost.clone())) {
            let kept = winner.1.as_ref().unwrap().device().to_owned();
            expected.insert(Conflict { what: key.clone(), kept, lost: lost.device().to_owned() });
        }
    }
    let told: BTreeSet<Conflict> = merged.conflicts.iter().cloned().collect();
    assert_eq!(told.len(), merged.conflicts.len(), "a key is told once");
    assert_eq!(told, expected, "what was lost unseen is told, and nothing else");
}

impl Device {
    fn meeting(&self) -> &Meeting {
        self.meeting.as_ref().unwrap()
    }

    // A change of the user or of the recorder, as the library makes it: marked, and known from now on.
    fn change(&mut self, draw: &mut Draw, now: UtcDateTime, records: bool) {
        if self.meeting.is_none() {
            return;
        }
        let here = self.here(now);
        let meeting = self.meeting.as_mut().unwrap();
        let before = values(meeting);
        let actions: Vec<ActionId> = match &meeting.minutes {
            MinutesState::Written { minutes } => minutes.actions.iter().map(|action| action.id.clone()).collect(),
            _ => Vec::new(),
        };
        let action = if actions.is_empty() { ActionId::of_rank(0) } else { actions[draw.below(actions.len())].clone() };
        let owes = meeting.minutes == MinutesState::Writing && meeting.transcribed_ms.is_none();
        match draw.below(if records { 15 } else { 11 }) {
            0 => {
                let title = ["Point produit", "Revue", "Sprint", "Démo"][draw.below(4)];
                Edit::Rename { title: title.into() }.apply(meeting, &here);
            }
            1 => {
                Edit::SetDone { action, done: draw.below(2) == 0 }.apply(meeting, &here);
            }
            2 => {
                let owner = [None, Some("Nathan"), Some("Lucas")][draw.below(3)].map(str::to_owned);
                Edit::SetOwner { action, owner }.apply(meeting, &here);
            }
            3 => {
                let due = [None, Some(date!(2026 - 12 - 14)), Some(date!(2026 - 12 - 21))][draw.below(3)];
                // A day the app shows, whatever its clock: both dates are always within a year of it.
                Edit::SetDue { action, due, today: date!(2026 - 12 - 02) }.apply(meeting, &here);
            }
            4 => {
                Edit::SetReminder { action, on: draw.below(2) == 0 }.apply(meeting, &here);
            }
            5 => {
                meeting.rewrite(&here);
            }
            6 => {
                let heard = meeting.transcript.clone();
                meeting.erased(Some(&heard), &here);
            }
            7 => {
                // A newer app, with a field it marks, set or removed.
                match [None, Some(true), Some(false)][draw.below(3)] {
                    Some(pinned) => meeting.extra.insert("pinned".into(), json!(pinned)),
                    None => meeting.extra.remove("pinned"),
                };
                here.wrote(meeting, "pinned");
            }
            8 => {
                // And one it never marks, only ever set.
                meeting.extra.insert("color".into(), json!(["blue", "green"][draw.below(2)]));
                here.changed(meeting);
            }
            9 => {
                let text = [None, Some("Résumé retapé"), Some("Autre résumé")][draw.below(3)].map(str::to_owned);
                Edit::RetypeSummary { text }.apply(meeting, &here);
            }
            10 => {
                let text = [None, Some("Bonjour"), Some("Salut")][draw.below(3)].map(str::to_owned);
                Edit::RetypeLine { at_ms: [0, 30_000][draw.below(2)], text }.apply(meeting, &here);
            }
            11 => {
                // Longer as it records, shorter as a cut end would make it.
                meeting.lasted(draw.below(90) as u64 * 60_000, &here);
            }
            12 => {
                if let Some(from_ms) = meeting.transcribed_ms {
                    let until_ms = (draw.below(3) != 0).then_some(from_ms + 30_000);
                    let mut held = mem::take(&mut meeting.transcript);
                    let lines = vec![line(from_ms, "On avance.")];
                    meeting.heard(&mut held, lines, from_ms, until_ms, &here);
                    meeting.transcript = held;
                }
            }
            13 if owes => {
                let action = |text: &str| ActionDraft { text: text.into(), owner: None, due: None, source: None };
                let minutes = match draw.below(3) {
                    0 => MinutesDraft::Failed,
                    1 => MinutesDraft::Writing,
                    _ => MinutesDraft::Written {
                        summary: "Une démo.".into(),
                        decisions: Vec::new(),
                        actions: vec![action("Préparer la démo"), action("Réserver la salle")],
                    },
                };
                meeting.drafted(minutes, &here);
            }
            14 if owes => {
                meeting.rehear(&here);
            }
            _ => {}
        }
        for (key, (_, stamp)) in values(meeting) {
            if let Some(stamp) = stamp.filter(|stamp| before.get(&key).and_then(|(_, at)| at.as_ref()) != Some(stamp)) {
                self.known.insert((key, stamp));
            }
        }
    }
}

// Every law on one merge of `x` with `y`: the same either way, idempotent, associative with a third copy, and the
// conflicts of the oracle.
fn merged(x: &Device, y: &Device, third: Option<&Meeting>) -> Merged {
    let (a, b) = (x.meeting().clone(), y.meeting().clone());
    let merged = merge(a.clone(), b.clone()).unwrap();
    let back = merge(b.clone(), a.clone()).unwrap();
    assert_eq!(back.meeting, merged.meeting, "commutative");
    let mut told = (merged.conflicts.clone(), back.conflicts);
    told.0.sort();
    told.1.sort();
    assert_eq!(told.0, told.1, "the same conflicts either way");
    let again = merge(merged.meeting.clone(), merged.meeting.clone()).unwrap();
    assert_eq!((again.meeting, again.conflicts), (merged.meeting.clone(), Vec::new()), "idempotent");
    if let Some(c) = third {
        let left = merge(merged.meeting.clone(), c.clone()).unwrap().meeting;
        let right = merge(a.clone(), merge(b.clone(), c.clone()).unwrap().meeting).unwrap().meeting;
        let middle = merge(merge(a, c.clone()).unwrap().meeting, b).unwrap().meeting;
        assert_eq!(left, right, "associative");
        assert_eq!(left, middle, "associative");
    }
    if let MinutesState::Written { minutes } = &merged.meeting.minutes {
        let dated = minutes.actions.iter().all(|action| !action.reminder || action.due.is_some());
        assert!(dated, "a reminder has a date");
    }
    // What a deletion keeps of two copies is what it would keep of their merge: the trace holds the marks the merge
    // would, the actions of other minutes left out alike.
    let deleted = |meeting: &Meeting| Trace::of(meeting, stamp(START, 0, "phone-1"));
    assert_eq!(deleted(x.meeting()).join(deleted(y.meeting())), deleted(&merged.meeting), "a trace joins as the merge");
    check(x, y, &merged);
    merged
}

fn receive(devices: &mut [Device; 3], to: usize, from: usize, now: UtcDateTime) {
    let Some(theirs) = devices[from].meeting.clone() else { return };
    let merged = match &devices[to].meeting {
        None => theirs,
        Some(_) => {
            let third = (0..3).find(|at| *at != to && *at != from).and_then(|at| devices[at].meeting.as_ref());
            merged(&devices[to], &devices[from], third).meeting
        }
    };
    let known = devices[from].known.clone();
    let device = &mut devices[to];
    device.known.extend(known);
    device.clock.saw(merged.ticks(), (device.hour)(now));
    device.meeting = Some(merged);
}

// Copies of one meeting from before T-131, never marked, as devices could each hold one: a title given, an action
// checked, a length, and a reminder without a date as an app before that rule left it.
fn legacy(draw: &mut Draw) -> Meeting {
    let mut legacy = Meeting {
        transcript: vec![line(0, "Bonjour à tous.")],
        minutes: written(&["Préparer la démo", "Réserver la salle"]),
        ..meeting("recorded-1")
    };
    let MinutesState::Written { minutes } = &mut legacy.minutes else { panic!("not written") };
    minutes.actions[0].reminder = true;
    minutes.actions[1].done = draw.below(2) == 0;
    legacy.title = [None, Some("Point produit".to_owned())][draw.below(2)].clone();
    legacy.duration_ms = [30, 31][draw.below(2)] * 60_000;
    legacy
}

fn history(case: u64) {
    let mut draw = Draw(case);
    let mut devices = devices();
    let mut now = START;
    if draw.below(2) == 0 {
        for device in &mut devices {
            device.meeting = Some(legacy(&mut draw));
        }
    } else {
        let phone = &mut devices[0];
        phone.meeting = Some(Meeting::begun(id("recorded-1"), START, Some(60), &phone.here(now)));
        let recording = values(phone.meeting());
        let written = recording.into_iter().filter_map(|(key, (_, stamp))| Some((key, stamp?)));
        phone.known.extend(written);
    }
    for _ in 0..STEPS {
        now += Duration::milliseconds(draw.below(3_000) as i64);
        let (to, from) = (draw.below(3), draw.below(3));
        if draw.below(5) < 3 {
            devices[to].change(&mut draw, now, to == 0);
        } else if to != from {
            receive(&mut devices, to, from, now);
        }
    }
    // Each merges with all, until all hold the same.
    for _ in 0..2 {
        for to in 0..3 {
            for from in 0..3 {
                if to != from {
                    receive(&mut devices, to, from, now);
                }
            }
        }
    }
    let [a, b, c] = &devices;
    assert_eq!(a.meeting, b.meeting, "converged");
    assert_eq!(b.meeting, c.meeting, "converged");
}

#[test]
fn every_history_of_three_devices_converges_loses_nothing_untold_and_tells_nothing_seen() {
    for case in 0..cases(2_000) as u64 {
        if panic::catch_unwind(AssertUnwindSafe(|| history(case))).is_err() {
            panic!("history case {case}");
        }
    }
}
