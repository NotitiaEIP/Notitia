use std::collections::BTreeSet;

use super::{Job, Worker};
use crate::engine::{EmbeddingEngine, EngineError};
use crate::library::lock;
use crate::meeting::{Meeting, MeetingId};
use crate::search::{self, Building, Index};

// Passages a call: one call a step (ADR 0012), few enough for a question to wait little behind it.
const BATCH: usize = 16;

impl Worker {
    // The meetings kept here, recorded here or received, heard whole and out of the trash, whose search file under the
    // tag of their text is not written. Nothing without a key: nothing would be sealed, and so the same meetings would be
    // owed at each turn.
    pub(super) fn unindexed(&self, engine: &str) -> Vec<Job> {
        if !self.library.has_key() {
            return Vec::new();
        }
        self.searchable(engine, |meeting, tag, indexed| {
            let failed = self.unindexable.get(&meeting.id) == Some(&tag);
            (!indexed && !failed).then(|| Job::Index(meeting.id.clone(), tag))
        })
    }

    // What `which` makes of each meeting a search covers, as the list orders them, with the tag of its text now and
    // whether its file under that tag is written: kept here, out of the trash, heard whole.
    pub(super) fn searchable<T>(&self, engine: &str, which: impl Fn(&Meeting, String, bool) -> Option<T>) -> Vec<T> {
        let trashed = self.library.trashed();
        self.library.kept(|meeting| {
            let covered = meeting.transcribed_ms.is_none() && !trashed.contains(&meeting.id);
            let tag = covered.then(|| search::tag(meeting, engine))?;
            let indexed = self.indexed.get(&meeting.id).is_some_and(|tags| tags.contains(&tag));
            which(meeting, tag, indexed)
        })
    }

    // One batch of passages made into vectors, then the file written once the last one is.
    pub(super) fn index(&mut self, id: &MeetingId, tag: &str, offers: u64, engine: &dyn EmbeddingEngine) {
        if lock(&self.shared.forgotten).contains(id) {
            return self.set_aside(id);
        }
        let mut building = match self.building.take() {
            Some((meeting, made, building)) if meeting == *id && made == tag => building,
            _ => match self.begin_index(id, tag, &engine.about().name) {
                Some(building) => building,
                None => return,
            },
        };
        let texts = building.next(BATCH);
        if !texts.is_empty() {
            let stop = self.call(id);
            let made = engine.embed(&texts, &stop);
            *lock(&self.shared.call) = None;
            match made {
                Ok(vectors) if building.add(&vectors, BATCH) => {}
                // Cut short by a delete or a close: whatever the engine says of it, the call is made again.
                Err(_) if stop.stopped() => {}
                Err(EngineError::Unavailable) => self.embedding_resting = Some(offers),
                // Nothing marks a search that failed, as a window or minutes are: tried again at the next launch, not at
                // each turn, which would be a call a turn to a gateway.
                Ok(_) | Err(EngineError::Failed | EngineError::Stopped) => return self.unindexable(id, tag),
            }
        }
        match building.built() {
            Some(index) => self.keep_index(id, tag, &index),
            None => self.building = Some((id.clone(), tag.to_owned(), building)),
        }
    }

    // The passages of the meeting as it is now, those its file of before holds taking their vector back. None when its
    // file cannot be read, which sets it aside, or when it is no longer the meeting listed: the next turn lists it again.
    fn begin_index(&mut self, id: &MeetingId, tag: &str, engine: &str) -> Option<Building> {
        let Ok(meeting) = self.library.meeting(id) else {
            self.set_aside(id);
            return None;
        };
        if meeting.transcribed_ms.is_some() || search::tag(&meeting, engine) != tag {
            return None;
        }
        let before: Vec<Index> =
            self.indexed.get(id).into_iter().flatten().filter_map(|old| self.library.search(id, old)).collect();
        Some(Building::new(engine, search::passages(&meeting), &before))
    }

    fn keep_index(&mut self, id: &MeetingId, tag: &str, index: &Index) {
        match self.library.keep_search(id, tag, index) {
            // The store deleted the files of before.
            Ok(true) => {
                self.indexed.insert(id.clone(), BTreeSet::from([tag.to_owned()]));
            }
            // Deleted meanwhile: nothing is owed of it any more.
            Ok(false) => {}
            Err(_) => self.unindexable(id, tag),
        }
    }

