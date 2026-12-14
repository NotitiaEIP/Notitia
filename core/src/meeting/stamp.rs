use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use time::{Duration, UtcDateTime};

use super::{Action, Extra, Meeting, MinutesState, instant};

// The values a device writes on its own, each marked apart, so that two devices that changed two of them keep both
// (docs/adr/0020-lien-entre-appareils.md).
pub(crate) mod key {
    use crate::meeting::ActionId;

    // Of a meeting. The recording is what the device that records writes of it: its start, its length, its lines and
    // how far they are heard.
    pub(crate) const TITLE: &str = "title";
    pub(crate) const MINUTES: &str = "minutes";
    pub(crate) const RECORDING: &str = "recording";
    // Kept for the names the user will give the voices: nothing marks it yet.
    pub(crate) const SPEAKERS: &str = "speakers";
    // Of an action. Its due date and its reminder are one value: a reminder leaves with its date.
    pub(crate) const DONE: &str = "done";
    pub(crate) const OWNER: &str = "owner";
    pub(crate) const DUE: &str = "due";
    // Of the settings.
    pub(crate) const KEEP_AUDIO: &str = "keepAudio";
    // Of a linked device: the name its owner gave it. Of a folder too.
    pub(crate) const NAME: &str = "name";
    // Of how the user files a meeting, on their own devices only (src/library/organisation.rs).
    pub(crate) const PINNED: &str = "pinned";
    pub(crate) const FOLDER: &str = "folder";
    pub(crate) const TAGS: &str = "tags";
    pub(crate) const TRASHED: &str = "trashed";

    // Where the values of the actions are named, in a conflict or a trace: `actions/<id>/done`.
    pub(crate) const ACTIONS: &str = "actions/";
    // What the user retyped over the minutes and the lines: `edited/summary`, `edited/decisions`, `edited/lines/<ms>`.
    pub(crate) const EDITED: &str = "edited/";
    pub(crate) const SUMMARY: &str = "summary";
    pub(crate) const DECISIONS: &str = "decisions";
    pub(crate) const LINES: &str = "lines/";

    pub(crate) fn edited(value: &str) -> String {
        format!("{EDITED}{value}")
    }

    pub(crate) fn edited_line(at_ms: u64) -> String {
        format!("{EDITED}{LINES}{at_ms}")
    }

    pub(crate) fn action(id: &str) -> String {
        format!("{ACTIONS}{id}/")
    }

    // The action a value is of, and the value's own name: `actions/<id>/done` is the `done` of the action `<id>`, and
    // every value under `edited/` is `edited`, what the user retyped. Any other name, a value of the meeting or one a
    // newer app wrote, is kept whole.
    pub(crate) fn split(what: &str) -> (Option<ActionId>, &str) {
        if what.starts_with(EDITED) {
            return (None, &what[..EDITED.len() - 1]);
        }
        let of_action = what
            .strip_prefix(ACTIONS)
            .and_then(|rest| rest.split_once('/'))
            .filter(|(_, value)| !value.is_empty())
            .and_then(|(id, value)| Some((ActionId::new(id).ok()?, value)));
        of_action.map_or((None, what), |(id, value)| (Some(id), value))
    }
}

// A tick holds the milliseconds since 1970 above, and below them the count of the stamps given within that
// millisecond: comparing two stamps and moving the clock are then plain arithmetic.
const COUNT_BITS: u32 = 16;
const COUNT: u64 = (1 << COUNT_BITS) - 1;
// 9999-12-31T23:59:59.999Z, the last millisecond the format can write: the clock stops there.
const LAST_MS: u64 = 253_402_300_799_999;
const LAST: u64 = LAST_MS << COUNT_BITS | COUNT;

// The first tick of the millisecond of `instant`. A clock set before 1970 counts as 1970.
fn tick_of(instant: UtcDateTime) -> u64 {
    let ms = instant.unix_timestamp_nanos().div_euclid(1_000_000);
    (ms.clamp(0, i128::from(LAST_MS)) as u64) << COUNT_BITS
}

// When and where a value was written: its tick, then its device, which tells apart two stamps of the same tick.
// Written as `2026-12-02T10:00:00.123Z/0/<device>`, the hour, the count and the device: never a word of a meeting.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Stamp {
    tick: u64,
    device: String,
}

