use std::ops::Range;

use serde::Serialize;
use time::Date;

use super::{Passage, Question, SearchId};
use crate::engine::TextEngine;
use crate::meeting::MeetingId;
use crate::minutes::without_reasoning;

// A question answered from the passages closest to it: what the text engine is asked, and how its reply is read.

// The passages a model is given, the closest first: enough to answer, few enough for a phone to read them fast.
const MOST_SOURCES: usize = 4;
const MOST_FOLLOW_UPS: usize = 2;
const FOLLOW_UP: &str = "FOLLOW-UP:";

// In English, which the open models follow best, for an answer in French.
const INSTRUCTIONS: &str = "You answer questions about meetings, in French, using only the numbered passages you are given.
Write one or two short sentences. Right after the words a passage backs, put its number in square brackets: [1].
If the passages do not answer the question, reply only with NOTHING.
After the answer, add up to 2 short questions in French that the passages could also answer, one per line, each starting with FOLLOW-UP:";

// Where a question is, told whole at each step as the event `answer`. No Debug outside the tests: it holds what the user
// asked and what the meetings say (product rule 1).
#[derive(Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct Answer {
    search: SearchId,
    question: String,
    #[serde(flatten)]
    state: Answering,
}

impl Answer {
    pub(crate) fn of(question: &Question, state: Answering) -> Self {
        Self { search: question.search.clone(), question: question.text.clone(), state }
    }
}

#[derive(Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Answering {
    Looking,
    // The passages the answer is written from.
    Writing { sources: Vec<Source> },
    Answered(Answered),
    // `waiting`: the meetings not searchable yet, being heard or indexed, which may hold the answer.
    Nothing { waiting: usize },
    // An engine failed: asking again may answer.
    Failed,
    // This device has no engine to answer with.
    Unavailable,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(rename_all = "camelCase")]
pub struct Answered {
    parts: Vec<Part>,
    // In the order they are first cited.
    sources: Vec<Source>,
    follow_ups: Vec<String>,
}

// A piece of the answer, and the source that backs it: none for the text after the last citation.
#[derive(Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct Part {
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<usize>,
}

// A passage an answer is written from, and where the app opens it.
#[derive(Clone, Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
#[serde(rename_all = "camelCase")]
pub struct Source {
    meeting: MeetingId,
    at_ms: u64,
    // As the line says it: the app names it, as it does in the meeting.
    #[serde(skip_serializing_if = "Option::is_none")]
    speaker: Option<String>,
    text: String,
    // The day of its meeting, which lets a model tell « vendredi » from another.
    #[serde(skip)]
    day: Date,
}

impl Source {
    pub(crate) fn of(meeting: &MeetingId, day: Date, passage: &Passage) -> Self {
        let Passage { at_ms, speaker, text } = passage.clone();
        Self { meeting: meeting.clone(), at_ms, speaker, text, day }
    }
}

// The passages closest to a question, the best first: of two that score the same, the one offered first, which is of
// the meeting listed first.
#[derive(Default)]
pub(crate) struct Closest(Vec<(i32, Source)>);

impl Closest {
    // `source` is made only for a passage that is kept: most never are.
    pub(crate) fn offer(&mut self, score: i32, source: impl FnOnce() -> Source) {
        if self.0.len() == MOST_SOURCES && self.0.last().is_some_and(|(worst, _)| *worst >= score) {
            return;
        }
        let at = self.0.iter().position(|(other, _)| *other < score).unwrap_or(self.0.len());
        self.0.insert(at, (score, source()));
        self.0.truncate(MOST_SOURCES);
    }

    // As many of them as the engine reads at once with its reply set aside, the closest first. One at least: an engine
    // that cannot take it fails.
    pub(crate) fn fitting(self, question: &str, engine: &dyn TextEngine) -> Vec<Source> {
        let mut sources: Vec<Source> = self.0.into_iter().map(|(_, source)| source).collect();
        let window = engine.window();
        let room = window.context.saturating_sub(window.reply);
        while sources.len() > 1 && engine.tokens(INSTRUCTIONS) + engine.tokens(&prompt(question, &sources)) > room {
            sources.pop();
        }
        sources
    }
}

pub(crate) fn instructions() -> &'static str {
    INSTRUCTIONS
}

