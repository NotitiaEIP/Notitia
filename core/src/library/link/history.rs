// What the link asks of the libraries, proved on histories: three devices, each with its own folder, key and hour,
// change, record, delete and send to each other in any order, late, twice or never, and are killed between two. Then
// each sends all it holds to all. As many as wished, in release:
// NOTITIA_CASES=20000 cargo test --release -p notitia link::history
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{self, AssertUnwindSafe};

use time::macros::{date, utc_datetime};
use time::{Duration, UtcDateTime};

use super::tests::Device;
use super::{Document, Name, Received};
use crate::library::Choice;
use crate::meeting::merge::Conflict;
use crate::meeting::testing::{heard, id, line, written};
use crate::meeting::{
    ActionDraft, ActionId, Change, Edit, KeepAudio, Meeting, MeetingId, MinutesDraft, MinutesState, Stamp, key,
};
use crate::testing::{Draw, cases};

const START: UtcDateTime = utc_datetime!(2026-12-02 10:00);
const STEPS: usize = 60;

// The minutes a value of an action belongs to, apart from the trace's code: whether they were written, and when. An
// action is named by its rank, so the first action of other minutes is another value.
type Minutes = (bool, Option<Stamp>);

// A write of a value: its minutes when it is a value of an action, its path, its stamp.
type Write = (Option<Minutes>, String, Stamp);

fn minutes(meeting: &Meeting) -> Minutes {
    let at = meeting.marks.get(key::MINUTES).map(|mark| mark.at().clone());
    (matches!(meeting.minutes, MinutesState::Written { .. }), at)
}

fn is_action(path: &str) -> bool {
    path.starts_with(key::ACTIONS)
}

fn write(of: &Minutes, path: String, at: Stamp) -> Write {
    (is_action(&path).then(|| of.clone()), path, at)
}

// Every write a meeting's marks hold.
fn writes(meeting: &Meeting) -> BTreeSet<Write> {
    let of = minutes(meeting);
    meeting.marked().map(|(path, mark)| write(&of, path, mark.at().clone())).collect()
}

// What a copy or a trace can tell of what its device knew: its marks carry every write of a value, and the writes of
// the actions of its own minutes alone.
fn carried(known: &BTreeSet<Write>, of: &Minutes) -> BTreeSet<Write> {
    known.iter().filter(|(minutes, _, _)| minutes.as_ref().is_none_or(|minutes| minutes == of)).cloned().collect()
}

// The values of `copy` a deletion that knew `known` had not seen, and whose minutes it held: each one lost to it.
fn unseen(copy: &Meeting, known: &BTreeSet<Write>, deletion: &Minutes, by: &Stamp) -> BTreeSet<Conflict> {
    let of = minutes(copy);
    let held = |path: &String| !is_action(path) || of == *deletion;
    copy.marked()
        .filter(|(path, _)| held(path))
        .filter(|(path, mark)| !known.contains(&write(&of, path.clone(), mark.at().clone())))
        .map(|(what, mark)| Conflict { what, kept: by.device().to_owned(), lost: mark.device().to_owned() })
        .collect()
}

struct Linked {
    device: Option<Device>,
    // Its hour from the true one: the computer three days ahead, past what a clock takes from another, the tablet
    // still in 1970.
    hour: fn(UtcDateTime) -> UtcDateTime,
    // Every write of each meeting this device has heard of, by its own changes and by what it received.
    known: BTreeMap<MeetingId, BTreeSet<Write>>,
    // What each of its deletions knew: its own copy, and every copy and trace it took since.
    traced: BTreeMap<MeetingId, BTreeSet<Write>>,
}

// A document on its way, with what its sender knew when it sent it.
#[derive(Clone)]
struct Sent {
    to: usize,
    document: Document,
    known: BTreeSet<Write>,
}

impl Linked {
    fn new(key: u8, hour: fn(UtcDateTime) -> UtcDateTime, stored: &[Meeting]) -> Self {
        let device = Device::new(key, hour(START), stored);
        let known = stored.iter().map(|meeting| (meeting.id.clone(), writes(meeting))).collect();
        Self { device: Some(device), hour, known, traced: BTreeMap::new() }
    }