    pub(super) fn unindexable(&mut self, id: &MeetingId, tag: &str) {
        self.unindexable.insert(id.clone(), tag.to_owned());
    }
}

#[cfg(test)]
pub(super) mod tests {
    use crate::library::Origin;
    use std::collections::VecDeque;
    use std::fs;
    use std::sync::{Arc, Mutex, mpsc};

    use tempfile::TempDir;
    use time::Duration;
    use time::macros::utc_datetime;

    use super::super::tests::{NOW, Told, open, recording};
    use super::super::{Able, Job, Pipeline, next};
    use crate::engine::{About, Catalogue, EmbeddingEngine, Engine, EngineError, Engines, Stop, TextEngine, Window};
    use crate::format;
    use crate::library::link::Document;
    use crate::library::{Library, Organise};
    use crate::meeting::stamps::{mark, marks, stamp};
    use crate::meeting::testing::{id, line, meeting};
    use crate::meeting::{Change, Edit, Meeting, MeetingId, MinutesState, key};
    use crate::recorder::State;
    use crate::search;

    // What one call of the engine does.
    pub(in crate::pipeline) enum Reply {
        Embed,
        Fail,
        Unavailable,
        // Says it was stopped when it was not.
        Stopped,
        // No vector at all, whatever it was asked.
        Malformed,
        Panic,
        // Says it was called, then waits for the test: a call that takes its time. Once stopped, says so.
        Hold { called: mpsc::Sender<()>, go: mpsc::Receiver<()> },
    }

    // Makes a vector of a text from the text alone, and keeps the texts of each call.
    pub(in crate::pipeline) struct Reader {
        about: About,
        replies: Mutex<VecDeque<Reply>>,
        batches: Mutex<Vec<Vec<String>>>,
    }

    impl Reader {
        pub(in crate::pipeline) fn new(replies: Vec<Reply>) -> Arc<Self> {
            Self::named("reader", replies)
        }

        fn named(name: &str, replies: Vec<Reply>) -> Arc<Self> {
            let about = About { name: name.into(), remote: true };
            Arc::new(Self { about, replies: Mutex::new(replies.into()), batches: Mutex::default() })
        }

        pub(in crate::pipeline) fn batches(&self) -> Vec<Vec<String>> {
            self.batches.lock().unwrap().clone()
        }

        fn sizes(&self) -> Vec<usize> {
            self.batches().iter().map(Vec::len).collect()
        }
    }

    impl Engine for Reader {
        fn about(&self) -> &About {
            &self.about
        }
    }

    impl EmbeddingEngine for Reader {
        fn embed(&self, texts: &[&str], stop: &Stop) -> Result<Vec<Vec<f32>>, EngineError> {
            let reply = self.replies.lock().unwrap().pop_front().unwrap_or(Reply::Embed);
            if let Reply::Hold { called, go } = &reply {
                called.send(()).unwrap();
                let _ = go.recv();
            }
            self.batches.lock().unwrap().push(texts.iter().map(|text| (*text).to_owned()).collect());
            let vector = |text: &&str| vec![1.0, text.len() as f32, text.bytes().map(f32::from).sum()];
            match reply {
                Reply::Embed | Reply::Hold { .. } if stop.stopped() => Err(EngineError::Stopped),
                Reply::Embed | Reply::Hold { .. } => Ok(texts.iter().map(vector).collect()),
                Reply::Malformed => Ok(Vec::new()),
                Reply::Fail => Err(EngineError::Failed),
                Reply::Unavailable => Err(EngineError::Unavailable),
                Reply::Stopped => Err(EngineError::Stopped),
                Reply::Panic => panic!("a faulty engine"),
            }
        }
    }

    // Writes minutes that say nothing, once it has been unavailable as many times as told.
    struct Pen {
        about: About,
        unavailable: Mutex<u32>,
    }

    impl Engine for Pen {
        fn about(&self) -> &About {
            &self.about
        }
    }

    impl TextEngine for Pen {
        fn window(&self) -> Window {
            Window { context: 4_096, reply: 1_024 }
        }

        fn tokens(&self, text: &str) -> usize {
            text.len().div_ceil(3)
        }

