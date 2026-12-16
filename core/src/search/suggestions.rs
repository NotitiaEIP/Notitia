use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use serde::Serialize;
use time::Duration;

use super::fold::folded;
use super::shown;
use crate::meeting::Meeting;

// The words an app offers to search for: those the user says most in the user's own meetings, the ones that come back
// from one meeting to the next and the recent ones first (docs/adr/0023-recherche.md, decisions 28 to 33).

// What a phone shows above its search field.
const MOST_WORDS: usize = 8;
// A meeting a month old counts half, two months old a quarter.
const HALF_LIFE: Duration = Duration::days(30);
// A repetition past the ninth adds nothing: a word said in two meetings (2) passes a word said any number of times in
// a single one (1 + log10 9 < 2).
const MOST_COUNTED: u32 = 9;
// Said once, a word is no landmark.
const LEAST_SAID: u32 = 2;
// From this many meetings, a word said in more than three quarters of them sorts nothing out: the project's name, which
// no list of common words knows.
const EVERYWHERE_FROM: usize = 8;
// Shorter, a word is mostly one of grammar, unless it is written in capitals: RGPD, CHU, IA.
const SHORTEST: usize = 4;
const SHORTEST_ACRONYM: usize = 2;
// The plural joins the singular from this length on: "tests" is "test", "plus" stays "plus".
const PLURAL_FROM: usize = 5;
// Folded, cut off the head of a word: "l'app" counts as "app".
const ELISIONS: [&str; 12] = ["jusqu'", "lorsqu'", "puisqu'", "qu'", "l'", "d'", "j'", "m'", "n'", "s'", "t'", "c'"];

// Folded, the words of spoken French that every meeting says, of SHORTEST letters and more, the shorter ones being left
// out already: but « OK », which its capitals would keep.
static COMMON: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| include_str!("common_words.txt").split_whitespace().collect());

// Told whole as the event `suggestions`, the best first. No Debug outside the tests: it holds the words of the
// meetings (product rule 1).
#[derive(Clone, Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct Suggestions {
    words: Vec<String>,
}

// What the meetings read so far say of a word, folded and in the singular.
#[derive(Default)]
struct Word {
    score: f64,
    // Every time it is said, in every meeting.
    said: u32,
    meetings: usize,
    // In the meeting being read.
    here: u32,
    // Each way it is written, with how often.
    spellings: Vec<(Box<str>, u32)>,
}

// How much a meeting counts, by its age. One dated ahead of the clock counts as one of today.
pub(crate) fn weight(age: Duration) -> f64 {
    0.5_f64.powf(age.max(Duration::ZERO) / HALF_LIFE)
}

// The meetings with their weight, read one at a time, in an order that stays the same from one call to the next.
pub(crate) fn suggest(meetings: impl IntoIterator<Item = (Meeting, f64)>) -> Suggestions {
    let mut known: HashMap<Box<str>, usize> = HashMap::new();
    let mut words: Vec<Word> = Vec::new();
    // The words the meeting being read says.
    let mut said_here: Vec<usize> = Vec::new();
    // The meetings that say a word.
    let mut counted = 0;
    let mut key = String::new();
    for (meeting, weight) in meetings {
        for (_, text) in shown(&meeting) {
            terms(text, &mut key, |key, spelling| {
                // Looked up before it is kept: a key is made only for a word not met yet.
                let at = match known.get(key) {
                    Some(at) => *at,
                    None => {
                        known.insert(key.into(), words.len());
                        words.push(Word::default());
                        words.len() - 1
                    }
                };
                let Some(word) = words.get_mut(at) else { return };
                if word.here == 0 {
                    said_here.push(at);
                }
                word.here += 1;
                match word.spellings.iter_mut().find(|(written, _)| **written == *spelling) {
                    Some((_, count)) => *count += 1,
                    None => word.spellings.push((spelling.into(), 1)),
                }
            });
        }
        counted += usize::from(!said_here.is_empty());
        for at in said_here.drain(..) {
            let Some(word) = words.get_mut(at) else { continue };
            word.score += weight * (1.0 + f64::from(word.here.min(MOST_COUNTED)).log10());
            word.said += word.here;
            word.meetings += 1;
            word.here = 0;
        }
    }
    let everywhere = |word: &Word| counted >= EVERYWHERE_FROM && word.meetings * 4 > counted * 3;
    let mut kept: Vec<(&str, &Word)> = known
        .iter()
        .filter_map(|(key, at)| Some((key.as_ref(), words.get(*at)?)))
        .filter(|(_, word)| word.said >= LEAST_SAID && !everywhere(word))
        .collect();
    kept.sort_by(|(key, word), (other_key, other)| {
        other.score.total_cmp(&word.score).then(other.said.cmp(&word.said)).then(key.cmp(other_key))
    });
    Suggestions { words: kept.into_iter().take(MOST_WORDS).filter_map(|(_, word)| spelling(word)).collect() }
}

