use std::ops::{Not, Range};

use serde::Serialize;

use super::fold::{fold, folded, words};
use super::{SearchId, shown};
use crate::meeting::{Meeting, MeetingId};

// A search of words: the lines that say every word, as the meetings show them, the words found cut out of each.

// The lines of a meeting a search shows: its count says how many more there are.
const MOST_LINES: usize = 20;

// Told whole as the event `found`, meeting by meeting in the order of the list. No Debug outside the tests: it holds the
// words of the meetings (product rule 1).
#[derive(Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(rename_all = "camelCase")]
pub struct Found {
    search: SearchId,
    // As the user typed them.
    words: String,
    // The lines found, in every meeting.
    count: usize,
    meetings: Vec<InMeeting>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(rename_all = "camelCase")]
struct InMeeting {
    meeting: MeetingId,
    count: usize,
    lines: Vec<Line>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(rename_all = "camelCase")]
struct Line {
    at_ms: u64,
    // As the line says it: the app names it, as it does in the meeting.
    #[serde(skip_serializing_if = "Option::is_none")]
    speaker: Option<String>,
    said: Vec<Piece>,
}

// Pieces rather than places in the text: Kotlin and TypeScript count in UTF-16, Swift in graphemes, and a piece is the
// same text for all three.
#[derive(Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
struct Piece {
    text: String,
    #[serde(skip_serializing_if = "Not::not")]
    hit: bool,
}

// In the order given, the meetings read one at a time and only when there is a word to look for.
pub(crate) fn find(search: SearchId, text: &str, meetings: impl IntoIterator<Item = Meeting>) -> Found {
    let text = text.trim();
    let folded = fold(text);
    let words: Vec<Vec<char>> = words(&folded).into_iter().map(|word| word.chars().collect()).collect();
    let mut found = Found { search, words: text.to_owned(), count: 0, meetings: Vec::new() };
    if words.is_empty() {
        return found;
    }
    // One for every line: a search reads every line of every meeting.
    let mut letters = Vec::new();
    for meeting in meetings {
        let mut lines = Vec::new();
        let mut count = 0;
        for (line, said) in shown(&meeting) {
            let Some(hits) = hits(said, &words, &mut letters) else { continue };
            count += 1;
            if lines.len() < MOST_LINES {
                lines.push(Line { at_ms: line.at_ms, speaker: line.speaker.clone(), said: pieces(said, &hits) });
            }
        }
        if count > 0 {
            found.count += count;
            found.meetings.push(InMeeting { meeting: meeting.id, count, lines });
        }
    }
    found
}