        fn complete(&self, _: &str, _: &str, _: &Stop) -> Result<String, EngineError> {
            let mut unavailable = self.unavailable.lock().unwrap();
            if *unavailable > 0 {
                *unavailable -= 1;
                return Err(EngineError::Unavailable);
            }
            Ok("SUMMARY: Point budget.\nDECISION: -\nACTION: -".into())
        }
    }

    pub(in crate::pipeline) fn held() -> (Reply, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let ((called, calling), (going, go)) = (mpsc::channel(), mpsc::channel());
        (Reply::Hold { called, go }, calling, going)
    }

    fn spawn(library: &Arc<Library>, reader: &Arc<Reader>) -> Pipeline {
        let engines = Engines::quiet(Catalogue::new(vec![], vec![], vec![reader.clone()]));
        Pipeline::spawn(library.clone(), engines, |_| {}).unwrap()
    }

    // Heard whole `minute` after nine, a passage a line: two lines are longer than one passage.
    pub(in crate::pipeline) fn said(name: &str, minute: i64, lines: u64) -> Meeting {
        let said = |at: u64| line(at * 60_000, &format!("Point {at} : {}", ["budget"; 50].join(" ")));
        let started_at = utc_datetime!(2026-12-15 9:00) + Duration::minutes(minute);
        Meeting { started_at, transcript: (0..lines).map(said).collect(), ..meeting(name) }
    }

    // Received from the device that recorded it, as the link brings it.
    pub(in crate::pipeline) fn received(library: &Library, meeting: &Meeting) -> MeetingId {
        library.receive(Document::Meeting(meeting.clone()), &Origin::first_sync()).unwrap();
        meeting.id.clone()
    }

    pub(in crate::pipeline) fn searches(folder: &TempDir) -> Vec<String> {
        let names =
            fs::read_dir(folder.path()).unwrap().filter_map(|entry| entry.unwrap().file_name().into_string().ok());
        let mut searches: Vec<String> = names.filter(|name| name.ends_with(".search")).collect();
        searches.sort();
        searches
    }

    pub(in crate::pipeline) fn tag(library: &Library, meeting: &MeetingId) -> String {
        search::tag(&library.meeting(meeting).unwrap(), "reader")
    }

    #[test]
    fn the_search_comes_after_every_other_work() {
        let (one, two) = (id("recorded-1"), id("recorded-2"));
        let owed = [
            Job::Transcribe(two.clone()),
            Job::Write(one.clone()),
            Job::Index(two.clone(), "0a".into()),
            Job::Index(one, "0b".into()),
        ];
        let none = |_: &MeetingId| false;
        let all = Able { hear: true, write: true, embed: true };
        assert_eq!(next(&owed, None, none, all), Some(owed[0].clone()));
        let only = Able { hear: false, write: false, embed: true };
        assert_eq!(next(&owed, None, none, only), Some(owed[2].clone()), "the latest first");
        assert_eq!(next(&owed, None, |meeting| *meeting == two, only), Some(owed[3].clone()), "one at rest is skipped");
        assert_eq!(next(&owed, None, none, Able { embed: false, ..only }), None, "no engine to make vectors with");
    }

