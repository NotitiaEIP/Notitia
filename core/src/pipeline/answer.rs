use std::panic::{self, AssertUnwindSafe};

use super::{Caller, Worker};
use crate::engine::{Catalogue, EmbeddingEngine, EngineError, TextEngine};
use crate::library::lock;
use crate::minutes;
use crate::search::{self, Answer, Answering, Closest, Question, Source};

// A question, answered in two steps of one engine call each (ADR 0012): the passages closest to it, then the answer
// written from them. docs/adr/0023-recherche.md.

// The question the user waits for, and how far it has gone.
pub(super) struct Asked {
    pub(super) question: Question,
    // Once found: the answer is written from them.
    sources: Option<Vec<Source>>,
}

impl Asked {
    pub(super) fn new(question: Question) -> Self {
        Self { question, sources: None }
    }
}

impl Worker {
    // One step of the question. The engines in place now, those an offer took away included: only their absence says
    // the device cannot answer. An engine at rest for the work on the meetings is asked all the same: the user asks.
    // A call stopped leaves the question as it was: a newer question, a search stopped or a close is found at the next
    // turn, and nothing is told of it.
    pub(super) fn answer(&mut self, catalogue: &Catalogue, offers: u64) {
        let Some(asked) = self.question.take() else { return };
        let (Some(embedding), Some(text)) =
            (catalogue.embedding().filter(|_| self.library.has_key()), catalogue.answering())
        else {
            return self.tell(&asked.question, Answering::Unavailable);
        };
        match asked.sources {
            None => self.look(asked.question, embedding, text, offers),
            Some(sources) => {
                let away = self.write_answer(asked.question, sources, (embedding, text));
                // The minutes wait with it only when it writes them too.
                if away && catalogue.text().is_some_and(|scribe| scribe.model().is_none()) {
                    self.text_resting = Some(offers);
                }
            }
        }
    }

    // The vector of the question alone (#180), then each search file read in turn, the closest passages kept. Nothing
    // is called while no file is there to read.
    fn look(&mut self, question: Question, embedding: &dyn EmbeddingEngine, text: &dyn TextEngine, offers: u64) {
        let engine = &embedding.about().name;
        let files = self.searchable(engine, |meeting, tag, indexed| {
            indexed.then(|| (meeting.id.clone(), tag, minutes::day(meeting)))
        });
        if files.is_empty() {
            let waiting = self.waiting(engine);
            return self.tell(&question, Answering::Nothing { waiting });
        }
        let stop = self.calling(Caller::Question);
        let made = embedding.embed(&[question.text.as_str()], &stop);
        *lock(&self.shared.call) = None;
        if stop.stopped() {
            self.question = Some(Asked::new(question));
            return;
        }
        let vector = match made {
            Ok(vectors) => vectors.first().filter(|_| vectors.len() == 1).and_then(|vector| search::quantized(vector)),
            Err(EngineError::Unavailable) => {
                self.embedding_resting = Some(offers);
                None
            }
            Err(EngineError::Failed | EngineError::Stopped) => None,
        };
        let Some(vector) = vector else { return self.tell(&question, Answering::Failed) };
        let mut closest = Closest::default();
        for (meeting, tag, day) in files {
            match self.library.search(&meeting, &tag) {
                Some(index) => {
                    for (passage, score) in index.scores(&vector) {
                        closest.offer(score, || Source::of(&meeting, day, passage));
                    }
                }
                // Counted as indexed until now: the thread makes it again.
                None => {
                    if let Some(tags) = self.indexed.get_mut(&meeting) {
                        tags.remove(&tag);
                    }
                }
            }
        }
        let sources = closest.fitting(&question.text, text);
        if sources.is_empty() {
            let waiting = self.waiting(engine);
            return self.tell(&question, Answering::Nothing { waiting });
        }
        self.tell(&question, Answering::Writing { sources: sources.clone() });
        self.question = Some(Asked { question, sources: Some(sources) });
    }