// Each word of `text` worth counting, with its key, folded and in the singular, then the way it is written. `key` is
// where a word is folded.
fn terms(text: &str, key: &mut String, mut found: impl FnMut(&str, &str)) {
    let joins = |at: usize| text.get(at..).and_then(|rest| rest.chars().next()).is_some_and(char::is_alphanumeric);
    let mut letters = text.char_indices().peekable();
    while let Some((from, letter)) = letters.next() {
        if !letter.is_alphanumeric() {
            continue;
        }
        // A hyphen cuts: « est-ce », « a-t-on » or « peut-être » would pass for words otherwise. An apostrophe between
        // two letters keeps the word whole, « aujourd'hui ».
        let mut end = from + letter.len_utf8();
        while let Some(&(at, next)) = letters.peek() {
            let inner = next.is_alphanumeric() || (matches!(next, '\'' | '’') && joins(at + next.len_utf8()));
            if !inner {
                break;
            }
            end = at + next.len_utf8();
            letters.next();
        }
        if let Some(word) = text.get(from..end) {
            term(word, key, &mut found);
        }
    }
}

// A word as `terms` cut it, told to `found` if it is worth counting.
fn term(word: &str, key: &mut String, found: &mut impl FnMut(&str, &str)) {
    let length = word.chars().count();
    // Half the words of spoken French, set aside before they are folded: an elision only makes a word shorter.
    if length < SHORTEST && !word.chars().all(char::is_uppercase) {
        return;
    }
    key.clear();
    key.extend(word.chars().map(folded));
    // ASCII once folded: as many bytes in the key as characters in the word.
    let elided = ELISIONS.iter().find(|elision| key.starts_with(*elision)).map_or(0, |elision| elision.len());
    key.replace_range(..elided, "");
    let Some(word) = word.char_indices().nth(elided).and_then(|(from, _)| word.get(from..)) else { return };
    let length = length - elided;
    let acronym = length >= SHORTEST_ACRONYM && word.chars().all(char::is_uppercase);
    let short = length < SHORTEST && !acronym;
    if short || word.chars().any(char::is_numeric) || COMMON.contains(key.as_str()) {
        return;
    }
    if length >= PLURAL_FROM && (key.ends_with('s') || key.ends_with('x')) {
        key.pop();
        if COMMON.contains(key.as_str()) {
            return;
        }
    }
    found(key, word);
}