    fn device(&self) -> &Device {
        self.device.as_ref().unwrap()
    }

    fn whole(&self, meeting: &MeetingId) -> Option<Meeting> {
        self.device().library.meeting(meeting).ok()
    }

    fn held(&self) -> Vec<Meeting> {
        self.ids().iter().filter_map(|meeting| self.whole(meeting)).collect()
    }

    fn ids(&self) -> Vec<MeetingId> {
        self.device().ids().iter().map(|meeting| id(meeting)).collect()
    }

    // A change of the user or of the recorder: each value it writes is known from now on.
    fn change(&mut self, meeting: &MeetingId, change: Change) {
        let before = self.whole(meeting).as_ref().map(writes).unwrap_or_default();
        self.device().apply(change);
        if let Some(after) = self.whole(meeting) {
            let known = self.known.entry(meeting.clone()).or_default();
            known.extend(writes(&after).difference(&before).cloned());
        }
    }

    fn delete(&mut self, meeting: &MeetingId) {
        let Some(copy) = self.whole(meeting) else { return };
        self.device().apply(Change::Delete { meetings: vec![meeting.clone()] });
        let known = carried(&self.known[meeting], &minutes(&copy));
        self.traced.insert(meeting.clone(), known);
    }

    fn trace(&self, meeting: &MeetingId) -> super::Trace {
        match self.device().sent(&Name::Deleted(meeting.clone())) {
            Some(Document::Deleted { trace, .. }) => trace,
            _ => panic!("no trace kept"),
        }
    }

    // What it sends under `name`, with what it can tell of what it knew.
    fn send(&self, to: usize, name: &Name) -> Option<Sent> {
        let document = self.device().sent(name)?;
        let known = match &document {
            Document::Meeting(copy) => carried(&self.known[&copy.id], &minutes(copy)),
            Document::Deleted { meeting, trace } => carried(&self.traced[meeting], &trace.minutes_written()),
            Document::Settings(_) => BTreeSet::new(),
        };
        Some(Sent { to, document, known })
    }

    // Received, and checked against what each side knew: a deletion tells exactly the values it had not seen.
    fn receive(&mut self, sent: &Sent) {
        let told = sent.known.clone();
        match &sent.document {
            Document::Meeting(copy) => {
                let meeting = &copy.id;
                if let Some(known) = self.traced.get(meeting) {
                    let trace = self.trace(meeting);
                    let lost = unseen(copy, known, &trace.minutes_written(), trace.at());
                    check(self.take(sent), lost);
                    self.traced.get_mut(meeting).unwrap().extend(told);
                } else {
                    assert!(!self.take(sent).deleted);
                    self.known.entry(meeting.clone()).or_default().extend(told);
                }
            }
            Document::Deleted { meeting, trace } => {
                let kept = self.whole(meeting).filter(|_| !self.traced.contains_key(meeting));
                let lost = kept.as_ref().map(|copy| unseen(copy, &told, &trace.minutes_written(), trace.at()));
                check(self.take(sent), lost.unwrap_or_default());
                let mut known = told;
                if let Some(copy) = &kept {
                    known.extend(carried(&self.known[meeting], &minutes(copy)));
                }
                self.traced.entry(meeting.clone()).or_default().extend(known);
            }
            Document::Settings(_) => {
                self.take(sent);
            }
        }
    }

    // Never refused here: no file of another app, none damaged.
    fn take(&self, sent: &Sent) -> Received {
        self.device().library.receive(sent.document.clone()).unwrap()
    }

    fn relaunch(&mut self) {
        let device = self.device.take().unwrap();
        self.device = Some(device.relaunched());
    }
}

fn check(received: Received, lost: BTreeSet<Conflict>) {
    assert!(received.deleted, "lost to a deletion");
    let told: BTreeSet<Conflict> = received.conflicts.iter().cloned().collect();
    assert_eq!(told.len(), received.conflicts.len(), "a value is told once");
    assert_eq!(told, lost, "what a deletion had not seen is told, and nothing else");
}

