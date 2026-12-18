use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::meeting::{Meeting, TranscriptLine, key};

mod answer;
mod fold;
mod index;
mod passages;
mod suggestions;
mod words;

pub use answer::{Answer, Answered, Answering, Part, Source};
pub(crate) use answer::{Closest, instructions, prompt, read};
#[cfg(test)]
pub(crate) use index::testing as indexes;
pub(crate) use index::{Building, Index, quantized};
pub(crate) use passages::{Passage, passages};
pub use suggestions::Suggestions;
pub(crate) use suggestions::{suggest, weight};
pub use words::Found;
pub(crate) use words::find;

// What a search reads of the meetings: their lines for a search of words, and for a question their passages and the
// vector of each, in a file beside each meeting that this device alone keeps (docs/adr/0023-recherche.md).

// Four words and more ask something, even without a question mark.
const QUESTION_WORDS: usize = 4;
// Folded, as a question opens.
const ASKING: &[&str] =
    &["qui", "que", "quoi", "quand", "ou", "comment", "pourquoi", "combien", "quel", "quelle", "quels", "quelles"];
// Past what anyone types or pastes into a search field.
const MOST_TEXT: usize = 1_000;
const MOST_SEARCH: usize = 64;

// A search of words is answered at once from the lines, a question through the engines: the same rule for every app.
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub(crate) enum Kind {
    Words,
    Question,
}

impl Kind {
    // A question ends with its mark, opens with a word that asks, or is long.
    pub(crate) fn of(text: &str) -> Self {
        let text = text.trim();
        let folded = fold::fold(text);
        let words = fold::words(&folded);
        let Some(first) = words.first() else { return Kind::Words };
        let asks =
            text.ends_with('?') || ASKING.contains(first) || first.starts_with("est-ce") || first.starts_with("qu'");
        if asks || words.len() >= QUESTION_WORDS { Kind::Question } else { Kind::Words }
    }
}

// The search an app asked, as the app names it: a short text without control characters, told back with what the core
// found, so that the app shows the last one only. Anything else is a fault of the app.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(try_from = "String")]
pub struct SearchId(String);

impl TryFrom<String> for SearchId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let sound = !text.is_empty() && text.chars().count() <= MOST_SEARCH && !text.chars().any(char::is_control);
        if sound { Ok(Self(text)) } else { Err("no search an app names") }
    }
}

// What the user typed: words, or a question.
#[derive(Clone, PartialEq, Deserialize)]
#[cfg_attr(test, derive(Debug))]
#[serde(try_from = "String")]
pub struct Searched(String);

impl TryFrom<String> for Searched {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text.chars().count() <= MOST_TEXT { Ok(Self(text)) } else { Err("longer than a search") }
    }
}

impl Searched {
    pub(crate) fn text(&self) -> &str {
        &self.0
    }
}

// A question the user waits for the answer to. No Debug: it holds what the user asked (product rule 1).
#[derive(Clone)]
pub(crate) struct Question {
    pub search: SearchId,
    pub text: String,
}

// The lines as the meeting shows them, retyped where retyped, each with what it says: a line that says nothing is left
// out.
pub(crate) fn shown(meeting: &Meeting) -> impl Iterator<Item = (&TranscriptLine, &str)> {
    meeting.transcript.iter().filter_map(|line| {
        let shown = meeting.edited.lines.get(&line.at_ms).map(String::as_str).or(line.text.as_deref());
        shown.map(str::trim).filter(|text| !text.is_empty()).map(|text| (line, text))
    })
}

// Of a hash, as the name of a file: 64 bits tell apart every version a meeting goes through.
const TAG_BYTES: usize = 8;

// What the search file of `meeting` is made from, as the name of the file: the engine that made its vectors, the rules
// of the file and of its passages, and the last change of its text.
pub(crate) fn tag(meeting: &Meeting, engine: &str) -> String {
    let mut hash = Hash(Sha256::new());
    hash.text(engine);
    hash.number(u64::from(index::VERSION));
    hash.number(u64::from(passages::VERSION));
    hash.lines(meeting);
    hash.name()
}

// The last change of the text of `meeting` alone: what the words offered are counted from.
pub(crate) fn text_tag(meeting: &Meeting) -> String {
    let mut hash = Hash(Sha256::new());
    hash.lines(meeting);
    hash.name()
}

// Fields of a fixed width, a text after its length: two fields never read as one, on every system.
struct Hash(Sha256);

impl Hash {
    fn number(&mut self, number: u64) {
        self.0.update(number.to_le_bytes());
    }

    fn text(&mut self, text: &str) {
        self.number(text.len() as u64);
        self.0.update(text.as_bytes());
    }

    // The last change of the lines of `meeting`, read from what is in memory, the lines left on the disk: whatever path
    // changed the text, the link's included, the name of before is no longer the one looked for.
    fn lines(&mut self, meeting: &Meeting) {
        // Written at each window heard, when the meeting is heard again, and by a merge that brings other lines. Its
        // stamp alone: what its writer had seen changes with a sync that changes no line.
        match meeting.marks.get(key::RECORDING).map(|mark| mark.at()) {
            Some(stamp) => {
                self.number(1);
                self.number(stamp.tick());
                self.text(stamp.device());
            }
            // A meeting of before T-131: nothing changed its lines since, or it would have a mark.
            None => self.number(0),
        }
        self.number(meeting.edited.lines.len() as u64);
        for (at_ms, text) in &meeting.edited.lines {
            self.number(*at_ms);
            self.text(text);
        }
    }