    #[test]
    fn a_meeting_heard_whole_is_indexed_a_batch_a_call() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = received(&library, &said("recorded-1", 0, 33));
        let reader = Reader::new(vec![]);
        spawn(&library, &reader).settled();
        assert_eq!(reader.sizes(), [16, 16, 1]);
        let tag = tag(&library, &meeting);
        assert_eq!(searches(&folder), [format!("recorded-1.{tag}.search")]);
        let index = library.search(&meeting, &tag).unwrap();
        let passages = search::passages(&library.meeting(&meeting).unwrap());
        assert_eq!((index.engine(), index.passages()), ("reader", passages.as_slice()));
        // Sealed: neither JSON nor a word of the meeting.
        let bytes = fs::read(folder.path().join(&searches(&folder)[0])).unwrap();
        assert!(!bytes.starts_with(b"{") && !bytes.windows(6).any(|window| window == b"budget"));
    }

    #[test]
    fn a_meeting_indexed_is_indexed_again_only_for_another_engine() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        received(&library, &said("recorded-1", 0, 3));
        spawn(&library, &Reader::new(vec![])).settled();
        drop(library);
        let (_, library) = open(&folder);
        let again = Reader::new(vec![]);
        let pipeline = spawn(&library, &again);
        pipeline.changed();
        pipeline.settled();
        assert!(again.sizes().is_empty());
        drop(pipeline);
        let other = Reader::named("other", vec![]);
        spawn(&library, &other).settled();
        assert_eq!(other.sizes(), [3], "the vectors of another engine are not this one's");
        assert_eq!(searches(&folder).len(), 1, "in place of the file of before");
    }

    #[test]
    fn a_meeting_that_says_nothing_costs_a_file_and_no_call() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        received(&library, &meeting("recorded-1"));
        let reader = Reader::new(vec![]);
        let pipeline = spawn(&library, &reader);
        pipeline.settled();
        pipeline.changed();
        pipeline.settled();
        assert_eq!((reader.sizes().len(), searches(&folder).len()), (0, 1));
    }

    #[test]
    fn a_line_retyped_makes_its_passage_again_and_no_other() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = received(&library, &said("recorded-1", 0, 3));
        let reader = Reader::new(vec![]);
        let pipeline = spawn(&library, &reader);
        pipeline.settled();
        let before = searches(&folder);
        let edit = Edit::RetypeLine { at_ms: 60_000, text: Some("Le budget reste à zéro.".into()) };
        library.apply(Change::Edit { meeting: meeting.clone(), edit });
        pipeline.changed();
        pipeline.settled();
        // Short now, the line joins the passage before it: that one alone is made again.
        assert_eq!(reader.sizes(), [3, 1]);
        assert!(reader.batches()[1][0].ends_with("budget Le budget reste à zéro."));
        assert_eq!(searches(&folder), [format!("recorded-1.{}.search", tag(&library, &meeting))]);
        assert_ne!(searches(&folder), before);
    }

    #[test]
    fn a_meeting_the_link_brings_with_other_lines_is_indexed_again() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let heard = |count: u16, lines: u64| {
            let at = stamp(utc_datetime!(2026-12-15 10:00), count, "computer-1");
            Meeting { marks: marks(&[(key::RECORDING, mark(at, &[]))]), ..said("recorded-1", 0, lines) }
        };
        let meeting = received(&library, &heard(0, 2));
        let reader = Reader::new(vec![]);
        let pipeline = spawn(&library, &reader);
        pipeline.settled();
        received(&library, &heard(1, 3));
        pipeline.changed();
        pipeline.settled();
        assert_eq!(reader.sizes(), [2, 1]);
        assert_eq!(library.search(&meeting, &tag(&library, &meeting)).unwrap().passages().len(), 3);
        assert_eq!(searches(&folder).len(), 1);
    }

    #[test]
    fn nothing_is_indexed_without_a_key() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("recorded-1.notitia");
        fs::write(file, format::encode(&said("recorded-1", 0, 2)).unwrap()).unwrap();
        let library = Library::open_at(folder.path().into(), None, Arc::new(Told::default()), Box::new(|| NOW));
        let library = Arc::new(library.unwrap());
        let reader = Reader::new(vec![]);
        let pipeline = spawn(&library, &reader);
        pipeline.changed();
        pipeline.settled();
        assert_eq!((reader.sizes().len(), searches(&folder).len()), (0, 0));
    }

    #[test]
    fn a_file_that_cannot_be_written_asks_the_engine_once() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = received(&library, &said("recorded-1", 0, 2));
        // A folder holds the name of the draft: no system writes the file.
        fs::create_dir(folder.path().join(format!("recorded-1.{}.search.tmp", tag(&library, &meeting)))).unwrap();
        let reader = Reader::new(vec![]);
        let pipeline = spawn(&library, &reader);
        pipeline.settled();
        pipeline.changed();
        pipeline.offered();
        pipeline.settled();
        assert_eq!((reader.sizes(), searches(&folder).len()), (vec![2], 0));
    }

    #[test]
    fn a_meeting_deleted_while_indexed_leaves_no_file() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = received(&library, &said("recorded-1", 0, 33));
        let (hold, calling, go) = held();
        let reader = Reader::new(vec![hold]);
        let pipeline = spawn(&library, &reader);
        calling.recv().unwrap();
        pipeline.forget(std::slice::from_ref(&meeting));
        library.apply(Change::Delete { meetings: vec![meeting] });
        go.send(()).unwrap();
        pipeline.settled();
        assert_eq!((reader.sizes(), searches(&folder).len()), (vec![16], 0));
    }

    #[test]
    fn a_meeting_in_the_trash_is_indexed_once_restored() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = received(&library, &said("recorded-1", 0, 2));
        library.organise(Organise::Trash { meetings: vec![meeting.clone()] }).unwrap();
        let reader = Reader::new(vec![]);
        let pipeline = spawn(&library, &reader);
        pipeline.settled();
        assert!(reader.sizes().is_empty());
        library.organise(Organise::Restore { meetings: vec![meeting] }).unwrap();
        pipeline.changed();
        pipeline.settled();
        assert_eq!((reader.sizes(), searches(&folder).len()), (vec![2], 1));
    }

    #[test]
    fn an_engine_not_available_waits_for_the_next_offer_and_takes_up_where_it_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        received(&library, &said("recorded-1", 0, 33));
        let reader = Reader::new(vec![Reply::Embed, Reply::Unavailable]);
        let pipeline = spawn(&library, &reader);
        pipeline.settled();
        pipeline.changed();
        pipeline.settled();
        assert_eq!(reader.sizes(), [16, 16]);
        pipeline.offered();
        pipeline.settled();
        assert_eq!(reader.sizes(), [16, 16, 16, 1]);
        assert_eq!(reader.batches()[2], reader.batches()[1]);
        assert_eq!(searches(&folder).len(), 1);
    }

    #[test]
    fn a_search_that_fails_holds_back_nothing_else_of_its_meeting() {
        let folder = tempfile::tempdir().unwrap();
        let owed =
            Meeting { recorded_on: Some("phone-1".into()), minutes: MinutesState::Writing, ..said("recorded-1", 0, 2) };
        crate::library::testing::write(folder.path(), 1, "phone-1", std::slice::from_ref(&owed));
        let (_, library) = open(&folder);
        let pen = Arc::new(Pen { about: About { name: "pen".into(), remote: true }, unavailable: Mutex::new(1) });
        let reader = Reader::new(vec![Reply::Fail]);
        let engines = Engines::quiet(Catalogue::new(vec![], vec![pen], vec![reader.clone()]));
        let pipeline = Pipeline::spawn(library.clone(), engines, |_| {}).unwrap();
        pipeline.settled();
        assert_eq!(reader.sizes(), [2], "the search, while the writer is not available");
        pipeline.offered();
        pipeline.settled();
        let minutes = library.meeting(&owed.id).unwrap().minutes;
        assert!(matches!(minutes, MinutesState::Written { .. }), "written once the writer is back");
        assert_eq!(reader.sizes(), [2], "its search waits for the next launch");
    }

    #[test]
    fn an_engine_that_fails_leaves_the_search_of_its_meeting_until_the_next_launch() {
        for reply in [Reply::Fail, Reply::Stopped, Reply::Malformed, Reply::Panic] {
            let folder = tempfile::tempdir().unwrap();
            let (_, library) = open(&folder);
            let (later, _) =
                (received(&library, &said("recorded-2", 30, 2)), received(&library, &said("recorded-1", 0, 2)));
            let reader = Reader::new(vec![reply]);
            let pipeline = spawn(&library, &reader);
            pipeline.settled();
            pipeline.changed();
            pipeline.offered();
            pipeline.settled();
            assert_eq!(reader.sizes(), [2, 2], "the meeting that failed once, then the other");
            assert_eq!(searches(&folder), [format!("recorded-1.{}.search", tag(&library, &id("recorded-1")))]);
            drop(pipeline);
            let again = Reader::new(vec![]);
            spawn(&library, &again).settled();
            assert_eq!((again.sizes(), searches(&folder).len()), (vec![2], 2));
            assert!(library.search(&later, &tag(&library, &later)).is_some());
        }
    }

    #[test]
    fn nothing_is_indexed_while_a_meeting_is_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        received(&library, &said("recorded-1", 0, 33));
        let (hold, calling, go) = held();
        let reader = Reader::new(vec![hold]);
        let pipeline = spawn(&library, &reader);
        calling.recv().unwrap();
        pipeline.waker().recorded(&recording(&id("recorded-9"), 1_000));
        go.send(()).unwrap();
        pipeline.settled();
        assert_eq!(reader.sizes(), [16]);
        pipeline.waker().recorded(&State::Idle);
        pipeline.settled();
        assert_eq!(reader.sizes(), [16, 16, 1], "what was made before is not made again");
        assert_eq!(searches(&folder).len(), 1);
    }
}