// The stamp of a value never marked, that a merge kept: earlier than every other, and seen by none.
static ZERO: Stamp = Stamp { tick: 0, device: String::new() };

fn is_zero(stamp: &Stamp) -> bool {
    *stamp == ZERO
}

impl Stamp {
    pub(crate) fn device(&self) -> &str {
        &self.device
    }

    pub(crate) fn tick(&self) -> u64 {
        self.tick
    }
}

// Always three digits to the millisecond, so that a stamp is written back as it was read.
fn write(tick: u64, device: &str) -> String {
    let at = UtcDateTime::UNIX_EPOCH.saturating_add(Duration::milliseconds((tick >> COUNT_BITS) as i64));
    let (year, month, day, hour, minute) = (at.year(), u8::from(at.month()), at.day(), at.hour(), at.minute());
    let (second, millisecond, count) = (at.second(), at.millisecond(), tick & COUNT);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millisecond:03}Z/{count}/{device}")
}

// The instant is read as every other of the format: years 0 to 9999 once in UTC, so a stamp read is written back. One
// before 1970 is refused: no clock of the core gives one. The device comes last, so it may hold any character.
fn read<E: serde::de::Error>(text: &str) -> Result<(u64, &str), E> {
    let mut parts = text.splitn(3, '/');
    let (Some(instant), Some(count), Some(device)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(E::custom("a stamp is an instant, a count and a device"));
    };
    let ms = instant::parse::<E>(instant)?.unix_timestamp_nanos().div_euclid(1_000_000);
    let ms = u64::try_from(ms).map_err(|_| E::custom("a stamp comes after 1970"))?;
    let count: u16 = count.parse().map_err(E::custom)?;
    Ok((ms << COUNT_BITS | u64::from(count), device))
}

impl Serialize for Stamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&write(self.tick, &self.device))
    }
}

impl<'de> Deserialize<'de> for Stamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let (tick, device) = read::<D::Error>(&text)?;
        Ok(Self { tick, device: device.to_owned() })
    }
}

// The stamp of a value, and what its writer knew of it: a value overwritten by a device that had not seen it is a
// conflict, which a single date could not tell. A device that renamed twice would hide that it never saw the first
// title of another.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(from = "Read")]
pub(crate) struct Mark {
    at: Stamp,
    #[serde(skip_serializing_if = "Seen::is_empty")]
    seen: Seen,
    // What a newer app says of this write: it goes with the next write of the value.
    #[serde(flatten)]
    extra: Extra,
}

// A mark as another app or device wrote it, made canonical once read.
#[derive(Deserialize)]
struct Read {
    at: Stamp,
    #[serde(default)]
    seen: Seen,
    #[serde(flatten)]
    extra: Extra,
}

impl From<Read> for Mark {
    fn from(Read { at, seen, extra }: Read) -> Self {
        Self { at, seen, extra }.canonical()
    }
}

impl Mark {
    #[cfg(test)]
    pub(crate) fn at(&self) -> &Stamp {
        &self.at
    }

    // Its own device is seen by its stamp, up to it: one way to write a mark, so that two marks that say the same are
    // equal, and a merge gives the same whatever the order, even of a mark another app wrote otherwise.
    fn canonical(mut self) -> Self {
        let at = &self.at;
        self.seen.0.retain(|device, tick| *device != at.device || *tick > at.tick);
        self
    }
}

// Device by device, the latest stamp of a value its writer had seen. Never its own device, which its stamp speaks
// for: one value has one way to be written. Written as a list of stamps.
#[derive(Clone, Default, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub(crate) struct Seen(BTreeMap<String, u64>);

impl Seen {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn see(&mut self, stamp: Stamp) {
        let seen = self.0.entry(stamp.device).or_insert(stamp.tick);
        *seen = stamp.tick.max(*seen);
    }

    fn of(&self, device: &str) -> u64 {
        self.0.get(device).copied().unwrap_or(0)
    }
}

impl Serialize for Seen {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|(device, tick)| write(*tick, device)))
    }
}

impl<'de> Deserialize<'de> for Seen {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut seen = Self::default();
        Vec::<Stamp>::deserialize(deserializer)?.into_iter().for_each(|stamp| seen.see(stamp));
        Ok(seen)
    }
}