// The passages, numbered from 1, each after the day of its meeting, then the question.
pub(crate) fn prompt(question: &str, sources: &[Source]) -> String {
    let mut prompt = String::new();
    for (rank, source) in sources.iter().enumerate() {
        let weekday = source.day.weekday().to_string().to_lowercase();
        let speaker = source.speaker.as_ref().map_or(String::new(), |speaker| format!(", speaker {speaker}"));
        prompt.push_str(&format!("[{}] {} ({weekday}){speaker}: {}\n", rank + 1, source.day, source.text));
    }
    prompt.push_str(&format!("\nQuestion : {question}"));
    prompt
}

// An answer that cites nothing is not trusted, which covers the reply NOTHING too: None. A number the model made up
// loses its citation, and the sources are numbered again in the order they are cited.
pub(crate) fn read(reply: &str, sources: &[Source]) -> Option<Answered> {
    let reply = without_reasoning(reply);
    let lines = reply.lines().map(str::trim).filter(|line| !line.is_empty());
    let (follow_ups, body): (Vec<&str>, Vec<&str>) = lines.partition(|line| follow_up(line).is_some());
    let text = body.join(" ");
    // Ranks in `sources`, in the order first cited.
    let mut cited: Vec<usize> = Vec::new();
    let mut parts = Vec::new();
    let mut pending = String::new();
    let mut position = 0;
    for (place, numbers) in citations(&text) {
        pending.push_str(&text[position..place.start]);
        position = place.end;
        let backing: Vec<usize> = numbers
            .into_iter()
            .flatten()
            .filter_map(|number| number.checked_sub(1))
            .filter(|at| *at < sources.len())
            .collect();
        if backing.is_empty() {
            pending.truncate(pending.trim_end().len());
        }
        for at in backing {
            let rank = cited.iter().position(|known| *known == at).unwrap_or_else(|| {
                cited.push(at);
                cited.len() - 1
            });
            parts.push(Part { text: pending.trim_end().to_owned(), source: Some(rank) });
            pending.clear();
        }
    }
    if cited.is_empty() {
        return None;
    }
    let rest = pending + &text[position..];
    if !rest.is_empty() {
        parts.push(Part { text: rest, source: None });
    }
    let follow_ups = follow_ups.iter().filter_map(|line| follow_up(line)).filter(|asked| !asked.is_empty());
    Some(Answered {
        parts,
        sources: cited.into_iter().filter_map(|at| sources.get(at).cloned()).collect(),
        follow_ups: follow_ups.take(MOST_FOLLOW_UPS).map(str::to_owned).collect(),
    })
}

// What follows FOLLOW-UP:, in whatever case the model wrote it.
fn follow_up(line: &str) -> Option<&str> {
    let mark = line.get(..FOLLOW_UP.len())?;
    mark.eq_ignore_ascii_case(FOLLOW_UP).then(|| line[FOLLOW_UP.len()..].trim())
}

// Each [1] or [1, 2] of `text`, and the numbers it names: None for a number past what a count holds.
fn citations(text: &str) -> Vec<(Range<usize>, Vec<Option<usize>>)> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) =
        bytes.get(at..).and_then(|rest| rest.iter().position(|byte| *byte == b'[')).map(|found| at + found)
    {
        match citation(bytes, start) {
            Some((end, numbers)) => {
                found.push((start..end, numbers));
                at = end;
            }
            None => at = start + 1,
        }
    }
    found
}

// A citation that opens at `start`: where it ends, and its numbers. Spaces are allowed around each number.
fn citation(bytes: &[u8], start: usize) -> Option<(usize, Vec<Option<usize>>)> {
    let mut at = spaces(bytes, start + 1);
    let mut numbers = vec![number(bytes, &mut at)?];
    loop {
        let comma = spaces(bytes, at);
        if bytes.get(comma) != Some(&b',') {
            break;
        }
        let mut next = spaces(bytes, comma + 1);
        let Some(followed) = number(bytes, &mut next) else { break };
        numbers.push(followed);
        at = next;
    }
    let end = spaces(bytes, at);
    (bytes.get(end) == Some(&b']')).then_some((end + 1, numbers))
}