fn devices(draw: &mut Draw) -> [Linked; 3] {
    // Minutes written, and minutes failed that any device may ask again and the phone write anew.
    let recorded = [
        Meeting { minutes: written(&["Préparer la démo", "Réserver la salle"]), ..heard("recorded-1") },
        Meeting { minutes: MinutesState::Failed, ..heard("recorded-0") },
    ];
    // On the phone alone, or copied on each device as they were before the link.
    let copied: &[Meeting] = if draw.below(2) == 0 { &[] } else { &recorded };
    [
        Linked::new(1, |now| now, &recorded),
        Linked::new(2, |now| now + Duration::days(3), copied),
        Linked::new(3, |now| UtcDateTime::UNIX_EPOCH + (now - START), copied),
    ]
}

fn edit(draw: &mut Draw, copy: &Meeting) -> Edit {
    let actions: Vec<ActionId> = match &copy.minutes {
        MinutesState::Written { minutes } => minutes.actions.iter().map(|action| action.id.clone()).collect(),
        _ => Vec::new(),
    };
    let action = if actions.is_empty() { ActionId::of_rank(0) } else { actions[draw.below(actions.len())].clone() };
    match draw.below(5) {
        0 => Edit::Rename { title: ["Point produit", "Revue", "Sprint", "Démo"][draw.below(4)].into() },
        1 => Edit::SetDone { action, done: draw.below(2) == 0 },
        2 => Edit::SetOwner { action, owner: [None, Some("Nathan"), Some("Lucas")][draw.below(3)].map(str::to_owned) },
        3 => Edit::SetDue {
            action,
            due: [None, Some(date!(2026 - 12 - 14)), Some(date!(2026 - 12 - 21))][draw.below(3)],
        },
        _ => Edit::SetReminder { action, on: draw.below(2) == 0 },
    }
}

// What the recorder and the pipeline of the phone do: it alone records and hears.
fn record(draw: &mut Draw, phone: &mut Linked, recorded: &mut usize) {
    let heard: Vec<Meeting> = phone.held().into_iter().filter(|copy| copy.transcribed_ms.is_some()).collect();
    if draw.below(2) == 0 || heard.is_empty() {
        *recorded += 1;
        let meeting = id(&format!("recorded-{recorded}"));
        let started_at = *phone.device().hour.lock().unwrap();
        phone.change(&meeting, Change::Begin { id: meeting.clone(), started_at, offset_minutes: 60 });
        return;
    }
    let copy = &heard[draw.below(heard.len())];
    let from_ms = copy.transcribed_ms.unwrap_or_default();
    let until_ms = (draw.below(3) != 0).then_some(from_ms + 30_000);
    let lines = vec![line(from_ms, "On avance.")];
    phone.change(&copy.id, Change::Heard { meeting: copy.id.clone(), lines, from_ms, until_ms });
}

// Minutes written where they are owed: on any device until T-133 leaves them to the one that recorded, so that one
// meeting may have two minutes written, each with its actions.
fn draft(draw: &mut Draw, device: &mut Linked) {
    let owed =
        device.held().into_iter().filter(|copy| copy.minutes == MinutesState::Writing && copy.transcribed_ms.is_none());
    let owed: Vec<Meeting> = owed.collect();
    if owed.is_empty() {
        return;
    }
    let copy = &owed[draw.below(owed.len())];
    let action = |text: &str| ActionDraft { text: text.into(), owner: None, due: None, source: None };
    let minutes = match draw.below(3) {
        0 => MinutesDraft::Failed,
        _ => MinutesDraft::Written {
            summary: "Une démo.".into(),
            decisions: Vec::new(),
            actions: vec![action("Préparer la démo"), action("Réserver la salle")],
        },
    };
    device.change(&copy.id, Change::Drafted { meeting: copy.id.clone(), minutes });
}

