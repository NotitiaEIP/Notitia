use serde::{Deserialize, Serialize};

use crate::meeting::merge::{Conflict, Merger};
use crate::meeting::register;
use crate::meeting::{Extra, KeepAudio, Marks, key};

// Raised when a change would make an older app misread a newer file, as for a meeting. A field that is only added
// does not raise it: an older app keeps what it does not know.
const VERSION: u32 = 1;

// What the user chose of the rules of the core, the same for every meeting. docs/adr/0016-reglages-du-coeur.md.
#[derive(Clone, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(rename_all = "camelCase")]
pub(super) struct Settings {
    #[serde(default)]
    pub keep_audio: KeepAudio,
    // When and where each choice was made, as for the values of a meeting: the link shares the choices (E10).
    #[serde(default, skip_serializing_if = "Marks::is_empty")]
    pub marks: Marks,
    // What a newer app keeps here and this one does not know: written back as it was.
    #[serde(flatten)]
    pub extra: Extra,
}

// What an app asks to change. A field left out stays as it is, so a setting added later needs no other request.
#[derive(Default, Deserialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub keep_audio: Option<KeepAudio>,
}

// The version is read before the settings it wraps: a newer file may give a field another meaning.
#[derive(Deserialize)]
struct Version {
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct File<T> {
    version: u32,
    #[serde(flatten)]
    settings: T,
}

// None for a file damaged or of another version: the choices of a launch with no file then hold.
pub(super) fn decode(bytes: &[u8]) -> Option<Settings> {
    let Version { version } = serde_json::from_slice(bytes).ok()?;
    if version != VERSION {
        return None;
    }
    let file: File<Settings> = serde_json::from_slice(bytes).ok()?;
    Some(file.settings)
}

pub(super) fn encode(settings: &Settings) -> Option<Vec<u8>> {
    serde_json::to_vec(&File { version: VERSION, settings }).ok()
}

// Two devices' settings as one: each choice a register, as a value of a meeting (ADR 0020).
#[cfg_attr(not(test), expect(dead_code, reason = "Library merges the settings it receives from T-132 on"))]
pub(super) fn merge(a: Settings, b: Settings) -> (Settings, Vec<Conflict>) {
    let mut merger = Merger::default();
    let (mut marks_a, mut marks_b) = (a.marks, b.marks);
    let keep_audio = merger.register(
        key::KEEP_AUDIO,
        register::Version { value: a.keep_audio, mark: marks_a.take(key::KEEP_AUDIO) },
        register::Version { value: b.keep_audio, mark: marks_b.take(key::KEEP_AUDIO) },
    );
    let (extra, mut marks) = merger.keyed("", (a.extra, marks_a), (b.extra, marks_b));
    marks.put(key::KEEP_AUDIO, keep_audio.mark);
    (Settings { keep_audio: keep_audio.value, marks, extra }, merger.conflicts())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use time::macros::utc_datetime;

    use super::*;
    use crate::meeting::stamps::{mark, marks, stamp};
    use crate::testing::each_damaged;

    // As the first app to keep a choice wrote it.
    const V1: &[u8] = include_bytes!("../../tests/fixtures/settings-v1.json");

    fn read(value: Value) -> Option<Settings> {
        decode(value.to_string().as_bytes())
    }

    #[test]
    fn the_witness_of_the_first_version_is_read_and_written_back_to_the_byte() {
        let read = decode(V1).unwrap();
        assert_eq!(encode(&read).unwrap(), V1);
        assert_eq!((read.keep_audio, read.extra), (KeepAudio::Week, Extra::new()));
    }

    #[test]
    fn what_a_newer_app_added_is_written_back_as_it_was() {
        let newer = json!({"version": 1, "keepAudio": "day", "reminderHour": {"hour": 9}});
        let read = read(newer.clone()).unwrap();
        assert_eq!(read.keep_audio, KeepAudio::Day);
        let written: Value = serde_json::from_slice(&encode(&read).unwrap()).unwrap();
        assert_eq!(written, newer);
    }

    #[test]
    fn the_version_is_written_first() {
        let written = encode(&Settings { keep_audio: KeepAudio::UntilHeard, ..Settings::default() }).unwrap();
        assert_eq!(written, br#"{"version":1,"keepAudio":"untilHeard"}"#);
    }

    // Added to version 1 without raising it, as for a meeting: a file written before T-131 has none.
    #[test]
    fn the_marks_of_the_choices_are_written_after_them_and_read_back() {
        let at = mark(stamp(utc_datetime!(2026-12-02 10:00), 0, "phone-1"), &[]);
        let marked =
            Settings { keep_audio: KeepAudio::Day, marks: marks(&[(key::KEEP_AUDIO, at)]), extra: Extra::new() };
        let written = encode(&marked).unwrap();
        let text =
            r#"{"version":1,"keepAudio":"day","marks":{"keepAudio":{"at":"2026-12-02T10:00:00.000Z/0/phone-1"}}}"#;
        assert_eq!(written, text.as_bytes());
        assert_eq!(decode(&written), Some(marked));
    }

    #[test]
    fn two_devices_settings_merge_choice_by_choice() {
        let at = |minute: u8, device| stamp(utc_datetime!(2026-12-02 10:00).replace_minute(minute).unwrap(), 0, device);
        let chosen = |keep_audio, stamp, newer: Option<Value>| {
            let mut extra = Extra::new();
            if let Some(newer) = newer {
                extra.insert("reminderHour".into(), newer);
            }
            Settings { keep_audio, marks: marks(&[(key::KEEP_AUDIO, mark(stamp, &[]))]), extra }
        };
        let phone = chosen(KeepAudio::Day, at(5, "phone-1"), Some(json!(9)));
        let computer = chosen(KeepAudio::Week, at(6, "computer-1"), None);
        let (both, conflicts) = merge(phone.clone(), computer.clone());
        assert_eq!(merge(computer, phone).0, both);
        assert_eq!((both.keep_audio, both.extra.get("reminderHour")), (KeepAudio::Week, Some(&json!(9))));
        let conflict = Conflict { what: key::KEEP_AUDIO.into(), kept: "computer-1".into(), lost: "phone-1".into() };
        assert_eq!(conflicts, [conflict]);
        assert_eq!(merge(both.clone(), both.clone()), (both, Vec::new()));
    }

    #[test]
    fn settings_never_chosen_lose_to_a_choice_without_a_conflict() {
        let chosen = Settings {
            keep_audio: KeepAudio::Day,
            marks: marks(&[(key::KEEP_AUDIO, mark(stamp(utc_datetime!(2026-12-02 10:00), 0, "phone-1"), &[]))]),
            extra: Extra::new(),
        };
        assert_eq!(merge(Settings::default(), chosen.clone()), (chosen, Vec::new()));
    }

    #[test]
    fn a_file_without_a_choice_keeps_the_audio_a_month() {
        assert_eq!(read(json!({"version": 1})).unwrap().keep_audio, KeepAudio::Month);
    }

    #[test]
    fn a_file_damaged_or_of_another_version_is_not_read() {
        for unread in [
            json!({"version": 2, "keepAudio": "day"}),
            json!({"version": 0, "keepAudio": "day"}),
            json!({"keepAudio": "day"}),
            json!({"version": 1, "keepAudio": "fortnight"}),
            json!({"version": 1, "keepAudio": null}),
            json!({"version": "1", "keepAudio": "day"}),
            json!(["version", 1]),
        ] {
            assert_eq!(read(unread.clone()), None, "{unread}");
        }
        for bytes in [&b""[..], b"{\"version\":1,", b"\xff\xfe"] {
            assert_eq!(decode(bytes), None);
        }
    }

    #[test]
    fn damaged_settings_are_refused_or_read_without_a_panic() {
        each_damaged(&[V1], 5_000, |bytes| {
            if let Some(read) = decode(bytes) {
                assert!(encode(&read).is_some_and(|written| decode(&written) == Some(read)));
            }
        });
    }
}