// The marks of the values of a meeting, of an action or of the settings, under the name of each value. A value never
// written since T-131 has none: it counts as the oldest. Only the link makes two copies of a meeting, and it arrives
// with the marks.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(transparent)]
pub struct Marks(BTreeMap<String, Mark>);

impl Marks {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    // `key` written here. Its mark comes after the one it replaces, which it has seen, whatever the clock of the device
    // that wrote that one: a device set in 2099 does not keep the others from writing, nor drags their clock there.
    pub(crate) fn wrote(&mut self, key: &str, stamp: &Stamp) {
        let Some(mark) = self.0.get_mut(key) else {
            let mark = Mark { at: stamp.clone(), seen: Seen::default(), extra: Extra::new() };
            self.0.insert(key.to_owned(), mark);
            return;
        };
        let tick = stamp.tick.max(mark.at.tick.saturating_add(1).min(LAST));
        let replaced = std::mem::replace(&mut mark.at, Stamp { tick, device: stamp.device.clone() });
        if !is_zero(&replaced) {
            mark.seen.see(replaced);
        }
        mark.seen.0.remove(&stamp.device);
        mark.extra.clear();
    }

    pub(crate) fn ticks(&self) -> impl Iterator<Item = u64> + '_ {
        self.0.values().map(|mark| mark.at.tick)
    }
}

// How two versions of a value become one (ADR 0020, rules 12 and 13). Here, beside the fields of a mark; which value
// goes with which key is the merge's.
pub(crate) mod register {
    use std::cmp::Ordering;

    use serde::Serialize;

    use super::{Extra, Mark, Marks, Seen, Stamp, ZERO, is_zero};

    // A value as one device holds it. Without a mark it was never written since T-131: the oldest.
    pub(crate) struct Version<T> {
        pub value: T,
        pub mark: Option<Mark>,
    }

    // The devices of the value kept and of a value it overwrote without having seen it.
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
    #[cfg_attr(test, derive(Debug))]
    pub(crate) struct Lost {
        pub kept: String,
        pub lost: String,
    }

    // A value without a mark: earlier than every stamp, and never lost unseen. Merged with others it keeps what
    // they had seen, so that the order of the merges changes nothing of it.
    fn zero() -> Mark {
        Mark { at: ZERO.clone(), seen: Seen::default(), extra: Extra::new() }
    }

    // Values equal compare equal, which spares writing them; JSON otherwise, the same order on every device.
    fn bytes<T: PartialEq + Serialize>(a: &T, b: &T) -> Ordering {
        if a == b {
            return Ordering::Equal;
        }
        serde_json::to_vec(a).unwrap_or_default().cmp(&serde_json::to_vec(b).unwrap_or_default())
    }

    impl Marks {
        pub(crate) fn take(&mut self, key: &str) -> Option<Mark> {
            self.0.remove(key)
        }

        pub(crate) fn put(&mut self, key: &str, mark: Option<Mark>) {
            if let Some(mark) = mark {
                self.0.insert(key.to_owned(), mark);
            }
        }

        pub(crate) fn keys(&self) -> impl Iterator<Item = &String> {
            self.0.keys()
        }

        pub(crate) fn get(&self, key: &str) -> Option<&Mark> {
            self.0.get(key)
        }

        pub(crate) fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
            self.0.retain(|key, _| keep(key));
        }

        // The marks named under `prefix`, taken out and named without it: the values of a part, merged on their own.
        pub(crate) fn take_within(&mut self, prefix: &str) -> Marks {
            let within = self.0.extract_if(.., |key, _| key.starts_with(prefix));
            Marks(within.map(|(key, mark)| (key[prefix.len()..].to_owned(), mark)).collect())
        }

