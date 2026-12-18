// What the link asks of the libraries, proved on histories: three devices, each with its own folder, key and hour,
// change, record, delete and send to each other in any order, late, twice or never, and are killed between two. Only
// the phone records, hears and writes minutes; a copy of its audio travels with the meeting, goes when the meeting says
// it was erased and at 30 days on its own. Then each sends all it holds to all. As many as wished, in release:
// NOTITIA_CASES=20000 cargo test --release -p notitia link::history
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::panic::{self, AssertUnwindSafe};

use time::macros::{date, utc_datetime};
use time::{Duration, UtcDateTime};

use super::tests::Device;
use super::{Document, Name, Received};
use crate::library::Choice;
use crate::library::Origin;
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
    // Whether the sender held the audio of the meeting: a copy of it goes with the meeting, to a device that has not
    // got the meeting yet (the real audio travels in connection::history).
    audio: bool,
}

impl Linked {
    fn new(key: u8, hour: fn(UtcDateTime) -> UtcDateTime, stored: &[Meeting]) -> Self {
        let device = Device::new(key, hour(START), stored);
        let known = stored.iter().map(|meeting| (meeting.id.clone(), writes(meeting))).collect();
        let linked = Self { device: Some(device), hour, known, traced: BTreeMap::new() };
        stored.iter().for_each(|meeting| linked.give_audio(&meeting.id));
        linked
    }

    fn audio_file(&self, meeting: &MeetingId) -> std::path::PathBuf {
        self.device().path(&format!("{}.audio", meeting.as_str()))
    }

    fn has_audio(&self, meeting: &MeetingId) -> bool {
        self.audio_file(meeting).exists()
    }

    // A sound that is not one: only its file matters here, and when it goes.
    fn give_audio(&self, meeting: &MeetingId) {
        fs::write(self.audio_file(meeting), b"sound").unwrap();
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

    // Whatever `act` does, each value it writes is known from now on.
    fn track(&mut self, act: impl FnOnce(&Device)) {
        let before: Vec<(MeetingId, BTreeSet<Write>)> =
            self.held().iter().map(|copy| (copy.id.clone(), writes(copy))).collect();
        act(self.device());
        for (meeting, before) in before {
            if let Some(after) = self.whole(&meeting) {
                self.known.entry(meeting).or_default().extend(writes(&after).difference(&before).cloned());
            }
        }
    }

    // The audio past what the user keeps, as the session does it: the meetings recorded here are marked erased, and
    // the copies lose theirs at 30 days.
    fn tidy(&mut self) {
        self.track(|device| {
            device.library.erase_audio(None, || {});
        });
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
            Document::Settings(_) | Document::Devices(_) | Document::Organisation(_) => BTreeSet::new(),
        };
        let audio = matches!(&document, Document::Meeting(copy) if self.has_audio(&copy.id));
        Some(Sent { to, document, known, audio })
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
            Document::Settings(_) | Document::Devices(_) | Document::Organisation(_) => {
                self.take(sent);
            }
        }
    }

    // Never refused here: no file of another app, none damaged. What the session does with what it receives is done
    // here: the audio goes when it is shorter kept or erased, and the audio of a meeting new here comes with it.
    fn take(&mut self, sent: &Sent) -> Received {
        let new = matches!(&sent.document, Document::Meeting(copy) if self.whole(&copy.id).is_none());
        let received = self.device().library.receive(sent.document.clone(), &Origin::first_sync()).unwrap();
        if let Document::Meeting(copy) = &sent.document {
            let kept = self.whole(&copy.id);
            if new && sent.audio && kept.is_some_and(|kept| kept.audio_erased_at.is_none()) {
                self.give_audio(&copy.id);
            }
        }
        if received.erased || received.shorter {
            self.tidy();
        }
        received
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
    let on_the_phone = |meeting: Meeting| Meeting { recorded_on: Some(Device::called(1)), ..meeting };
    let recorded = [
        on_the_phone(Meeting {
            minutes: written(&["Préparer la démo", "Réserver la salle"]), ..heard("recorded-1")
        }),
        on_the_phone(Meeting { minutes: MinutesState::Failed, ..heard("recorded-0") }),
    ];
    // On the phone alone, or copied on each device, as a meeting is that was sent before.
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
            today: START.date(),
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
        phone.give_audio(&meeting);
        return;
    }
    let copy = &heard[draw.below(heard.len())];
    let from_ms = copy.transcribed_ms.unwrap_or_default();
    let until_ms = (draw.below(3) != 0).then_some(from_ms + 30_000);
    let lines = vec![line(from_ms, "On avance.")];
    phone.change(&copy.id, Change::Heard { meeting: copy.id.clone(), lines, from_ms, until_ms });
}

// Minutes written where they are owed: the phone's, which recorded the meetings.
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