    // As the name of a file.
    fn name(self) -> String {
        self.0.finalize()[..TAG_BYTES].iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use time::macros::utc_datetime;

    use super::*;
    use crate::meeting::stamps::{mark, marks, stamp};
    use crate::meeting::testing::{line, meeting};
    use crate::meeting::{Edit, Here};

    fn recorded(count: u16, device: &str) -> Meeting {
        let at = stamp(utc_datetime!(2026-12-15 10:00), count, device);
        Meeting { marks: marks(&[(key::RECORDING, mark(at, &[]))]), ..meeting("recorded-1") }
    }

    #[test]
    fn words_are_searched_and_questions_asked() {
        for words in ["budget", "registre RGPD", "police de l’app", "  budget  ", "", "   "] {
            assert_eq!(Kind::of(words), Kind::Words, "{words}");
        }
        for question in [
            "Qu’a-t-on décidé pour la démo ?",
            "qu'a-t-on décidé",
            "Qui ?",
            "Où est Lucas",
            "est-ce prêt",
            "Décisions de la semaine",
            "  Combien  ",
        ] {
            assert_eq!(Kind::of(question), Kind::Question, "{question}");
        }
    }

    #[test]
    fn a_search_is_named_by_a_short_text_of_the_app() {
        let named = |text: &str| SearchId::try_from(text.to_owned()).is_ok();
        assert!(named("s-7") && named(&"s".repeat(MOST_SEARCH)));
        for unsound in ["", &"s".repeat(MOST_SEARCH + 1), "s-\n7", "s\u{7}"] {
            assert!(!named(unsound), "{unsound:?}");
        }
        assert!(Searched::try_from("é".repeat(MOST_TEXT)).is_ok());
        assert!(Searched::try_from("é".repeat(MOST_TEXT + 1)).is_err());
    }

    #[test]
    fn a_tag_names_a_file_the_same_way_on_every_system() {
        let tag = tag(&recorded(0, "phone-1"), "gateway-embed");
        assert_eq!(tag.len(), 2 * TAG_BYTES);
        assert!(tag.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
        // Pinned: a tag that changes makes every device index its meetings again.
        assert_eq!(super::tag(&meeting("recorded-1"), "gateway-embed"), "c6c714e2caf6db9d");
    }

    #[test]
    fn the_tag_follows_the_text_and_the_engine_and_nothing_else() {
        let before = recorded(0, "phone-1");
        let tag = |meeting: &Meeting| super::tag(meeting, "gateway-embed");
        let mut retyped = before.clone();
        retyped.edited.lines.insert(4_000, "Le budget reste à zéro.".into());
        for other in [recorded(1, "phone-1"), recorded(0, "computer-1"), meeting("recorded-1"), retyped.clone()] {
            assert_ne!(tag(&other), tag(&before));
        }
        assert_ne!(super::tag(&before, "other-embed"), tag(&before));
        let mut moved = retyped.clone();
        moved.edited.lines = [(4_001, "Le budget reste à zéro.".to_owned())].into();
        assert_ne!(tag(&moved), tag(&retyped));

        let mut renamed = before.clone();
        renamed.title = Some("Point budget".into());
        renamed.speakers = vec!["Clément".into()];
        renamed.duration_ms += 1;
        renamed.marks.wrote(key::TITLE, &stamp(utc_datetime!(2026-12-15 11:00), 0, "phone-1"));
        assert_eq!(tag(&renamed), tag(&before));
    }

    #[test]
    fn every_change_of_the_lines_changes_the_tag() {
        let now = utc_datetime!(2026-12-15 10:00);
        let here = |count| Here { now, stamp: stamp(now, count, "phone-1") };
        let mut meeting = Meeting { transcribed_ms: Some(0), ..meeting("recorded-1") };
        let mut held = Vec::new();
        let mut tags = vec![tag(&meeting, "e")];
        let mut changed = |meeting: &Meeting| tags.push(tag(meeting, "e"));
        assert!(meeting.heard(&mut held, vec![line(0, "Bonjour.")], 0, Some(30_000), &here(1)));
        changed(&meeting);
        assert!(meeting.heard(&mut held, vec![line(30_000, "Le budget.")], 30_000, None, &here(2)));
        changed(&meeting);
        assert!(Edit::RetypeLine { at_ms: 0, text: Some("Bonsoir.".into()) }.apply(&mut meeting, &here(3)));
        changed(&meeting);
        assert!(meeting.rehear(&here(4)));
        changed(&meeting);
        meeting.transcript = held;
        assert!(meeting.closed_on_its_lines(&here(5)));
        changed(&meeting);
        let mut distinct = tags.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), tags.len());
    }

    #[test]
    fn the_text_tag_follows_the_lines_alone() {
        let before = recorded(0, "phone-1");
        let mut retyped = before.clone();
        retyped.edited.lines.insert(4_000, "Le budget reste à zéro.".into());
        for other in [recorded(1, "phone-1"), meeting("recorded-1"), retyped] {
            assert_ne!(text_tag(&other), text_tag(&before));
        }
        let mut renamed = before.clone();
        renamed.title = Some("Point budget".into());
        renamed.duration_ms += 1;
        assert_eq!(text_tag(&renamed), text_tag(&before));
    }

    #[test]
    fn what_its_writer_had_seen_does_not_change_the_tag() {
        let at = stamp(utc_datetime!(2026-12-15 10:00), 0, "phone-1");
        let seen = stamp(utc_datetime!(2026-12-15 9:00), 0, "computer-1");
        let synced = Meeting { marks: marks(&[(key::RECORDING, mark(at, &[seen]))]), ..meeting("recorded-1") };
        assert_eq!(tag(&synced, "gateway-embed"), tag(&recorded(0, "phone-1"), "gateway-embed"));
    }
}