        // Back under `prefix`, once merged.
        pub(crate) fn put_within(&mut self, prefix: &str, marks: Marks) {
            self.0.extend(marks.0.into_iter().map(|(key, mark)| (format!("{prefix}{key}"), mark)));
        }
    }

    impl Mark {
        // Whether a write stamped `at` is one this mark's writer knew of, its own device up to its own stamp.
        fn saw(&self, at: &Stamp) -> bool {
            let own = if at.device == self.at.device { self.at.tick } else { 0 };
            at.tick <= self.seen.of(&at.device).max(own)
        }

        // Whether this write is one the writer of `known` had not seen: never a value without a mark.
        pub(crate) fn unseen_by(&self, known: Option<&Mark>) -> bool {
            !is_zero(&self.at) && !known.is_some_and(|known| known.saw(&self.at))
        }

        pub(crate) fn device(&self) -> &str {
            &self.at.device
        }
    }

    // Two marks of one value as one, whatever the values: the later stamp, and all that either had seen.
    pub(crate) fn joined(a: Option<Mark>, b: Option<Mark>) -> Option<Mark> {
        let unit = |mark| Version { value: (), mark };
        let same = |_: &(), _: &()| Ordering::Equal;
        unit(a).join(unit(b), same, same).0.mark
    }

    impl<T: PartialEq + Serialize> Version<T> {
        fn at(&self) -> &Stamp {
            self.mark.as_ref().map_or(&ZERO, |mark| &mark.at)
        }

        // What a newer app added to its mark, if anything.
        fn extra(&self) -> Option<&Extra> {
            self.mark.as_ref().map(|mark| &mark.extra).filter(|extra| !extra.is_empty())
        }

        // The same write of the value: the same stamp, the same value. What it was seen with may differ.
        pub(crate) fn same_write(&self, other: &Self) -> bool {
            self.at() == other.at() && self.value == other.value
        }

        // First by `rank`, a priority of the value over every date, then by stamp, then by `tiebreak` for two versions
        // of the same stamp, as two never marked, then by bytes. A total order: the later of each pair is a join,
        // commutative, associative and idempotent, whatever the order of the merges.
        pub(crate) fn later(
            &self,
            other: &Self,
            rank: impl Fn(&T, &T) -> Ordering,
            tiebreak: impl Fn(&T, &T) -> Ordering,
        ) -> Ordering {
            rank(&self.value, &other.value)
                .then_with(|| self.at().cmp(other.at()))
                .then_with(|| tiebreak(&self.value, &other.value))
                .then_with(|| bytes(&self.value, &other.value))
                .then_with(|| bytes(&self.extra(), &other.extra()))
        }

        // The later of two versions, its mark having seen all that either had seen.
        //
        // A value that loses on `rank` is what the winner was awaited for: never lost. Otherwise a value that loses
        // with a stamp the winner had not seen is, as is the anomaly of two values with one stamp.
        pub(crate) fn join(
            self,
            other: Self,
            rank: impl Fn(&T, &T) -> Ordering,
            tiebreak: impl Fn(&T, &T) -> Ordering,
        ) -> (Self, Option<Lost>) {
            let ranked = rank(&self.value, &other.value).is_eq();
            let (winner, loser) = match self.later(&other, rank, tiebreak) {
                Ordering::Less => (other, self),
                _ => (self, other),
            };
            let (value, mut kept) = (winner.value, winner.mark.unwrap_or_else(zero));
            let (other, gone) = (loser.value, loser.mark.unwrap_or_else(zero));
            let unseen = !is_zero(&gone.at) && (gone.at == kept.at || !kept.saw(&gone.at));
            let lost = (ranked && value != other && unseen)
                .then(|| Lost { kept: kept.at.device.clone(), lost: gone.at.device.clone() });
            gone.seen.0.into_iter().for_each(|(device, tick)| kept.seen.see(Stamp { tick, device }));
            if !is_zero(&gone.at) {
                kept.seen.see(gone.at);
            }
            let kept = kept.canonical();
            let unmarked = is_zero(&kept.at) && kept.seen.is_empty() && kept.extra.is_empty();
            (Self { value, mark: (!unmarked).then_some(kept) }, lost)
        }
    }
}

impl Meeting {
    fn actions(&self) -> &[Action] {
        match &self.minutes {
            MinutesState::Written { minutes } => &minutes.actions,
            _ => &[],
        }
    }

    // Every tick the meeting tells of: when it last changed, and when each of its values was written.
    pub(crate) fn ticks(&self) -> impl Iterator<Item = u64> + '_ {
        let marks = self.actions().iter().map(|action| &action.marks).chain([&self.marks]);
        marks.flat_map(Marks::ticks).chain([tick_of(self.modified_at)])
    }

    // The mark of each value, under the path that names it in a conflict: `title`, `actions/<id>/done`.
    pub(crate) fn marked(&self) -> impl Iterator<Item = (String, &Mark)> {
        let own = self.marks.0.iter().map(|(key, mark)| (key.clone(), mark));
        let actions = self.actions().iter().flat_map(|action| {
            let within = key::action(action.id.as_str());
            action.marks.0.iter().map(move |(key, mark)| (format!("{within}{key}"), mark))
        });
        own.chain(actions)
    }
}