    // Whether the engine that answers is away.
    fn write_answer(
        &mut self,
        question: Question,
        sources: Vec<Source>,
        (embedding, text): (&dyn EmbeddingEngine, &dyn TextEngine),
    ) -> bool {
        let stop = self.calling(Caller::Question);
        let reply = text.complete(search::instructions(), &search::prompt(&question.text, &sources), &stop);
        *lock(&self.shared.call) = None;
        if stop.stopped() {
            self.question = Some(Asked { question, sources: Some(sources) });
            return false;
        }
        let away = reply == Err(EngineError::Unavailable);
        let state = match reply {
            Ok(reply) => match search::read(&reply, &sources) {
                Some(answered) => Answering::Answered(answered),
                None => Answering::Nothing { waiting: self.waiting(&embedding.about().name) },
            },
            Err(_) => Answering::Failed,
        };
        self.tell(&question, state);
        away
    }

    // The meetings a question cannot search yet: being heard, or their search file still to make.
    fn waiting(&self, engine: &str) -> usize {
        let trashed = self.library.trashed();
        let heard = self
            .library
            .kept(|meeting| (meeting.transcribed_ms.is_some() && !trashed.contains(&meeting.id)).then_some(()));
        heard.len() + self.unindexed(engine).len()
    }

    // A listener that panics changes nothing of the work.
    pub(super) fn tell(&self, question: &Question, state: Answering) {
        let answer = Answer::of(question, state);
        let _ = panic::catch_unwind(AssertUnwindSafe(|| (self.tell)(&answer)));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::fs;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex, mpsc};
    use std::thread;
    use std::time::Duration;

    use serde_json::{Value, json};

    use super::super::index::tests::{Reader, Reply, held, received, said, searches, tag};
    use super::super::tests::{
        Answer as Hearing, Ear, NOW, Told, begin, expected, open, recorded, recording, sentences, transcript,
    };
    use super::super::write::tests::owed;
    use super::super::{Asking, Caller, Pipeline, Shared, Worker};
    use crate::engine::compiled::testing::{Fake, FakeText, Heard, model_file, scribe};
    use crate::engine::{About, Catalogue, Engine, EngineError, Engines, Stop, TextEngine, Window};
    use crate::library::{Library, Organise, lock};
    use crate::meeting::testing::id;
    use crate::meeting::{Change, Meeting, MinutesState};
    use crate::search::{self, Question, SearchId};
    use crate::speech::testing::frames;

    const QUESTION: &str = "Où en est le budget ?";
    const ANSWER: &str = "On en parle au point 0 [1].\nFOLLOW-UP: Et ensuite ?";
    const MINUTES: &str = "SUMMARY: Point budget.\nDECISION: -\nACTION: -";

    // What one call of the writer does.
    enum Says {
        Write,
        // This reply to a question.
        Reply(&'static str),
        Fail,
        Unavailable,
        // Says it was stopped when it was not.
        Stopped,
        Panic,
        // Says it was called, then waits for the test. Once stopped, says so.
        Hold { called: mpsc::Sender<()>, go: mpsc::Receiver<()> },
    }

    // Answers a question citing its first passage, and writes minutes that say little: one engine does both, as the
    // text engine of a device does. Keeps what it was asked.
    struct Teller {
        about: About,
        says: Mutex<VecDeque<Says>>,
        asked: Mutex<Vec<(String, String)>>,
    }

    impl Teller {
        fn new(says: Vec<Says>) -> Arc<Self> {
            let about = About { name: "teller".into(), remote: true };
            Arc::new(Self { about, says: Mutex::new(says.into()), asked: Mutex::default() })
        }

        fn asked(&self) -> Vec<(String, String)> {
            self.asked.lock().unwrap().clone()
        }

        // Whether each call was for a question.
        fn calls(&self) -> Vec<bool> {
            self.asked().iter().map(|(system, _)| system == search::instructions()).collect()
        }
    }

    impl Engine for Teller {
        fn about(&self) -> &About {
            &self.about
        }
    }

    impl TextEngine for Teller {
        fn window(&self) -> Window {
            Window { context: 4_096, reply: 1_024 }
        }

        fn tokens(&self, text: &str) -> usize {
            text.len().div_ceil(3)
        }