// Where the words are in `text`, in characters, the places that touch made one. None unless every word is there.
// `letters` is where the text is folded.
fn hits(text: &str, words: &[Vec<char>], letters: &mut Vec<char>) -> Option<Vec<Range<usize>>> {
    letters.clear();
    letters.extend(text.chars().map(folded));
    let mut places = Vec::new();
    for word in words {
        let before = places.len();
        occurrences(letters, word, &mut places);
        if places.len() == before {
            return None;
        }
    }
    places.sort_by_key(|place| place.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for place in places {
        match merged.last_mut() {
            Some(last) if place.start <= last.end => last.end = last.end.max(place.end),
            _ => merged.push(place),
        }
    }
    Some(merged)
}

// Each place `word` starts at, from the end of the one before.
fn occurrences(text: &[char], word: &[char], found: &mut Vec<Range<usize>>) {
    let Some(first) = word.first() else { return };
    let mut at = 0;
    while let Some(candidate) = text.get(at..at + word.len()) {
        // The first letter alone sets most places aside, and costs less than comparing the word.
        if candidate[0] == *first && candidate == word {
            found.push(at..at + word.len());
            at += word.len();
        } else {
            at += 1;
        }
    }
}

// The text in pieces, those of `hits` marked: put back together, they are the text.
fn pieces(text: &str, hits: &[Range<usize>]) -> Vec<Piece> {
    let letters: Vec<char> = text.chars().collect();
    let piece = |range: Range<usize>, hit: bool| Piece { text: letters[range].iter().collect(), hit };
    let mut pieces = Vec::new();
    let mut at = 0;
    for hit in hits {
        if hit.start > at {
            pieces.push(piece(at..hit.start, false));
        }
        pieces.push(piece(hit.clone(), true));
        at = hit.end;
    }
    if at < letters.len() {
        pieces.push(piece(at..letters.len(), false));
    }
    pieces
}

#[cfg(test)]
mod tests {
    use time::Duration;
    use time::macros::utc_datetime;

    use super::*;
    use crate::meeting::TranscriptLine;
    use crate::meeting::testing::{line, meeting};

    fn search() -> SearchId {
        SearchId::try_from("s-7".to_owned()).unwrap()
    }

    // The words of `text` found in it, as the user would see them marked.
    fn marked(text: &str, words: &str) -> Option<String> {
        let folded = fold(words);
        let words: Vec<Vec<char>> = super::words(&folded).into_iter().map(|word| word.chars().collect()).collect();
        let pieces = pieces(text, &hits(text, &words, &mut Vec::new())?);
        let shown = |piece: &Piece| if piece.hit { format!("[{}]", piece.text) } else { piece.text.clone() };
        Some(pieces.iter().map(shown).collect())
    }

    #[test]
    fn every_occurrence_is_marked_once() {
        assert_eq!(marked("Le budget des tests", "BUDGET").as_deref(), Some("Le [budget] des tests"));
        assert_eq!(marked("Le délai, délai court", "delai").as_deref(), Some("Le [délai], [délai] court"));
        assert_eq!(marked("Le budget", "budget le").as_deref(), Some("[Le] [budget]"));
        assert_eq!(marked("Le budget", "bud budget").as_deref(), Some("Le [budget]"));
        assert_eq!(marked("budgetbudget", "budget").as_deref(), Some("[budgetbudget]"));
        // Letters past ASCII on each side: the pieces are cut between characters, never inside one.
        assert_eq!(marked("Énergie : l’été 😀 à Noël", "l'ete noel").as_deref(), Some("Énergie : [l’été] 😀 à [Noël]"));
    }

    #[test]
    fn accents_and_every_word_count() {
        assert_eq!(
            marked("On garde le 15 novembre pour la démo.", "demo").as_deref(),
            Some("On garde le 15 novembre pour la [démo].")
        );
        assert!(marked("Le registre RGPD est prêt.", "registre rgpd").is_some());
        assert!(marked("La police de l’app change.", "police de l'app").is_some());
        assert_eq!(marked("Le budget de la démo.", "budget zéro"), None);
        assert_eq!(marked("Le budget.", "budgte"), None);
    }

    fn said(name: &str, minute: i64, lines: &[(u64, &str)]) -> Meeting {
        Meeting {
            started_at: utc_datetime!(2026-12-15 9:00) + Duration::minutes(minute),
            transcript: lines.iter().map(|(at_ms, text)| line(*at_ms, text)).collect(),
            ..meeting(name)
        }
    }

    #[test]
    fn the_lines_are_found_meeting_by_meeting_in_the_order_given() {
        let later = said("recorded-2", 30, &[(0, "Le budget du serveur."), (5_000, "Rien à voir.")]);
        let mut earlier = said("recorded-1", 0, &[(0, "Point BUDGET."), (1_000, "Le budget reste à zéro.")]);
        earlier.transcript[1].speaker = Some("2".into());
        let found = find(search(), "  budget ", [later, earlier]);
        assert_eq!((found.words.as_str(), found.count), ("budget", 3));
        let meetings: Vec<(&str, usize)> =
            found.meetings.iter().map(|meeting| (meeting.meeting.as_str(), meeting.count)).collect();
        assert_eq!(meetings, [("recorded-2", 1), ("recorded-1", 2)]);
        let line = &found.meetings[1].lines[1];
        assert_eq!((line.at_ms, line.speaker.as_deref()), (1_000, Some("2")));
        let json = serde_json::to_value(&found.meetings[1].lines[0]).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"atMs": 0, "said": [{"text": "Point "}, {"text": "BUDGET", "hit": true}, {"text": "."}]})
        );
    }

    #[test]
    fn the_text_is_the_one_shown_retyped_where_retyped() {
        let mut meeting = said("recorded-1", 0, &[(0, "On garde le budjet."), (1_000, "  "), (2_000, "Le budget.")]);
        meeting.edited.lines.insert(0, "On garde le budget.".into());
        meeting.edited.lines.insert(2_000, "La démo.".into());
        meeting.transcript.push(TranscriptLine { text: None, ..line(3_000, "") });
        let found = find(search(), "budget", [meeting]);
        let lines: Vec<u64> = found.meetings[0].lines.iter().map(|line| line.at_ms).collect();
        assert_eq!(lines, [0]);
    }

    #[test]
    fn a_meeting_shows_twenty_lines_and_counts_them_all() {
        let lines: Vec<(u64, &str)> = (0..25).map(|at| (at * 1_000, "Le budget.")).collect();
        let found = find(search(), "budget", [said("recorded-1", 0, &lines)]);
        assert_eq!((found.count, found.meetings[0].count, found.meetings[0].lines.len()), (25, 25, MOST_LINES));
    }

    #[test]
    fn nothing_typed_reads_no_meeting() {
        let found = find(search(), "   ", std::iter::from_fn(|| -> Option<Meeting> { panic!("a meeting was read") }));
        assert_eq!((found.count, found.meetings.len()), (0, 0));
        assert_eq!(
            serde_json::to_value(&found).unwrap(),
            serde_json::json!({"search": "s-7", "words": "", "count": 0, "meetings": []})
        );
    }
}