// The hybrid clock of this device: the hour, but never back, and later than every stamp it saw. Lock-free: the
// settings are stamped under their own lock, which is never taken with another.
pub(crate) struct Stamper {
    // The last tick given or seen.
    last: AtomicU64,
    device: String,
}

impl Stamper {
    pub(crate) fn new(device: String) -> Self {
        Self { last: AtomicU64::new(0), device }
    }

    pub(crate) fn device(&self) -> &str {
        &self.device
    }

    // At the end of the year 9999 the clock stops, and a stamp of the format is always written.
    pub(crate) fn next(&self, now: UtcDateTime) -> Stamp {
        let now = tick_of(now);
        let after = |last: u64| last.saturating_add(1).min(LAST).max(now);
        // One word, changed whole: Relaxed keeps the order of its own changes, the only one that matters here.
        let last = self.last.update(Ordering::Relaxed, Ordering::Relaxed, after);
        Stamp { tick: after(last), device: self.device.clone() }
    }

    // Past stamps read or received, but never more than a day past the hour: a file or a device whose clock is years
    // ahead would date every write here years ahead too. Nothing else is kept of the clock: the files say where it was.
    pub(crate) fn saw(&self, ticks: impl IntoIterator<Item = u64>, now: UtcDateTime) {
        let bound = tick_of(now.saturating_add(Duration::DAY));
        let latest = ticks.into_iter().max().unwrap_or(0).min(bound);
        self.last.fetch_max(latest, Ordering::Relaxed);
    }
}

// Stamps the tests write, from the hour, the count and the device.
#[cfg(test)]
pub(crate) mod testing {
    use time::UtcDateTime;

    use super::*;

    pub fn stamp(at: UtcDateTime, count: u16, device: &str) -> Stamp {
        Stamp { tick: tick_of(at) | u64::from(count), device: device.into() }
    }

    // Canonical, as every mark read or written.
    pub fn mark(at: Stamp, seen: &[Stamp]) -> Mark {
        let mut mark = Mark { at, seen: Seen::default(), extra: Extra::new() };
        seen.iter().cloned().for_each(|stamp| mark.seen.see(stamp));
        mark.canonical()
    }

    pub fn marks(marks: &[(&str, Mark)]) -> Marks {
        Marks(marks.iter().map(|(key, mark)| ((*key).to_owned(), mark.clone())).collect())
    }

