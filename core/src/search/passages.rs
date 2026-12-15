use serde::{Deserialize, Serialize};

use crate::meeting::Meeting;

// Raised when the rule below changes: the meetings are then indexed again.
pub(crate) const VERSION: u32 = 1;

// About a paragraph: enough for a passage to answer a question, few enough for its vector to say one thing.
const WORDS: usize = 80;

// Lines said in a row by one speaker, as the meeting shows them, from where the first was said.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(rename_all = "camelCase")]
pub(crate) struct Passage {
    pub at_ms: u64,
    // As the line says it, the app naming it: a name changed does not index the meeting again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    pub text: String,
}

// What the user reads, retyped where retyped; a line that says nothing is left out. A line is never cut, so a passage
// starts where a line was said: one longer than WORDS is a passage of its own.
pub(crate) fn passages(meeting: &Meeting) -> Vec<Passage> {
    let mut passages: Vec<Passage> = Vec::new();
    let mut words = 0;
    for line in &meeting.transcript {
        let shown = meeting.edited.lines.get(&line.at_ms).map(String::as_str).or(line.text.as_deref());
        let Some(text) = shown.map(str::trim).filter(|text| !text.is_empty()) else { continue };
        let count = text.split_whitespace().count();
        match passages.last_mut() {
            Some(last) if last.speaker == line.speaker && words + count <= WORDS => {
                last.text.push(' ');
                last.text.push_str(text);
                words += count;
            }
            _ => {
                passages.push(Passage { at_ms: line.at_ms, speaker: line.speaker.clone(), text: text.to_owned() });
                words = count;
            }
        }
    }
    passages
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::TranscriptLine;
    use crate::meeting::testing::{line, meeting};

    fn said(lines: Vec<TranscriptLine>) -> Meeting {
        Meeting { transcript: lines, ..meeting("recorded-1") }
    }

    fn by(speaker: &str, at_ms: u64, text: &str) -> TranscriptLine {
        TranscriptLine { speaker: Some(speaker.into()), ..line(at_ms, text) }
    }

    fn words(count: usize) -> String {
        vec!["mot"; count].join(" ")
    }

    #[test]
    fn lines_said_in_a_row_make_a_passage_from_the_first() {
        let meeting = said(vec![line(4_000, "On garde le 15 novembre."), line(9_000, " Pour la démo. ")]);
        let passage = Passage { at_ms: 4_000, speaker: None, text: "On garde le 15 novembre. Pour la démo.".into() };
        assert_eq!(passages(&meeting), [passage]);
    }

    #[test]
    fn a_passage_holds_about_eighty_words_and_never_cuts_a_line() {
        let meeting = said(vec![line(0, &words(50)), line(1_000, &words(30)), line(2_000, &words(1))]);
        let found = passages(&meeting);
        assert_eq!(found.iter().map(|passage| passage.at_ms).collect::<Vec<_>>(), [0, 2_000]);
        assert_eq!(found[0].text.split_whitespace().count(), WORDS);

        let long = said(vec![line(0, &words(3)), line(1_000, &words(200)), line(2_000, &words(3))]);
        let found = passages(&long);
        assert_eq!(found.iter().map(|passage| passage.at_ms).collect::<Vec<_>>(), [0, 1_000, 2_000]);
        assert_eq!(found[1].text, words(200));
    }

    #[test]
    fn a_passage_never_holds_two_speakers() {
        let meeting = said(vec![
            by("1", 0, "Je prépare la démo."),
            by("2", 1_000, "D’accord."),
            by("2", 2_000, "Et moi le budget."),
        ]);
        let found = passages(&meeting);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].speaker.as_deref(), found[0].text.as_str()), (Some("1"), "Je prépare la démo."));
        assert_eq!((found[1].at_ms, found[1].speaker.as_deref()), (1_000, Some("2")));
        assert_eq!(found[1].text, "D’accord. Et moi le budget.");
        let unknown = said(vec![line(0, "Bonjour."), by("1", 1_000, "Bonjour.")]);
        assert_eq!(passages(&unknown).len(), 2, "a line not told apart is not said by the next speaker");
    }

    #[test]
    fn the_text_is_the_one_shown_retyped_where_retyped() {
        let mut meeting = said(vec![line(0, "On garde le budjet."), line(1_000, "Pour le domaine.")]);
        meeting.edited.lines.insert(0, "On garde le budget.".into());
        // Retyped over another meeting's line, or a line since gone: nothing to show.
        meeting.edited.lines.insert(7_000, "Une ligne qui n’est plus.".into());
        assert_eq!(passages(&meeting)[0].text, "On garde le budget. Pour le domaine.");
    }

    #[test]
    fn a_line_that_says_nothing_is_left_out_unless_retyped() {
        let unheard = TranscriptLine { text: None, ..line(1_000, "") };
        let mut meeting = said(vec![line(0, "  "), unheard, line(2_000, "Bonjour.")]);
        assert_eq!(passages(&meeting).iter().map(|passage| passage.at_ms).collect::<Vec<_>>(), [2_000]);
        meeting.edited.lines.insert(1_000, "Ce que le moteur n’a pas entendu.".into());
        meeting.edited.lines.insert(2_000, " ".into());
        let found = passages(&meeting);
        assert_eq!(
            (found.len(), found[0].at_ms, found[0].text.as_str()),
            (1, 1_000, "Ce que le moteur n’a pas entendu.")
        );
        assert!(passages(&said(Vec::new())).is_empty());
    }
}