        fn complete(&self, system: &str, prompt: &str, stop: &Stop) -> Result<String, EngineError> {
            let says = self.says.lock().unwrap().pop_front().unwrap_or(Says::Write);
            if let Says::Hold { called, go } = &says {
                called.send(()).unwrap();
                let _ = go.recv();
            }
            self.asked.lock().unwrap().push((system.into(), prompt.into()));
            let asking = system == search::instructions();
            match says {
                Says::Write | Says::Reply(_) | Says::Hold { .. } if stop.stopped() => Err(EngineError::Stopped),
                Says::Write | Says::Hold { .. } => Ok(if asking { ANSWER } else { MINUTES }.into()),
                Says::Reply(reply) => Ok(reply.into()),
                Says::Fail => Err(EngineError::Failed),
                Says::Unavailable => Err(EngineError::Unavailable),
                Says::Stopped => Err(EngineError::Stopped),
                Says::Panic => panic!("a faulty writer"),
            }
        }
    }

    fn holding() -> (Says, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let ((called, calling), (going, go)) = (mpsc::channel(), mpsc::channel());
        (Says::Hold { called, go }, calling, going)
    }

    // Each answer told, as the apps read it.
    type Answers = Arc<Mutex<Vec<Value>>>;

    fn states(answers: &Answers) -> Vec<(String, String)> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        answers.lock().unwrap().iter().map(|answer| (text(&answer["search"]), text(&answer["state"]))).collect()
    }

    fn state(search: &str, state: &str) -> (String, String) {
        (search.into(), state.into())
    }

    fn told(answers: &Answers, state: &str) -> Value {
        answers.lock().unwrap().iter().rev().find(|answer| answer["state"] == state).cloned().unwrap()
    }

    fn spawn_with(library: &Arc<Library>, catalogue: Catalogue) -> (Pipeline, Answers, Arc<Engines>) {
        let answers = Answers::default();
        let telling = answers.clone();
        let engines = Engines::quiet(catalogue);
        let tell = move |answer: &search::Answer| telling.lock().unwrap().push(serde_json::to_value(answer).unwrap());
        (Pipeline::spawn(library.clone(), engines.clone(), tell).unwrap(), answers, engines)
    }

    fn spawn(library: &Arc<Library>, reader: &Arc<Reader>, teller: &Arc<Teller>) -> (Pipeline, Answers) {
        let (pipeline, answers, _) =
            spawn_with(library, Catalogue::new(vec![], vec![teller.clone()], vec![reader.clone()]));
        (pipeline, answers)
    }

    fn question(search: &str) -> Question {
        Question { search: SearchId::try_from(search.to_owned()).unwrap(), text: QUESTION.into() }
    }

    fn ask(pipeline: &Pipeline, search: &str) {
        pipeline.ask(question(search));
    }

    // What the reader makes the vector of for a question.
    fn the_question() -> Vec<String> {
        vec![QUESTION.to_owned()]
    }

    // Heard whole elsewhere, received, then indexed: what a question searches.
    fn indexed(library: &Arc<Library>, pipeline: &Pipeline, meetings: &[Meeting]) {
        for meeting in meetings {
            received(library, meeting);
        }
        pipeline.changed();
        pipeline.settled();
    }

