mod change;
mod id;
pub(crate) mod merge;
mod retention;
mod stamp;
mod trace;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use time::{Date, UtcDateTime};

pub(crate) use change::Here;
pub use change::{ActionDraft, Change, Edit, MinutesDraft};
pub use id::{ActionId, InvalidId, MeetingId};
pub use retention::KeepAudio;
pub(crate) use retention::{Due, Erase, aged, erase, erase_now};
pub use stamp::Marks;
#[cfg(test)]
pub(crate) use stamp::testing as stamps;
pub(crate) use stamp::{Stamp, Stamper, key, register};
pub(crate) use trace::Trace;

// What a newer app wrote and this one does not know: kept, so rewriting a file loses nothing of it.
pub type Extra = serde_json::Map<String, serde_json::Value>;

// A day on the calendar, the same in every time zone: an action is due on the 14th wherever the phone is.
// Written by hand: the module that time generates refuses a null inside the minutes, where serde reads twice.
pub(crate) mod civil_date {
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};
    use time::Date;
    use time::format_description::BorrowedFormatItem;
    use time::macros::format_description;

    pub(crate) const FORMAT: &[BorrowedFormatItem<'_>] = format_description!("[year]-[month]-[day]");

    pub fn serialize<S: Serializer>(date: &Option<Date>, serializer: S) -> Result<S::Ok, S::Error> {
        match date {
            Some(date) => required::serialize(date, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Date>, D::Error> {
        let text = Option::<String>::deserialize(deserializer)?;
        text.map(|text| Date::parse(&text, FORMAT)).transpose().map_err(D::Error::custom)
    }

    // A day that must be there, as the day the app gives with a question: a missing one is a refusal, never today.
    pub(crate) mod required {
        use serde::de::Error as _;
        use serde::ser::Error as _;
        use serde::{Deserialize, Deserializer, Serializer};
        use time::Date;

        pub fn serialize<S: Serializer>(date: &Date, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_str(&date.format(super::FORMAT).map_err(S::Error::custom)?)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Date, D::Error> {
            Date::parse(&String::deserialize(deserializer)?, super::FORMAT).map_err(D::Error::custom)
        }
    }
}

// Always written in UTC, whatever offset it was read with: every app then writes the same text for an instant.
pub(crate) mod instant {
    use serde::ser::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};
    use time::format_description::well_known::Rfc3339;
    use time::{OffsetDateTime, UtcDateTime};

    pub fn serialize<S: Serializer>(instant: &UtcDateTime, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&instant.format(&Rfc3339).map_err(S::Error::custom)?)
    }

    // Brought to UTC here: UtcDateTime::parse panics on an instant that leaves the years of time once in UTC. Only
    // the years RFC 3339 writes, 0 to 9999, are kept, so what is read can always be written back.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<UtcDateTime, D::Error> {
        parse(&String::deserialize(deserializer)?)
    }

    pub(super) fn parse<E: serde::de::Error>(text: &str) -> Result<UtcDateTime, E> {
        let read = OffsetDateTime::parse(text, &Rfc3339).map_err(E::custom)?;
        let utc = read.checked_to_utc().filter(|utc| (0..=9999).contains(&utc.year()));
        utc.ok_or_else(|| E::custom("the instant cannot be written in RFC 3339"))
    }

    // An instant that may not have come yet, read and written as the others.
    pub(crate) mod option {
        use serde::{Deserialize, Deserializer, Serializer};
        use time::UtcDateTime;

        pub fn serialize<S: Serializer>(instant: &Option<UtcDateTime>, serializer: S) -> Result<S::Ok, S::Error> {
            match instant {
                Some(instant) => super::serialize(instant, serializer),
                None => serializer.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<UtcDateTime>, D::Error> {
            Option::<String>::deserialize(deserializer)?.map(|text| super::parse(&text)).transpose()
        }
    }
}

/// A meeting as the core keeps it, and as version 2 of the `.notitia` format writes it: a field that is absent
/// and a field that is null mean the same.
///
/// Product rule 1, held by the compiler: outside the tests a meeting has no `Debug`, so no log can print one.
///
/// ```
/// fn exists<T>() {}
/// exists::<notitia::meeting::Meeting>();
/// ```
///
/// ```compile_fail
/// fn printable<T: std::fmt::Debug>() {}
/// printable::<notitia::meeting::Meeting>();
/// ```
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(rename_all = "camelCase")]
pub struct Meeting {
    pub id: MeetingId,
    #[serde(with = "instant")]
    pub started_at: UtcDateTime,
    // Ahead of UTC where it was recorded, given by the app: its day on the calendar is then the same on every
    // device. None for a meeting recorded before the core held the recordings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_minutes: Option<i16>,
    // The audio actually heard, pauses left out.
    pub duration_ms: u64,
    // How far the core has heard the audio: the edge of the last window it transcribed, from which it resumes. None
    // once the transcript is whole, as for every meeting from before the core heard them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcribed_ms: Option<u64>,
    // When its audio was erased, past the days the user keeps it (product rule 5): its lines and minutes stay. None
    // while the audio is kept, and for a meeting that never had one.
    #[serde(default, with = "instant::option", skip_serializing_if = "Option::is_none")]
    pub audio_erased_at: Option<UtcDateTime>,
    // When and where it last changed, by the hour of that device: what an app shows, and how it knows the meeting
    // changed. Two devices are reconciled from the marks.
    #[serde(with = "instant")]
    pub modified_at: UtcDateTime,
    pub device: String,
    // The device that recorded it, which alone hears it, writes its minutes and marks its audio erased. Set once and
    // never changed, so it has no mark. None only for a meeting from before the link, which the device that holds it
    // claims (`claimed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_on: Option<String>,
    // When and where each value was last written, and what its writer had seen of it (E10).
    #[serde(default, skip_serializing_if = "Marks::is_empty")]
    pub marks: Marks,
    // None until the user names the meeting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    // Named by the user, meeting by meeting: no voiceprint links them across meetings (product rule 4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speakers: Vec<String>,
    // What the user retyped over what the core wrote, shown in its place: taken away, the core's text is back.
    #[serde(default, skip_serializing_if = "Edited::is_empty")]
    pub edited: Edited,
    pub minutes: MinutesState,
    // Last, as the longest: whoever reads a file by eye finds the rest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transcript: Vec<TranscriptLine>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Meeting {
    // Whether `device` recorded it: the only rule that decides who hears a meeting, writes its minutes, or marks its
    // audio erased. A meeting with no recorder, a sample say, is nobody's.
    pub(crate) fn recorded_by(&self, device: &str) -> bool {
        self.recorded_on.as_deref() == Some(device)
    }

    // A meeting from before the link is held by the device that recorded it: no other copy of it can exist, as a
    // meeting only reaches another device through the link, which sends the recorder's name with it.
    pub(crate) fn claimed(&mut self, device: &str) {
        self.recorded_on.get_or_insert_with(|| device.to_owned());
    }

    // The text an app receives, written here so that no app writes it on its own. None only for a date outside the
    // years 0 to 9999, which neither a file nor a change can bring in.
    pub fn json(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }
}

// Laid over the minutes and the lines, never written into them: the minutes are the writer's, the lines the recorder's,
// and each can be written again. Each value is marked under `edited/` (ADR 0020, rule 39).
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub struct Edited {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decisions: Option<Vec<String>>,
    // By the place of the line in the audio, in milliseconds.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lines: BTreeMap<u64, String>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Edited {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum MinutesState {
    // Owed: written as soon as a writer is there, now or once a model comes.
    Writing,
    Written { minutes: Minutes },
    Failed,
    // Left by an app older than the core's writer, that had none: never written by the core, asked again by `rewrite`.
    Unavailable,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub struct Minutes {
    pub summary: String,
    pub decisions: Vec<String>,
    pub actions: Vec<Action>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
pub struct Action {
    pub id: ActionId,
    pub text: String,
    // A first name, as said in the meeting: None when nobody was named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, with = "civil_date", skip_serializing_if = "Option::is_none")]
    pub due: Option<Date>,
    pub done: bool,
    // Asked by the user: a notification the day before the action is due.
    #[serde(default)]
    pub reminder: bool,
    // None when the minutes cannot point to the sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ActionSource>,
    #[serde(default, skip_serializing_if = "Marks::is_empty")]
    pub marks: Marks,
    #[serde(flatten)]
    pub extra: Extra,
}

// The sentence as transcribed, never as the model rewrote it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(rename_all = "camelCase")]
pub struct ActionSource {
    pub quote: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    pub at_ms: u64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(rename_all = "camelCase")]
pub struct TranscriptLine {
    pub at_ms: u64,
    // None for a passage the engine could not transcribe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    // None until the voices are told apart (E2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl TranscriptLine {
    // What was said, if anything: a passage the engine could not transcribe, or blank, says nothing.
    pub fn said(&self) -> Option<&str> {
        self.text.as_deref().map(str::trim).filter(|text| !text.is_empty())
    }
}

// The meetings the tests start from, made up.
#[cfg(test)]
pub(crate) mod testing {
    use time::macros::utc_datetime;

    use super::*;

    pub fn id(text: &str) -> MeetingId {
        MeetingId::new(text).unwrap()
    }

    pub fn meeting(text: &str) -> Meeting {
        Meeting {
            id: id(text),
            started_at: utc_datetime!(2026-11-10 9:30),
            offset_minutes: None,
            duration_ms: 30 * 60_000,
            transcribed_ms: None,
            audio_erased_at: None,
            modified_at: utc_datetime!(2026-11-10 10:00),
            device: "phone-1".into(),
            recorded_on: None,
            marks: Marks::default(),
            title: None,
            speakers: Vec::new(),
            edited: Edited::default(),
            minutes: written(&["Préparer la démo"]),
            transcript: Vec::new(),
            extra: Extra::new(),
        }
    }

    pub fn written(actions: &[&str]) -> MinutesState {
        let action = |(rank, text): (usize, &&str)| Action {
            id: ActionId::of_rank(rank),
            text: (*text).into(),
            owner: None,
            due: None,
            done: false,
            reminder: false,
            source: None,
            marks: Marks::default(),
            extra: Extra::new(),
        };
        MinutesState::Written {
            minutes: Minutes {
                summary: String::new(),
                decisions: Vec::new(),
                actions: actions.iter().enumerate().map(action).collect(),
                extra: Extra::new(),
            },
        }
    }

    // With a line, as a meeting that was transcribed.
    pub fn heard(text: &str) -> Meeting {
        Meeting { transcript: vec![line(0, "Bonjour à tous.")], ..meeting(text) }
    }

    pub fn line(at_ms: u64, text: &str) -> TranscriptLine {
        TranscriptLine { at_ms, text: Some(text.into()), speaker: None, extra: Extra::new() }
    }
}