// What only the device that records and hears a meeting changes, asked of another: refused, whatever it is.
fn refused(draw: &mut Draw, device: &Linked) {
    let held = device.held();
    if held.is_empty() {
        return;
    }
    let copy = &held[draw.below(held.len())];
    let meeting = copy.id.clone();
    let change = match draw.below(5) {
        0 => Change::Lasted { meeting, duration_ms: 99_000 },
        1 => Change::Heard {
            meeting,
            lines: vec![line(0, "Hors sujet.")],
            from_ms: copy.transcribed_ms.unwrap_or_default(),
            until_ms: None,
        },
        2 => Change::Drafted { meeting, minutes: MinutesDraft::Failed },
        3 => Change::Rehear { meeting },
        _ => Change::Erased { meeting },
    };
    device.device().apply(change);
    assert_eq!(device.whole(&copy.id).as_ref(), Some(copy), "refused: it is not the device that recorded it");
}

// A copy of an audio is gone once its meeting is 30 days old by the clock of its device, marked or not.
fn no_audio_is_kept_past_30_days(devices: &[Linked], now: UtcDateTime) {
    for linked in devices {
        let today = (linked.hour)(now);
        for copy in linked.held() {
            let aged = today - copy.started_at >= Duration::days(30);
            assert!(!aged || !linked.has_audio(&copy.id), "an audio of 30 days is kept");
        }
    }
}

// The audio of a meeting marked erased is gone from every device, and so is any past 30 days.
fn no_audio_is_kept_past_what_was_said(devices: &[Linked; 3], now: UtcDateTime) {
    no_audio_is_kept_past_30_days(devices, now);
    for linked in devices {
        for copy in linked.held().iter().filter(|copy| copy.audio_erased_at.is_some()) {
            assert!(!linked.has_audio(&copy.id), "the audio of a meeting erased is kept");
        }
    }
}

// Whoever wrote a value of the recording is the device that recorded the meeting, and no other.
fn only_the_recorder_writes_what_it_heard(devices: &[Linked; 3]) {
    for linked in devices {
        for copy in linked.held() {
            let recorder = copy.recorded_on.as_deref().expect("a meeting says where it was recorded");
            let mark = copy.marks.get(key::RECORDING);
            assert!(
                mark.is_none_or(|mark| mark.device() == recorder || mark.at().tick() == 0),
                "recording marked by {recorder}"
            );
        }
    }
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
    let (mut now, mut recorded, mut on_the_way, mut jumped) = (START, 1, Vec::<Sent>::new(), false);
    for _ in 0..STEPS {
        now += Duration::milliseconds(draw.below(3_000) as i64);
        set_hours(&devices, now);
        let at = draw.below(3);
        let ids = devices[at].ids();
        let meeting = (!ids.is_empty()).then(|| ids[draw.below(ids.len())].clone());
        let device = &mut devices[at];
        match (draw.below(20), meeting) {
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
            (8, _) if at == 0 => draft(&mut draw, device),
            (8, _) => refused(&mut draw, device),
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
            (16, _) => device.tidy(),
            // All the devices a month on, once: the audio of the meetings made so far is past what is kept.
            (17, _) if !jumped && draw.below(4) == 0 => {
                jumped = true;
                now += Duration::days(31);
            }
            _ => {}
        }
    }
    set_hours(&devices, now);
    for sent in on_the_way {
        devices[sent.to].receive(&sent);
    }
    // Each sends all it holds to all, until all hold the same; then the audio goes where it is due, which marks the
    // meetings of the phone, which are sent again.
    exchange(&mut devices);
    // The phone not heard from again, its copies go at 30 days all the same, without a mark of its own.
    devices[1..].iter_mut().for_each(Linked::tidy);
    no_audio_is_kept_past_30_days(&devices[1..], now);
    devices.iter_mut().for_each(Linked::tidy);
    exchange(&mut devices);
    converged(&devices);
    devices.iter_mut().for_each(Linked::tidy);
    converged(&devices);
    no_audio_is_kept_past_what_was_said(&devices, now);
    only_the_recorder_writes_what_it_heard(&devices);
    devices.iter_mut().for_each(Linked::relaunch);
    converged(&devices);
}

fn set_hours(devices: &[Linked; 3], now: UtcDateTime) {
    for linked in devices {
        *linked.device().hour.lock().unwrap() = (linked.hour)(now);
    }
}

fn exchange(devices: &mut [Linked; 3]) {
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
}

#[test]
fn every_history_of_three_linked_devices_converges_and_a_deletion_tells_what_it_had_not_seen() {
    for case in 0..cases(300) as u64 {
        if panic::catch_unwind(AssertUnwindSafe(|| history(case))).is_err() {
            panic!("history case {case}");
        }
    }
}