// Each device holds the same documents, each meeting it lists and no other, and never one deleted.
fn converged(devices: &[Linked; 3]) {
    let held = |linked: &Linked| {
        let mut names = linked.device().library.names();
        names.sort();
        names.into_iter().map(|name| (linked.device().sent(&name), name)).collect::<Vec<_>>()
    };
    let phone = held(&devices[0]);
    for other in &devices[1..] {
        assert_eq!(held(other), phone, "converged");
    }
    for linked in devices {
        let listed: BTreeSet<MeetingId> = linked.ids().into_iter().collect();
        let names = linked.device().library.names();
        let kept = names.iter().filter_map(|name| if let Name::Meeting(id) = name { Some(id.clone()) } else { None });
        assert_eq!(kept.collect::<BTreeSet<_>>(), listed, "what is sent is what is listed");
        let deleted = names.iter().filter_map(|name| if let Name::Deleted(id) = name { Some(id) } else { None });
        assert!(deleted.into_iter().all(|id| !listed.contains(id)), "a meeting deleted is never listed");
    }
}

fn history(case: u64) {
    let mut draw = Draw(case);
    let mut devices = devices(&mut draw);
    let (mut now, mut recorded, mut on_the_way) = (START, 1, Vec::<Sent>::new());
    for _ in 0..STEPS {
        now += Duration::milliseconds(draw.below(3_000) as i64);
        for linked in &devices {
            *linked.device().hour.lock().unwrap() = (linked.hour)(now);
        }
        let at = draw.below(3);
        let ids = devices[at].ids();
        let meeting = (!ids.is_empty()).then(|| ids[draw.below(ids.len())].clone());
        let device = &mut devices[at];
        match (draw.below(16), meeting) {
            (0..=3, Some(meeting)) => {
                let edit = edit(&mut draw, &device.whole(&meeting).unwrap());
                device.change(&meeting, Change::Edit { meeting: meeting.clone(), edit });
            }
            (4, Some(meeting)) => device.delete(&meeting),
            (5, _) => {
                let keep_audio =
                    [KeepAudio::UntilHeard, KeepAudio::Day, KeepAudio::Week, KeepAudio::Month][draw.below(4)];
                device.device().library.choose(Choice { keep_audio: Some(keep_audio) });
            }
            (6..=7, _) => record(&mut draw, &mut devices[0], &mut recorded),
            (8, _) => draft(&mut draw, device),
            (9, Some(meeting)) => device.change(&meeting, Change::Rewrite { meeting: meeting.clone() }),
            (10..=12, _) => {
                let to = draw.below(3);
                let names = device.device().library.names();
                let name = &names[draw.below(names.len())];
                match device.send(to, name).filter(|_| to != at) {
                    Some(sent) if draw.below(2) == 0 => devices[to].receive(&sent),
                    Some(sent) => on_the_way.push(sent),
                    None => {}
                }
            }
            (13..=14, _) if !on_the_way.is_empty() => {
                let at = draw.below(on_the_way.len());
                // Now and then sent again later.
                let sent = if draw.below(4) == 0 { on_the_way[at].clone() } else { on_the_way.swap_remove(at) };
                devices[sent.to].receive(&sent);
            }
            (15, _) => device.relaunch(),
            _ => {}
        }
    }
    for sent in on_the_way {
        devices[sent.to].receive(&sent);
    }
    // Each sends all it holds to all, until all hold the same.
    for _ in 0..3 {
        for from in 0..3 {
            for to in (0..3).filter(|to| *to != from) {
                for name in devices[from].device().library.names() {
                    if let Some(sent) = devices[from].send(to, &name) {
                        devices[to].receive(&sent);
                    }
                }
            }
        }
    }
    converged(&devices);
    devices.iter_mut().for_each(Linked::relaunch);
    converged(&devices);
}

#[test]
fn every_history_of_three_linked_devices_converges_and_a_deletion_tells_what_it_had_not_seen() {
    for case in 0..cases(300) as u64 {
        if panic::catch_unwind(AssertUnwindSafe(|| history(case))).is_err() {
            panic!("history case {case}");
        }
    }
}