    // The values marked, when their stamps do not matter.
    pub fn keys(marks: &Marks) -> Vec<&str> {
        marks.0.keys().map(String::as_str).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use serde_json::json;
    use time::macros::utc_datetime;

    use super::testing::{mark, marks, stamp};
    use super::*;
    use crate::meeting::ActionId;
    use crate::meeting::testing::meeting;
    use crate::testing::each_damaged;

    const NOW: UtcDateTime = utc_datetime!(2026-12-02 10:00);
    const TEXT: &str = "\"2026-12-02T10:00:00.123Z/7/phone-1\"";

    fn read(text: &str) -> Option<Stamp> {
        serde_json::from_str(text).ok()
    }

    fn text(stamp: &Stamp) -> String {
        serde_json::to_string(stamp).unwrap()
    }

    #[test]
    fn a_stamp_is_written_as_its_hour_its_count_and_its_device_and_read_back_alike() {
        let read = read(TEXT).unwrap();
        assert_eq!(read, stamp(utc_datetime!(2026-12-02 10:00:00.123), 7, "phone-1"));
        assert_eq!(text(&read), TEXT);
        // The millisecond always with its three digits: written back to the byte.
        assert_eq!(text(&stamp(NOW, 0, "phone-1")), "\"2026-12-02T10:00:00.000Z/0/phone-1\"");
    }

    #[test]
    fn a_stamp_read_with_an_offset_or_past_the_millisecond_is_written_in_utc_to_the_millisecond() {
        for (read_as, written) in [
            ("2026-12-02T11:00:00.123+01:00/7/a", "2026-12-02T10:00:00.123Z/7/a"),
            ("2026-12-02T10:00:00.1239Z/7/a", "2026-12-02T10:00:00.123Z/7/a"),
            ("2026-12-02T10:00:00Z/+7/a", "2026-12-02T10:00:00.000Z/7/a"),
        ] {
            assert_eq!(text(&read(&json!(read_as).to_string()).unwrap()), json!(written).to_string());
        }
    }

    #[test]
    fn the_device_is_the_rest_of_the_text_whatever_it_holds() {
        let slashed = read("\"2026-12-02T10:00:00.000Z/0/a/b c\"").unwrap();
        assert_eq!(slashed.device(), "a/b c");
        assert_eq!(read("\"2026-12-02T10:00:00.000Z/0/\"").unwrap().device(), "");
    }

    #[test]
    fn what_is_not_a_stamp_is_refused() {
        for text in [
            "2026-12-02T10:00:00.000Z",
            "2026-12-02T10:00:00.000Z/0",
            "2026-12-02T10:00:00.000Z//a",
            "2026-12-02T10:00:00.000Z/-1/a",
            "2026-12-02T10:00:00.000Z/65536/a",
            "2026-12-02/0/a",
            "1969-12-31T23:59:59.999Z/0/a",
            "9999-12-31T23:59:59-01:00/0/a",
            "/0/a",
            "",
        ] {
            assert_eq!(read(&json!(text).to_string()), None, "{text}");
        }
        assert_eq!(read("42"), None);
    }

    #[test]
    fn stamps_follow_the_hour_then_the_count_then_the_device() {
        let ordered = [
            stamp(utc_datetime!(1970-01-01 0:00), 0, "a"),
            stamp(NOW, 0, "b"),
            stamp(NOW, 1, "a"),
            stamp(NOW, 1, "b"),
            stamp(NOW + Duration::MILLISECOND, 0, "a"),
            stamp(utc_datetime!(9999-12-31 23:59:59.999), u16::MAX, "a"),
        ];
        assert!(ordered.windows(2).all(|pair| pair[0] < pair[1]));
        // The last one the format can write.
        assert_eq!(text(&ordered[5]), "\"9999-12-31T23:59:59.999Z/65535/a\"");
    }

    #[test]
    fn a_mark_is_written_with_what_its_writer_had_seen_and_read_back_alike() {
        let written = mark(stamp(NOW, 0, "phone-1"), &[stamp(NOW, 3, "computer-1"), stamp(NOW, 1, "tablet")]);
        let text = serde_json::to_string(&written).unwrap();
        assert_eq!(
            text,
            "{\"at\":\"2026-12-02T10:00:00.000Z/0/phone-1\",\"seen\":[\"2026-12-02T10:00:00.000Z/3/computer-1\",\
             \"2026-12-02T10:00:00.000Z/1/tablet\"]}"
        );
        assert_eq!(serde_json::from_str::<Mark>(&text).unwrap(), written);
        let alone = mark(stamp(NOW, 0, "phone-1"), &[]);
        assert_eq!(serde_json::to_string(&alone).unwrap(), "{\"at\":\"2026-12-02T10:00:00.000Z/0/phone-1\"}");
    }

    #[test]
    fn what_was_seen_of_a_device_twice_keeps_the_latest_and_what_a_newer_app_added_stays() {
        let text = "{\"at\":\"2026-12-02T10:00:00.000Z/0/a\",\"by\":\"Lucas\",\"seen\":[\"2026-12-02T10:00:00.000Z/3/b\",\
                    \"2026-12-02T10:00:00.000Z/1/b\"]}";
        let read: Mark = serde_json::from_str(text).unwrap();
        assert_eq!(read.seen, mark(stamp(NOW, 0, "a"), &[stamp(NOW, 3, "b")]).seen);
        assert_eq!(read.extra.get("by"), Some(&json!("Lucas")));
    }

    // As a newer app, or a device of another version, could write it: the same mark as without the entry.
    #[test]
    fn a_mark_read_with_its_own_device_seen_up_to_its_stamp_is_read_without_it() {
        let text = "{\"at\":\"2026-12-02T10:00:00.000Z/5/a\",\"seen\":[\"2026-12-02T10:00:00.000Z/3/a\",\
                    \"2026-12-02T10:00:00.000Z/1/b\"]}";
        let read: Mark = serde_json::from_str(text).unwrap();
        assert_eq!(read, mark(stamp(NOW, 5, "a"), &[stamp(NOW, 1, "b")]));
        assert_eq!(read.seen.0.len(), 1);
    }

    #[test]
    fn a_first_write_is_marked_with_the_stamp_of_its_change() {
        let mut written = Marks::default();
        written.wrote(key::TITLE, &stamp(NOW, 0, "phone-1"));
        assert_eq!(written, marks(&[(key::TITLE, mark(stamp(NOW, 0, "phone-1"), &[]))]));
    }

    #[test]
    fn a_write_comes_after_the_value_it_replaces_and_has_seen_it() {
        let from_2099 = stamp(utc_datetime!(2099-01-01 0:00), 4, "computer-1");
        let mut renamed = marks(&[(key::TITLE, mark(from_2099.clone(), &[stamp(NOW, 0, "tablet")]))]);
        renamed.wrote(key::TITLE, &stamp(NOW, 0, "phone-1"));
        let after = stamp(utc_datetime!(2099-01-01 0:00), 5, "phone-1");
        assert_eq!(renamed, marks(&[(key::TITLE, mark(after.clone(), &[from_2099, stamp(NOW, 0, "tablet")]))]));
        assert!(renamed.0[key::TITLE].at > stamp(utc_datetime!(2099-01-01 0:00), 4, "computer-1"));
    }

    #[test]
    fn a_device_that_writes_its_own_value_again_has_seen_it_by_its_stamp_alone() {
        let mut written = marks(&[(key::DONE, mark(stamp(NOW, 2, "phone-1"), &[stamp(NOW, 1, "computer-1")]))]);
        written.0.get_mut(key::DONE).unwrap().extra.insert("by".into(), json!("Lucas"));
        written.wrote(key::DONE, &stamp(NOW, 9, "phone-1"));
        assert_eq!(written, marks(&[(key::DONE, mark(stamp(NOW, 9, "phone-1"), &[stamp(NOW, 1, "computer-1")]))]));
        // Within the same tick as the value it replaces: the next one.
        written.wrote(key::DONE, &stamp(NOW, 0, "phone-1"));
        assert_eq!(written.0[key::DONE].at, stamp(NOW, 10, "phone-1"));
    }

    // A value never marked that a merge kept has the zero stamp: written over, it leaves nothing seen.
    #[test]
    fn a_write_over_a_value_never_marked_has_seen_nothing() {
        let mut written = marks(&[(key::MINUTES, mark(stamp(UtcDateTime::UNIX_EPOCH, 0, ""), &[]))]);
        written.wrote(key::MINUTES, &stamp(NOW, 0, "phone-1"));
        assert_eq!(written, marks(&[(key::MINUTES, mark(stamp(NOW, 0, "phone-1"), &[]))]));
    }

    #[test]
    fn a_meeting_tells_when_it_changed_and_when_each_value_was_written() {
        let mut dated = meeting("recorded-1");
        dated.marks.wrote(key::TITLE, &stamp(NOW, 0, "phone-1"));
        let MinutesState::Written { minutes } = &mut dated.minutes else { panic!("not written") };
        minutes.actions[0].marks.wrote(key::DONE, &stamp(NOW, 5, "phone-1"));
        let mut ticks: Vec<u64> = dated.ticks().collect();
        ticks.sort_unstable();
        let expected = [tick_of(dated.modified_at), stamp(NOW, 0, "").tick, stamp(NOW, 5, "").tick];
        assert_eq!(ticks, expected);
    }

    #[test]
    fn the_clock_goes_on_from_the_hour_and_never_back() {
        let clock = Stamper::new("phone-1".into());
        assert_eq!(clock.next(NOW), stamp(NOW, 0, "phone-1"));
        assert_eq!(clock.next(NOW), stamp(NOW, 1, "phone-1"));
        // An hour set back: the count goes on.
        assert_eq!(clock.next(NOW - Duration::HOUR), stamp(NOW, 2, "phone-1"));
        let later = NOW + Duration::MILLISECOND;
        assert_eq!(clock.next(later), stamp(later, 0, "phone-1"));
    }

    #[test]
    fn a_full_count_moves_the_clock_to_the_next_millisecond() {
        let clock = Stamper::new("phone-1".into());
        clock.saw([stamp(NOW, u16::MAX, "").tick], NOW);
        assert_eq!(clock.next(NOW), stamp(NOW + Duration::MILLISECOND, 0, "phone-1"));
    }

    #[test]
    fn the_clock_goes_past_what_it_saw_but_never_more_than_a_day_past_the_hour() {
        let clock = Stamper::new("phone-1".into());
        clock.saw([stamp(NOW + Duration::HOUR, 3, "computer-1").tick, stamp(NOW, 0, "").tick], NOW);
        assert_eq!(clock.next(NOW), stamp(NOW + Duration::HOUR, 4, "phone-1"));
        // A file of the year 9999, a device set in 2099: a day ahead at most.
        clock.saw([stamp(utc_datetime!(9999-12-31 23:59:59.999), u16::MAX, "").tick], NOW);
        assert_eq!(clock.next(NOW), stamp(NOW + Duration::DAY, 1, "phone-1"));
        // Never back for what it saw since.
        clock.saw([stamp(NOW, 0, "").tick], NOW);
        assert_eq!(clock.next(NOW), stamp(NOW + Duration::DAY, 2, "phone-1"));
    }

    #[test]
    fn a_clock_before_1970_starts_from_1970_and_one_at_the_end_of_9999_stops_there() {
        let clock = Stamper::new("phone-1".into());
        let before = utc_datetime!(1969-07-20 20:17);
        assert_eq!(clock.next(before), stamp(UtcDateTime::UNIX_EPOCH, 1, "phone-1"));
        assert_eq!(clock.next(before), stamp(UtcDateTime::UNIX_EPOCH, 2, "phone-1"));
        let clock = Stamper { last: AtomicU64::new(LAST - 1), device: "phone-1".into() };
        let last = stamp(utc_datetime!(9999-12-31 23:59:59.999), u16::MAX, "phone-1");
        assert_eq!((clock.next(UtcDateTime::MAX), clock.next(NOW)), (last.clone(), last.clone()));
        assert_eq!(read(&text(&last)), Some(last));
    }

    #[test]
    fn stamps_given_at_once_on_several_threads_are_all_different() {
        let clock = Stamper::new("phone-1".into());
        let mut given: Vec<Stamp> = thread::scope(|scope| {
            let threads: Vec<_> =
                (0..8).map(|_| scope.spawn(|| (0..1_000).map(|_| clock.next(NOW)).collect::<Vec<_>>())).collect();
            threads.into_iter().flat_map(|thread| thread.join().unwrap()).collect()
        });
        given.sort();
        given.dedup();
        assert_eq!(given.len(), 8_000);
    }

    #[test]
    fn the_name_of_a_value_says_the_action_it_is_of_and_its_own_name() {
        let action = |id: &str| Some(ActionId::new(id).unwrap());
        assert_eq!(key::split(key::TITLE), (None, key::TITLE));
        assert_eq!(key::split("actions/0/done"), (action("0"), key::DONE));
        let uuid = "6f1c2d3e-4a5b-4c6d-8e7f-0a1b2c3d4e5f";
        assert_eq!(key::split(&format!("actions/{uuid}/due")), (action(uuid), key::DUE));
        // What a newer app wrote of an action keeps its own name, slashes and all.
        assert_eq!(key::split("actions/0/later/one"), (action("0"), "later/one"));
        // Neither an action nor its value: the name is kept whole, as an unknown value of the meeting.
        for whole in
            ["agenda", "actions/", "actions/0", "actions/0/", "actions//done", "actions/../done", "actions/A/done"]
        {
            assert_eq!(key::split(whole), (None, whole), "{whole}");
        }
    }

    #[test]
    fn damaged_stamps_and_marks_are_refused_or_read_without_a_panic() {
        let good = [TEXT, "{\"at\":\"2026-12-02T10:00:00.000Z/0/a\",\"seen\":[\"2026-12-02T10:00:00.000Z/3/b\"]}"];
        each_damaged(&good.map(str::as_bytes), 5_000, |bytes| {
            if let Ok(read) = serde_json::from_slice::<Mark>(bytes) {
                let written = serde_json::to_vec(&read).unwrap();
                assert_eq!(serde_json::from_slice::<Mark>(&written).unwrap(), read);
            }
            if let Ok(read) = serde_json::from_slice::<Stamp>(bytes) {
                assert_eq!(serde_json::from_slice::<Stamp>(text(&read).as_bytes()).unwrap(), read);
            }
        });
    }
}
