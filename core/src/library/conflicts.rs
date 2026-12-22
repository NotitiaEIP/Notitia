// What the user is told of the conflicts noted on this device (docs/adr/0020-lien-entre-appareils.md, rule 38): for
// each, what changed and whose version was kept, named here once for every app, which only puts it in words.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::meeting::merge::Conflict;
use crate::meeting::{ActionId, MeetingId, key};

// What a conflict changed: a value of the meeting, a value of one of its actions with the action's text, absent when
// the minutes written again since no longer hold it, or another change, a newer app's, which this core cannot name.
#[derive(Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(tag = "of", rename_all = "camelCase")]
pub enum Subject {
    Title,
    Minutes,
    Transcript,
    Speakers,
    Edited,
    Pinned,
    Folder,
    Tags,
    Trashed,
    Done {
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Owner {
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Due {
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Other,
}

// Whose version a side is: this device, a linked device by the name its owner gave it, or one forgotten since, or never
// linked to this one, that synced with a device this one syncs with.
#[derive(Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum Side {
    Here,
    Linked { name: String },
    Another,
}

#[derive(Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(Debug))]
pub struct Sides {
    kept: Side,
    lost: Side,
}

// One line of the banner. Without sides when both versions were written under one device's name, a copy of an app's
// folder say: which side lost says nothing then. `shown` is every conflict it says, which the app sends back once the
// user has read them, so that one noted since stays unread (rule 34).
#[derive(Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(Debug))]
pub struct Line {
    subject: Subject,
    #[serde(flatten)]
    sides: Option<Sides>,
    shown: Vec<Conflict>,
}

#[derive(Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(Debug))]
pub struct MeetingLines {
    meeting: MeetingId,
    lines: Vec<Line>,
}

// The lines of each meeting with conflicts, in the order they were noted. `here` is this device as the marks name it;
// `name` gives the name of a linked device, `text` the text of an action. Two conflicts that read alike are one line,
// which shows both.
pub(crate) fn lines(
    noted: &BTreeMap<MeetingId, Vec<Conflict>>,
    here: &str,
    name: impl Fn(&str) -> Option<String>,
    text: impl Fn(&MeetingId, &ActionId) -> Option<String>,
) -> Vec<MeetingLines> {
    let side = |device: &str| match device {
        _ if device == here => Side::Here,
        _ => name(device).map_or(Side::Another, |name| Side::Linked { name }),
    };
    noted
        .iter()
        .filter(|(_, conflicts)| !conflicts.is_empty())
        .map(|(meeting, conflicts)| {
            let mut lines: Vec<Line> = Vec::new();
            for conflict in conflicts {
                let subject = subject(&conflict.what, |action| text(meeting, action));
                let sides = (conflict.kept != conflict.lost)
                    .then(|| Sides { kept: side(&conflict.kept), lost: side(&conflict.lost) });
                match lines.iter_mut().find(|line| line.subject == subject && line.sides == sides) {
                    Some(line) => line.shown.push(conflict.clone()),
                    None => lines.push(Line { subject, sides, shown: vec![conflict.clone()] }),
                }
            }
            MeetingLines { meeting: meeting.clone(), lines }
        })
        .collect()
}

fn subject(what: &str, text: impl FnOnce(&ActionId) -> Option<String>) -> Subject {
    match key::split(what) {
        (None, key::TITLE) => Subject::Title,
        (None, key::MINUTES) => Subject::Minutes,
        (None, key::RECORDING) => Subject::Transcript,
        (None, key::SPEAKERS) => Subject::Speakers,
        (None, edited) if Some(edited) == key::EDITED.strip_suffix('/') => Subject::Edited,
        (None, key::PINNED) => Subject::Pinned,
        (None, key::FOLDER) => Subject::Folder,
        (None, key::TAGS) => Subject::Tags,
        (None, key::TRASHED) => Subject::Trashed,
        (Some(action), key::DONE) => Subject::Done { text: text(&action) },
        (Some(action), key::OWNER) => Subject::Owner { text: text(&action) },
        (Some(action), key::DUE) => Subject::Due { text: text(&action) },
        _ => Subject::Other,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::meeting::testing::id;

    const ACTION: &str = "6f1c2d3e-4a5b-4c6d-8e7f-0a1b2c3d4e5f";

    fn lost(what: &str, kept: &str, lost: &str) -> Conflict {
        Conflict { what: what.into(), kept: kept.into(), lost: lost.into() }
    }

    // This phone, its computer linked by the name its owner gave it, and an action the minutes hold.
    fn told(conflicts: &[Conflict]) -> Vec<MeetingLines> {
        let noted = BTreeMap::from([(id("recorded-1"), conflicts.to_vec())]);
        let name = |device: &str| (device == "computer-1").then(|| "MacBook de Clément".to_owned());
        let text =
            |_: &MeetingId, action: &ActionId| (action.as_str() == ACTION).then(|| "Envoyer le devis".to_owned());
        lines(&noted, "phone-2", name, text)
    }

    fn subjects(whats: &[&str]) -> Vec<Subject> {
        let conflicts: Vec<Conflict> = whats.iter().map(|what| lost(what, "computer-1", "phone-2")).collect();
        told(&conflicts).remove(0).lines.into_iter().map(|line| line.subject).collect()
    }

    #[test]
    fn each_value_of_a_meeting_is_named() {
        assert_eq!(
            subjects(&[
                "title",
                "minutes",
                "recording",
                "speakers",
                "edited/summary",
                "pinned",
                "folder",
                "tags",
                "trashed"
            ]),
            [
                Subject::Title,
                Subject::Minutes,
                Subject::Transcript,
                Subject::Speakers,
                Subject::Edited,
                Subject::Pinned,
                Subject::Folder,
                Subject::Tags,
                Subject::Trashed
            ]
        );
    }

    #[test]
    fn every_value_the_user_retyped_is_one_subject() {
        assert_eq!(subjects(&["edited/summary", "edited/decisions", "edited/lines/1200"]), [Subject::Edited]);
    }

    #[test]
    fn a_value_of_an_action_is_named_with_the_text_of_the_action() {
        let text = || Some("Envoyer le devis".to_owned());
        let whats =
            [format!("actions/{ACTION}/done"), format!("actions/{ACTION}/owner"), format!("actions/{ACTION}/due")];
        assert_eq!(
            subjects(&whats.iter().map(String::as_str).collect::<Vec<_>>()),
            [Subject::Done { text: text() }, Subject::Owner { text: text() }, Subject::Due { text: text() }]
        );
    }

    #[test]
    fn an_action_the_minutes_no_longer_hold_is_named_without_its_text() {
        let gone = "0b1c2d3e-4a5b-4c6d-8e7f-0a1b2c3d4e5f";
        assert_eq!(subjects(&[&format!("actions/{gone}/done")]), [Subject::Done { text: None }]);
    }

    #[test]
    fn a_value_this_core_cannot_name_is_another_change() {
        assert_eq!(subjects(&["nickname"]), [Subject::Other], "a value of a newer app");
        assert_eq!(subjects(&[&format!("actions/{ACTION}/colour")]), [Subject::Other], "a value of an action");
        assert_eq!(subjects(&["actions/../done"]), [Subject::Other], "no action has this identifier");
    }

    #[test]
    fn each_side_is_this_device_a_linked_device_by_its_name_or_another() {
        let sides =
            |kept: &str, lost: &str| told(&[super::tests::lost("title", kept, lost)]).remove(0).lines[0].sides.clone();
        let linked = Side::Linked { name: "MacBook de Clément".into() };
        assert_eq!(sides("computer-1", "phone-2"), Some(Sides { kept: linked.clone(), lost: Side::Here }));
        assert_eq!(sides("phone-2", "tablet-9"), Some(Sides { kept: Side::Here, lost: Side::Another }));
        assert_eq!(sides("tablet-9", "computer-1"), Some(Sides { kept: Side::Another, lost: linked }));
    }

    #[test]
    fn two_versions_under_one_devices_name_say_no_side() {
        let lines = told(&[lost("title", "computer-1", "computer-1")]).remove(0).lines;
        assert_eq!(lines[0].sides, None);
    }

    #[test]
    fn two_conflicts_that_read_alike_are_one_line_that_shows_both() {
        let (first, second) = (lost("nickname", "computer-1", "phone-2"), lost("colour", "computer-1", "phone-2"));
        let third = lost("title", "computer-1", "phone-2");
        let lines = told(&[first.clone(), third.clone(), second.clone()]).remove(0).lines;
        assert_eq!(lines.len(), 2, "two others alike, then the title");
        assert_eq!(lines[0].shown, [first, second]);
        assert_eq!(lines[1].shown, [third]);
        let reversed = told(&[lost("title", "phone-2", "computer-1"), lost("title", "computer-1", "phone-2")]);
        assert_eq!(reversed[0].lines.len(), 2, "kept on each side in turn: not alike");
    }

    #[test]
    fn a_meeting_with_nothing_noted_has_no_lines() {
        let noted = BTreeMap::from([(id("recorded-1"), Vec::new())]);
        assert!(lines(&noted, "phone-2", |_| None, |_, _| None).is_empty());
    }

    #[test]
    fn the_lines_are_written_as_the_apps_read_them() {
        let done = format!("actions/{ACTION}/done");
        let told = told(&[lost("title", "phone-2", "computer-1"), lost(&done, "tablet-9", "phone-2")]);
        assert_eq!(
            serde_json::to_value(told).unwrap(),
            json!([{"meeting":"recorded-1","lines":[
                {"subject":{"of":"title"},"kept":{"is":"here"},"lost":{"is":"linked","name":"MacBook de Clément"},
                 "shown":[{"what":"title","kept":"phone-2","lost":"computer-1"}]},
                {"subject":{"of":"done","text":"Envoyer le devis"},"kept":{"is":"another"},"lost":{"is":"here"},
                 "shown":[{"what":done,"kept":"tablet-9","lost":"phone-2"}]}
            ]}])
        );
    }
}