// The spelling the user reads: the shortest said, the singular, which a search finds in the plural too; then the most
// said, the one with the fewest capitals, the first in the order of the bytes.
fn spelling(word: &Word) -> Option<String> {
    let capitals = |written: &str| written.chars().filter(|letter| letter.is_uppercase()).count();
    let rank = |(written, count): &(Box<str>, u32)| (written.chars().count(), Reverse(*count), capitals(written));
    let best = word.spellings.iter().min_by(|one, other| rank(one).cmp(&rank(other)).then(one.0.cmp(&other.0)));
    best.map(|(written, _)| written.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::testing::{line, meeting};
    use crate::search::fold::fold;

    // Each word worth counting, as its key then as it is written.
    fn terms_of(text: &str) -> Vec<(String, String)> {
        let mut found = Vec::new();
        terms(text, &mut String::new(), |key, spelling| found.push((key.into(), spelling.into())));
        found
    }

    fn saying(name: &str, lines: &[&str]) -> Meeting {
        let lines = lines.iter().enumerate().map(|(at, text)| line(at as u64 * 1_000, text));
        Meeting { transcript: lines.collect(), ..meeting(name) }
    }

    // Each meeting counting as one of today.
    fn words(meetings: &[Meeting]) -> Vec<String> {
        suggest(meetings.iter().cloned().map(|meeting| (meeting, 1.0))).words
    }

    fn repeated(word: &str, times: usize) -> String {
        vec![word; times].join(" ")
    }

    #[test]
    fn words_are_cut_as_they_read() {
        let found = terms_of("Le budget, l’app et l'API ; aujourd’hui : e-mail, RGPD (CHU) 15 v2 IA. Tests test");
        let found: Vec<(&str, &str)> = found.iter().map(|(key, spelling)| (key.as_str(), spelling.as_str())).collect();
        assert_eq!(
            found,
            [
                ("budget", "budget"),
                ("api", "API"),
                ("mail", "mail"),
                ("rgpd", "RGPD"),
                ("chu", "CHU"),
                ("ia", "IA"),
                ("test", "Tests"),
                ("test", "test"),
            ]
        );
    }

    #[test]
    fn the_words_of_spoken_french_are_no_suggestion() {
        let spoken = "Qu'est-ce qu'on fait ? A-t-on décidé ? Peut-être, c'est-à-dire… D'accord, euh, voilà, parce que. OK, les choses.";
        assert_eq!(terms_of(spoken), []);
    }

    #[test]
    fn the_common_words_are_folded_whole_words_written_once() {
        let mut seen = HashSet::new();
        for word in include_str!("common_words.txt").split_whitespace() {
            assert_eq!(fold(word), word, "{word}");
            assert!(seen.insert(word), "{word} twice");
            let letters: Vec<char> = word.chars().collect();
            let inner = |at: usize, letter: &char| {
                letter.is_alphanumeric() || (*letter == '\'' && at > 0 && at + 1 < letters.len())
            };
            assert!(letters.iter().enumerate().all(|(at, letter)| inner(at, letter)), "{word}");
            assert!(!ELISIONS.iter().any(|elision| word.starts_with(elision)), "{word} is cut before it is looked for");
        }
    }

    #[test]
    fn in_one_meeting_the_count_decides() {
        let said = format!("{} {}", repeated("budget", 5), repeated("version", 2));
        assert_eq!(words(&[saying("recorded-1", &[&said])]), ["budget", "version"]);
        let said = format!("{} {}", repeated("version", 12), repeated("budget", 30));
        assert_eq!(words(&[saying("recorded-1", &[&said])]), ["budget", "version"], "past the ninth, the count still");
    }

    #[test]
    fn a_word_that_comes_back_passes_a_word_repeated() {
        let once = saying("recorded-1", &[&format!("maquette {}", repeated("serveur", 20))]);
        assert_eq!(words(&[once, saying("recorded-2", &["La maquette."])]), ["maquette", "serveur"]);
    }

    #[test]
    fn a_recent_meeting_counts_more() {
        assert!((weight(Duration::days(30)) - 0.5).abs() < 1e-12);
        assert!((weight(Duration::days(60)) - 0.25).abs() < 1e-12);
        assert_eq!(weight(Duration::ZERO), 1.0);
        assert_eq!(weight(-Duration::days(1)), 1.0, "a meeting dated ahead of the clock");
        let old = (saying("recorded-1", &[&repeated("devis", 5)]), weight(Duration::days(60)));
        let recent = (saying("recorded-2", &["Le contrat, le contrat."]), weight(Duration::days(1)));
        assert_eq!(suggest([old, recent]).words, ["contrat", "devis"]);
    }

    #[test]
    fn a_word_said_almost_everywhere_sorts_nothing_out() {
        // Each meeting says a word of its own, said once in all: it counts the meeting, and is no suggestion.
        let own = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"];
        let meeting = |at: usize| {
            let mut said = vec![own[at]];
            if at < 7 {
                said.push("Notitia");
            }
            if at < 6 {
                said.push("budget");
            }
            saying(&format!("recorded-{at}"), &[&said.join(" ")])
        };
        let mut eight: Vec<Meeting> = (0..8).map(meeting).collect();
        assert_eq!(words(&eight[..7]), ["Notitia", "budget"], "said in every one of seven meetings: kept");
        eight[7].transcript.clear();
        assert_eq!(words(&eight), ["Notitia", "budget"], "a meeting that says nothing is not counted");
        // Said in seven of eight, more than three quarters: left out. In six, as many as three quarters: kept.
        eight[7] = meeting(7);
        assert_eq!(words(&eight), ["budget"]);
    }

    #[test]
    fn a_word_said_once_is_left_out() {
        assert_eq!(words(&[saying("recorded-1", &["Le budget du serveur.", "Le budget reste."])]), ["budget"]);
        assert_eq!(words(&[]), Vec::<String>::new());
    }

    #[test]
    fn eight_words_at_most_in_the_same_order_every_time() {
        let names = ["juliet", "india", "hotel", "golf", "foxtrot", "echo", "delta", "charlie", "bravo", "alpha"];
        let said: Vec<String> = names.iter().map(|name| repeated(name, 2)).collect();
        let said: Vec<&str> = said.iter().map(String::as_str).collect();
        let expected = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"];
        assert_eq!(words(&[saying("recorded-1", &said)]), expected);
        let json = serde_json::to_value(suggest([(saying("recorded-1", &said), 1.0)])).unwrap();
        assert_eq!(json, serde_json::json!({"words": expected}));
    }

    #[test]
    fn the_spelling_shown_is_the_one_read() {
        let lines = ["Démo démo DÉMO démo.", "RGPD rgpd RGPD.", "Les clients, le client.", "Budget budget."];
        assert_eq!(words(&[saying("recorded-1", &lines)]), ["démo", "RGPD", "budget", "client"]);
    }

    #[test]
    fn a_line_retyped_counts_as_the_user_reads_it() {
        let mut meeting = saying("recorded-1", &["Le budjet, le budjet."]);
        meeting.edited.lines.insert(0, "Le budget, le budget.".into());
        assert_eq!(words(&[meeting]), ["budget"]);
    }
}