    #[test]
    fn a_question_is_answered_from_the_closest_passages_with_one_vector_made() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![]));
        let (pipeline, answers) = spawn(&library, &reader, &teller);
        indexed(&library, &pipeline, &[said("recorded-1", 0, 2), said("recorded-2", 30, 3)]);
        let before = reader.batches().len();
        ask(&pipeline, "s-1");
        pipeline.settled();
        assert_eq!(reader.batches()[before..], [the_question()], "the vector of the question alone (#180)");
        assert_eq!(states(&answers), [state("s-1", "writing"), state("s-1", "answered")]);
        let writing = told(&answers, "writing");
        let sources = writing["sources"].as_array().unwrap();
        assert_eq!(sources.len(), 4, "the four closest of five passages");
        let answered = told(&answers, "answered");
        assert_eq!(answered["question"], QUESTION);
        assert_eq!(answered["parts"], json!([{"text": "On en parle au point 0", "source": 0}, {"text": "."}]));
        assert_eq!(answered["sources"], json!([sources[0]]));
        assert_eq!(answered["followUps"], json!(["Et ensuite ?"]));
        // The question and its passages, and nothing else of the meetings.
        let (system, prompt) = teller.asked().pop().unwrap();
        assert_eq!(system, search::instructions());
        assert!(prompt.ends_with(&format!("\nQuestion : {QUESTION}")));
        assert_eq!(prompt.lines().filter(|line| line.starts_with('[')).count(), 4);
        for source in sources {
            assert!(prompt.contains(source["text"].as_str().unwrap()));
        }
    }

    #[test]
    fn with_no_search_file_a_question_finds_nothing_without_a_call_and_says_what_is_waiting() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        received(&library, &Meeting { transcribed_ms: Some(0), ..said("recorded-1", 0, 2) });
        received(&library, &said("recorded-2", 30, 2));
        // No engine yet: nothing is indexed before the question.
        let (pipeline, answers, engines) = spawn_with(&library, Catalogue::default());
        pipeline.settled();
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![]));
        engines.set(Catalogue::new(vec![], vec![teller.clone()], vec![reader.clone()]));
        ask(&pipeline, "s-1");
        pipeline.settled();
        let nothing = json!({"search": "s-1", "question": QUESTION, "state": "nothing", "waiting": 2});
        assert_eq!(*answers.lock().unwrap(), [nothing], "one being heard, one to index");
        assert!(!reader.batches().contains(&the_question()), "no call for nothing to search");
        assert!(teller.asked().is_empty());
        assert_eq!(searches(&folder).len(), 1, "indexed after the question");
    }

    #[test]
    fn an_answer_that_cites_nothing_finds_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![Says::Reply("NOTHING")]));
        let (pipeline, answers) = spawn(&library, &reader, &teller);
        indexed(&library, &pipeline, &[said("recorded-1", 0, 2)]);
        ask(&pipeline, "s-1");
        pipeline.settled();
        assert_eq!(states(&answers), [state("s-1", "writing"), state("s-1", "nothing")]);
        assert_eq!(told(&answers, "nothing")["waiting"], 0);
    }

    #[test]
    fn a_question_goes_before_a_backlog_and_the_batch_it_stopped_is_made_again() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let (hold, calling, go) = held();
        let (reader, teller) = (Reader::new(vec![Reply::Embed, hold]), Teller::new(vec![]));
        let (pipeline, answers) = spawn(&library, &reader, &teller);
        indexed(&library, &pipeline, &[said("recorded-1", 0, 2)]);
        for minute in 1..=300 {
            received(&library, &said(&format!("recorded-{}", minute + 1), minute, 2));
        }
        pipeline.changed();
        calling.recv().unwrap();
        ask(&pipeline, "s-1");
        go.send(()).unwrap();
        pipeline.settled();
        let batches = reader.batches();
        assert_eq!(batches[2], the_question(), "right after the batch it stopped");
        assert_eq!(batches[3], batches[1], "made again, then the rest");
        assert_eq!((batches.len(), searches(&folder).len()), (303, 301), "one batch a meeting, one made again");
        assert_eq!(states(&answers), [state("s-1", "writing"), state("s-1", "answered")]);
    }

    fn hearing() -> (Hearing, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let ((called, calling), (going, go)) = (mpsc::channel(), mpsc::channel());
        (Hearing::Hold { called, go }, calling, going)
    }

    #[test]
    fn a_question_stops_the_window_being_heard_which_is_heard_again_the_same() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let whole = expected(&library, &meeting, 30_000);
        let (hold, calling, go) = hearing();
        let ear = Ear::new(30_000, vec![hold]);
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![]));
        let catalogue = Catalogue::new(vec![ear.clone()], vec![teller.clone()], vec![reader.clone()]);
        let (pipeline, answers, _) = spawn_with(&library, catalogue);
        calling.recv().unwrap();
        ask(&pipeline, "s-1");
        go.send(()).unwrap();
        pipeline.settled();
        assert!(ear.calls()[0].stopped);
        assert_eq!(ear.calls().len(), whole.len() + 1);
        assert_eq!(transcript(&library, &meeting), whole, "as if no question had been asked");
        assert_eq!(states(&answers), [state("s-1", "nothing")]);
        assert_eq!(told(&answers, "nothing")["waiting"], 1);
    }

    #[test]
    fn a_question_goes_while_a_meeting_is_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![]));
        let (hold, calling, go) = hearing();
        let ear = Ear::new(30_000, vec![hold]);
        let catalogue = Catalogue::new(vec![ear.clone()], vec![teller.clone()], vec![reader.clone()]);
        let (pipeline, answers, _) = spawn_with(&library, catalogue);
        indexed(&library, &pipeline, &[said("recorded-2", 30, 2)]);
        pipeline.waker().recorded(&recording(&id("recorded-1"), 0));
        let live = begin(&library, "recorded-1", 0);
        let mut writer = library.record(&live, 1).unwrap();
        frames(&sentences(&[5_000])).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
        pipeline.waker().recorded(&recording(&live, 7_500));
        calling.recv().unwrap();
        ask(&pipeline, "s-1");
        go.send(()).unwrap();
        pipeline.settled();
        assert_eq!(states(&answers), [state("s-1", "writing"), state("s-1", "answered")]);
        assert!(ear.calls()[0].stopped);
        assert_eq!(transcript(&library, &live).len(), 1, "heard again after the question");
    }

    #[test]
    fn a_question_stops_the_minutes_being_written_and_they_are_asked_again() {
        let folder = tempfile::tempdir().unwrap();
        let owed =
            Meeting { recorded_on: Some("phone-1".into()), minutes: MinutesState::Writing, ..said("recorded-1", 0, 2) };
        crate::library::testing::write(folder.path(), 1, "phone-1", std::slice::from_ref(&owed));
        let (_, library) = open(&folder);
        let (hold, calling, go) = holding();
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![hold]));
        let (pipeline, answers) = spawn(&library, &reader, &teller);
        calling.recv().unwrap();
        ask(&pipeline, "s-1");
        go.send(()).unwrap();
        pipeline.settled();
        assert_eq!(teller.calls(), [false, false], "the slice asked again; the question found nothing to search yet");
        let asked = teller.asked();
        assert_eq!(asked[0], asked[1]);
        assert!(matches!(library.meeting(&owed.id).unwrap().minutes, MinutesState::Written { .. }));
        assert_eq!(states(&answers), [state("s-1", "nothing")]);
    }

    #[test]
    fn the_last_question_wins_and_nothing_is_told_of_the_one_it_replaces() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let (hold, calling, go) = held();
        let (reader, teller) = (Reader::new(vec![Reply::Embed, hold]), Teller::new(vec![]));
        let (pipeline, answers) = spawn(&library, &reader, &teller);
        indexed(&library, &pipeline, &[said("recorded-1", 0, 2)]);
        ask(&pipeline, "s-1");
        calling.recv().unwrap();
        ask(&pipeline, "s-2");
        go.send(()).unwrap();
        pipeline.settled();
        assert_eq!(states(&answers), [state("s-2", "writing"), state("s-2", "answered")]);
        assert_eq!(reader.batches()[1..], [the_question(), the_question()]);
    }

    #[test]
    fn a_search_stopped_tells_nothing_more_of_its_question() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let (looking, calling, go) = held();
        let (reader, teller) = (Reader::new(vec![Reply::Embed, looking]), Teller::new(vec![]));
        let (pipeline, answers) = spawn(&library, &reader, &teller);
        indexed(&library, &pipeline, &[said("recorded-1", 0, 2)]);
        ask(&pipeline, "s-1");
        calling.recv().unwrap();
        pipeline.stop_search();
        go.send(()).unwrap();
        pipeline.settled();
        assert_eq!(states(&answers), []);
        let (writing, calling, go) = holding();
        teller.says.lock().unwrap().push_back(writing);
        ask(&pipeline, "s-2");
        calling.recv().unwrap();
        pipeline.stop_search();
        go.send(()).unwrap();
        pipeline.settled();
        assert_eq!(states(&answers), [state("s-2", "writing")]);
        assert_eq!(teller.asked().len(), 1);
    }

    #[test]
    fn an_engine_that_fails_says_so_and_the_same_question_may_be_asked_again() {
        for reply in [Reply::Fail, Reply::Unavailable, Reply::Stopped, Reply::Malformed, Reply::Panic] {
            let folder = tempfile::tempdir().unwrap();
            let (_, library) = open(&folder);
            let (reader, teller) = (Reader::new(vec![Reply::Embed, reply]), Teller::new(vec![]));
            let (pipeline, answers) = spawn(&library, &reader, &teller);
            indexed(&library, &pipeline, &[said("recorded-1", 0, 2)]);
            ask(&pipeline, "s-1");
            pipeline.settled();
            ask(&pipeline, "s-2");
            pipeline.settled();
            let expected = [state("s-1", "failed"), state("s-2", "writing"), state("s-2", "answered")];
            assert_eq!(states(&answers), expected);
        }
        for says in [Says::Fail, Says::Unavailable, Says::Stopped, Says::Panic] {
            let folder = tempfile::tempdir().unwrap();
            let (_, library) = open(&folder);
            let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![says]));
            let (pipeline, answers) = spawn(&library, &reader, &teller);
            indexed(&library, &pipeline, &[said("recorded-1", 0, 2)]);
            ask(&pipeline, "s-1");
            pipeline.settled();
            ask(&pipeline, "s-2");
            pipeline.settled();
            let expected =
                [state("s-1", "writing"), state("s-1", "failed"), state("s-2", "writing"), state("s-2", "answered")];
            assert_eq!(states(&answers), expected);
        }
    }

    #[test]
    fn a_device_without_both_engines_or_a_key_cannot_answer() {
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![]));
        for catalogue in
            [Catalogue::new(vec![], vec![], vec![reader.clone()]), Catalogue::new(vec![], vec![teller.clone()], vec![])]
        {
            let folder = tempfile::tempdir().unwrap();
            let (_, library) = open(&folder);
            let (pipeline, answers, _) = spawn_with(&library, catalogue);
            ask(&pipeline, "s-1");
            pipeline.settled();
            assert_eq!(states(&answers), [state("s-1", "unavailable")]);
        }
        let folder = tempfile::tempdir().unwrap();
        let library = Library::open_at(folder.path().into(), None, Arc::new(Told::default()), Box::new(|| NOW));
        let (pipeline, answers) = spawn(&Arc::new(library.unwrap()), &reader, &teller);
        ask(&pipeline, "s-1");
        pipeline.settled();
        assert_eq!(states(&answers), [state("s-1", "unavailable")]);
        assert!(reader.batches().is_empty() && teller.asked().is_empty());
    }

    #[test]
    fn a_search_file_that_no_longer_opens_is_made_again() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![]));
        let (pipeline, answers) = spawn(&library, &reader, &teller);
        let meeting = said("recorded-1", 0, 2);
        indexed(&library, &pipeline, std::slice::from_ref(&meeting));
        fs::write(folder.path().join(&searches(&folder)[0]), b"damaged").unwrap();
        ask(&pipeline, "s-1");
        pipeline.settled();
        assert_eq!(states(&answers), [state("s-1", "nothing")]);
        assert_eq!(told(&answers, "nothing")["waiting"], 1, "its file to make again");
        let batches = reader.batches();
        assert_eq!((batches.len(), &batches[1], &batches[2]), (3, &the_question(), &batches[0]));
        assert!(library.search(&meeting.id, &tag(&library, &meeting.id)).is_some());
    }

    #[test]
    fn a_meeting_in_the_trash_is_never_cited() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![]));
        let (pipeline, answers) = spawn(&library, &reader, &teller);
        indexed(&library, &pipeline, &[said("recorded-1", 0, 2), said("recorded-2", 30, 3)]);
        library.organise(Organise::Trash { meetings: vec![id("recorded-2")] }).unwrap();
        ask(&pipeline, "s-1");
        pipeline.settled();
        let sources = told(&answers, "writing")["sources"].as_array().unwrap().clone();
        assert_eq!(sources.len(), 2);
        assert!(sources.iter().all(|source| source["meeting"] == "recorded-1"));
    }

    // The turn read the signal before the question came, and is about to call an engine: the call stops itself.
    #[test]
    fn a_question_asked_just_before_a_call_begins_stops_it_all_the_same() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let shared = Arc::new(Shared::default());
        let worker = Worker::new(library, Engines::quiet(Catalogue::default()), shared.clone(), Box::new(|_| {}));
        let meeting = || Caller::Meeting(id("recorded-1"));
        assert!(!worker.calling(meeting()).stopped());
        assert!(!worker.calling(Caller::Question).stopped());
        lock(&shared.signal).asking = Some(Asking::Ask(question("s-1")));
        assert!(worker.calling(meeting()).stopped());
        assert!(worker.calling(Caller::Question).stopped(), "a newer question");
        lock(&shared.signal).asking = Some(Asking::Stop);
        assert!(!worker.calling(meeting()).stopped(), "a search stopped stops no work on the meetings");
        assert!(worker.calling(Caller::Question).stopped());
    }

    // Told before, a slow machine lets the thread begin the call of the question itself, which `ask` then stops: the
    // engine is called twice for one question.
    #[test]
    fn a_question_is_told_only_once_the_call_under_way_can_be_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let (pipeline, _) = spawn(&library, &Reader::new(vec![]), &Teller::new(vec![]));
        pipeline.settled();
        let generation = || lock(&pipeline.shared.signal).generation;
        let before = generation();
        thread::scope(|scope| {
            let call = lock(&pipeline.shared.call);
            let asking = scope.spawn(|| ask(&pipeline, "s-1"));
            thread::sleep(Duration::from_millis(50));
            let told = generation();
            drop(call);
            asking.join().unwrap();
            assert_eq!((told, generation()), (before, before + 1));
        });
    }

    // Offered beside a gateway, as in debug: the model of the core comes first for the minutes, never for a question.
    #[test]
    fn a_question_is_answered_by_an_engine_of_the_app_whatever_the_core_holds() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let text = FakeText::beside(&Fake::new());
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![]));
        let scribe = scribe(&text, &model_file(folder.path(), "scribe.gguf"));
        let catalogue = Catalogue::new(vec![], vec![scribe.clone(), teller.clone()], vec![reader.clone()]);
        let (pipeline, answers, engines) = spawn_with(&library, catalogue);
        indexed(&library, &pipeline, &[said("recorded-1", 0, 2), said("recorded-2", 30, 3)]);
        ask(&pipeline, "s-1");
        pipeline.settled();
        assert_eq!(states(&answers), [state("s-1", "writing"), state("s-1", "answered")]);
        assert_eq!(told(&answers, "writing")["sources"].as_array().unwrap().len(), 4, "counted by who answers");
        assert_eq!(teller.calls(), [true]);
        assert_eq!((text.loads.load(Ordering::SeqCst), text.calls.load(Ordering::SeqCst)), (0, 0));

        engines.set(Catalogue::new(vec![], vec![scribe], vec![reader]));
        ask(&pipeline, "s-2");
        pipeline.settled();
        assert_eq!(states(&answers).last(), Some(&state("s-2", "unavailable")), "as with no engine at all");
    }

    #[test]
    fn a_gateway_away_for_a_question_does_not_rest_the_minutes_a_model_of_the_core_writes() {
        let folder = tempfile::tempdir().unwrap();
        let meeting = owed(&folder, "recorded-1", 1);
        let (_, library) = open(&folder);
        let text = FakeText::beside(&Fake::new());
        text.written.lock().unwrap().push_back(Heard::Fail);
        let (reader, teller) = (Reader::new(vec![]), Teller::new(vec![Says::Unavailable]));
        let scribe = scribe(&text, &model_file(folder.path(), "scribe.gguf"));
        let (pipeline, answers, _) = spawn_with(&library, Catalogue::new(vec![], vec![scribe, teller], vec![reader]));
        pipeline.settled();
        assert_eq!(library.meeting(&meeting).unwrap().minutes, MinutesState::Failed);
        ask(&pipeline, "s-1");
        pipeline.settled();
        assert_eq!(states(&answers).last(), Some(&state("s-1", "failed")));
        assert!(library.change(Change::Rewrite { meeting: meeting.clone() }));
        pipeline.changed();
        pipeline.settled();
        assert!(matches!(library.meeting(&meeting).unwrap().minutes, MinutesState::Written { .. }));
    }
}