fn spaces(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

// The digits at `at`, moved past: None when there is none.
fn number(bytes: &[u8], at: &mut usize) -> Option<Option<usize>> {
    let from = *at;
    while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
        *at += 1;
    }
    let digits = std::str::from_utf8(&bytes[from..*at]).ok().filter(|digits| !digits.is_empty())?;
    Some(digits.parse().ok())
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;
    use crate::engine::{About, Engine, EngineError, Stop, Window};
    use crate::meeting::testing::id;

    fn source(at_ms: u64, speaker: Option<&str>, text: &str) -> Source {
        let passage = Passage { at_ms, speaker: speaker.map(str::to_owned), text: text.into() };
        Source::of(&id("sample-1"), date!(2026 - 12 - 15), &passage)
    }

    fn demo() -> Source {
        source(720_000, Some("1"), "On garde le 15 novembre.")
    }

    fn rehearsal() -> Source {
        source(780_000, Some("2"), "Je prépare la répétition.")
    }

    fn sources() -> Vec<Source> {
        vec![demo(), rehearsal()]
    }

    fn part(text: &str, source: Option<usize>) -> Part {
        Part { text: text.into(), source }
    }

    #[test]
    fn citations_become_parts_and_the_text_after_the_last_one_has_no_source() {
        let answer = read("La démo a lieu le 15 novembre [1], et Clément la prépare [2].", &sources()).unwrap();
        assert_eq!(
            answer.parts,
            [part("La démo a lieu le 15 novembre", Some(0)), part(", et Clément la prépare", Some(1)), part(".", None)]
        );
        assert_eq!(answer.sources, sources());
    }

    #[test]
    fn sources_are_numbered_in_the_order_they_are_cited() {
        let answer = read("Clément la prépare [2], le 15 novembre [1], avec Clément [2]", &sources()).unwrap();
        assert_eq!(answer.sources, [rehearsal(), demo()]);
        let cited: Vec<Option<usize>> = answer.parts.iter().map(|part| part.source).collect();
        assert_eq!(cited, [Some(0), Some(1), Some(0)]);
    }

    #[test]
    fn a_source_the_model_made_up_loses_its_citation_but_not_its_words() {
        let answer = read("La démo a lieu le 15 novembre [1], à Epitech [7].", &sources()).unwrap();
        assert_eq!(answer.sources, [demo()]);
        assert_eq!(answer.parts, [part("La démo a lieu le 15 novembre", Some(0)), part(", à Epitech.", None)]);
        let huge = read("La démo [1], à Epitech [99999999999999999999999].", &sources()).unwrap();
        assert_eq!(huge.parts[1], part(", à Epitech.", None));
    }

    #[test]
    fn one_citation_can_name_several_sources() {
        let answer = read("La démo se prépare [1, 2].", &sources()).unwrap();
        assert_eq!(answer.sources, sources());
        let cited: Vec<Option<usize>> = answer.parts.iter().map(|part| part.source).collect();
        assert_eq!(cited, [Some(0), Some(1), None]);
        let spaced = read("La démo [ 2 ,1 ] se prépare.", &sources()).unwrap();
        assert_eq!(spaced.sources, [rehearsal(), demo()]);
    }

    #[test]
    fn what_only_looks_like_a_citation_is_text() {
        let answer = read("Le point [budget] et [1,] puis [[2] fin [1 2].", &sources()).unwrap();
        assert_eq!(answer.parts, [part("Le point [budget] et [1,] puis [", Some(0)), part(" fin [1 2].", None)]);
        assert_eq!(answer.sources, [rehearsal()]);
    }

    #[test]
    fn an_answer_that_cites_nothing_is_not_kept() {
        for reply in ["NOTHING", "La démo a lieu le 15 novembre.", "La démo a lieu à Epitech [7].", "", "[0]"] {
            assert_eq!(read(reply, &sources()), None, "{reply}");
        }
    }

    #[test]
    fn follow_ups_and_reasoning_stay_out_of_the_answer() {
        let reply = "<think>Le passage 1 répond [2].</think>
            La démo a lieu le 15 novembre [1].
            FOLLOW-UP: Qui prépare la répétition ?
            follow-up: Où a lieu la démo ?
            FOLLOW-UP:
            FOLLOW-UP: Une troisième question ?";
        let answer = read(reply, &sources()).unwrap();
        assert_eq!(answer.sources, [demo()]);
        let texts: Vec<&str> = answer.parts.iter().map(|part| part.text.as_str()).collect();
        assert_eq!(texts, ["La démo a lieu le 15 novembre", "."]);
        assert_eq!(answer.follow_ups, ["Qui prépare la répétition ?", "Où a lieu la démo ?"]);
    }

    #[test]
    fn the_closest_passages_come_first_and_their_number_is_limited() {
        let mut closest = Closest::default();
        for (score, text) in [(10, "a"), (30, "b"), (10, "c"), (20, "d"), (30, "e"), (5, "f"), (10, "g")] {
            closest.offer(score, || source(0, None, text));
        }
        let texts: Vec<String> = closest.0.into_iter().map(|(_, source)| source.text).collect();
        assert_eq!(texts, ["b", "e", "d", "a"], "the best first, the first offered of a tie");
        let mut made = 0;
        let mut few = Closest::default();
        for score in [9, 9, 9, 9, 9, 1] {
            few.offer(score, || {
                made += 1;
                source(0, None, "x")
            });
        }
        assert_eq!(made, MOST_SOURCES, "a passage left out costs no copy of its text");
    }

    #[test]
    fn the_model_reads_each_passage_after_the_day_of_its_meeting() {
        let prompt = prompt("Qui prépare la démo ?", &[demo(), source(0, None, "Le budget reste à zéro.")]);
        assert_eq!(
            prompt,
            "[1] 2026-12-15 (tuesday), speaker 1: On garde le 15 novembre.\n\
             [2] 2026-12-15 (tuesday): Le budget reste à zéro.\n\
             \nQuestion : Qui prépare la démo ?"
        );
        assert!(INSTRUCTIONS.contains(FOLLOW_UP) && INSTRUCTIONS.contains(&format!("up to {MOST_FOLLOW_UPS}")));
    }

    // Counts a token a character, in a window of `context`.
    struct Narrow(usize, About);

    impl Engine for Narrow {
        fn about(&self) -> &About {
            &self.1
        }
    }

    impl TextEngine for Narrow {
        fn window(&self) -> Window {
            Window { context: self.0, reply: 100 }
        }

        fn tokens(&self, text: &str) -> usize {
            text.chars().count()
        }

        fn complete(&self, _: &str, _: &str, _: &Stop) -> Result<String, EngineError> {
            Err(EngineError::Failed)
        }
    }

    #[test]
    fn only_the_sources_that_fit_the_window_are_given_the_closest_first() {
        let closest = || {
            let mut closest = Closest::default();
            closest.offer(2, demo);
            closest.offer(1, rehearsal);
            closest
        };
        let engine = |context| Narrow(context, About { name: "pen".into(), remote: false });
        let both = INSTRUCTIONS.chars().count() + prompt("Qui ?", &sources()).chars().count() + 100;
        assert_eq!(closest().fitting("Qui ?", &engine(both)), sources());
        assert_eq!(closest().fitting("Qui ?", &engine(both - 1)), [demo()]);
        assert_eq!(closest().fitting("Qui ?", &engine(10)), [demo()], "one at least");
    }

    #[test]
    fn an_answer_crosses_as_the_apps_read_it() {
        let question = Question { search: SearchId::try_from("s-7".to_owned()).unwrap(), text: "Qui ?".into() };
        let answer = read("Lucas [1].\nFOLLOW-UP: Quand ?", &sources()).unwrap();
        let told = serde_json::to_value(Answer::of(&question, Answering::Answered(answer))).unwrap();
        assert_eq!(
            told,
            serde_json::json!({"search": "s-7", "question": "Qui ?", "state": "answered",
                "parts": [{"text": "Lucas", "source": 0}, {"text": "."}],
                "sources": [{"meeting": "sample-1", "atMs": 720_000, "speaker": "1", "text": "On garde le 15 novembre."}],
                "followUps": ["Quand ?"]})
        );
        let nothing = serde_json::to_value(Answer::of(&question, Answering::Nothing { waiting: 2 })).unwrap();
        assert_eq!(
            nothing,
            serde_json::json!({"search": "s-7", "question": "Qui ?", "state": "nothing", "waiting": 2})
        );
    }
}
