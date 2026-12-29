use std::cell::RefCell;
use std::sync::Arc;
use std::thread;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::EngineError;
use crate::engine::compiled::Key;
use crate::library::Library;
use crate::meeting::MeetingId;

// A model of the core runs in the memory of the app: an abort of its library, an instruction the processor lacks or a
// lack of memory ends the app, with no error to catch. The pipeline would then take the same call up at each launch,
// and the app would never stay open. So before each call of a model of the core, the guard writes down what it is about
// to do, in the file `call`, and wipes it once the call returns: a launch that finds it knows the app died during that
// call. docs/adr/0018-modeles-du-coeur.md.

const VERSION: u32 = 1;

// A call that ended the app this many times is not made again: its window is written unheard, its minutes failed.
const STRIKES: u8 = 2;

// A model that ended the app this many times in a row, no window heard in between, is refused until another file or
// another library: a fault that does not hang on the sound would otherwise cost every window two crashes.
const BREAKER: u8 = 3;

// The calls and the models remembered: past this, the oldest go.
const KEPT: usize = 16;

// How the app's previous process ended, as the system tells it (Android's ApplicationExitInfo), given by the app at its
// launch. Without it, a death during a call is taken for a crash: the safe side, as a computer seldom kills its apps.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cause {
    Crash,
    // Killed for lack of memory: in the background, the system's doing; while a model loads, the model's.
    Memory,
    // Swiped away, updated, stopped: nobody's fault.
    Other,
}

// The edge is the key of a window, not its sound: from an edge, the windows are the same (ADR 0011, point 4), but a
// recording cut by the death of the app has lost its last seconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Call {
    Load { model: Key },
    Hear { model: Key, meeting: MeetingId, from_ms: u64 },
    // One call of the minutes of a meeting, whichever part: a draft is not kept across launches, so a crash takes it
    // up from its first part.
    Write { model: Key, meeting: MeetingId },
}

impl Call {
    fn model(&self) -> &Key {
        match self {
            Call::Load { model } | Call::Hear { model, .. } | Call::Write { model, .. } => model,
        }
    }

    fn value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    calling: Option<Value>,
    // As written, whatever their kind: a newer app's are kept as they are.
    #[serde(default)]
    calls: Vec<Struck<Value>>,
    #[serde(default)]
    models: Vec<Struck<Key>>,
}

#[derive(Serialize, Deserialize)]
struct Struck<T> {
    of: T,
    strikes: u8,
}

fn strikes<T: PartialEq>(list: &[Struck<T>], of: &T) -> u8 {
    list.iter().find(|struck| struck.of == *of).map_or(0, |struck| struck.strikes)
}

fn strike<T: PartialEq>(list: &mut Vec<Struck<T>>, of: T) -> u8 {
    let strikes = strikes(list, &of).saturating_add(1);
    list.retain(|struck| struck.of != of);
    list.push(Struck { of, strikes });
    // The oldest first: they are the least likely to come again.
    let over = list.len().saturating_sub(KEPT);
    list.drain(..over);
    strikes
}

pub struct Guard {
    library: Arc<Library>,
    // On the pipeline's thread alone.
    kept: RefCell<Kept>,
    // What was under way when the app last died, judged once.
    found: RefCell<Option<Value>>,
}

impl Guard {
    // A file damaged, unreadable or of another version is taken for none: the guard starts afresh.
    pub fn open(library: Arc<Library>) -> Self {
        let read = library.call().and_then(|bytes| serde_json::from_slice::<Kept>(&bytes).ok());
        let mut kept = read.filter(|kept| kept.version == VERSION).unwrap_or_default();
        let found = kept.calling.take();
        Self { library, kept: RefCell::new(kept), found: RefCell::new(found) }
    }

    // The models refused at the launches before this one.
    pub fn crashed(&self) -> Vec<Key> {
        let kept = self.kept.borrow();
        kept.models.iter().filter(|struck| struck.strikes >= BREAKER).map(|struck| struck.of.clone()).collect()
    }

    pub fn has_crashed(&self, model: &Key) -> bool {
        strikes(&self.kept.borrow().models, model) >= BREAKER
    }

    // The call the app died in, judged with the cause the app gives, or as a crash: once. The model it trips, if any.
    pub fn judge(&self, cause: Option<Cause>) -> Option<Key> {
        let found = self.found.borrow_mut().take()?;
        // A kind of a newer app: not this one's to judge.
        let call: Call = serde_json::from_value(found).ok()?;
        let cause = cause.unwrap_or(Cause::Crash);
        let tripped = {
            let mut kept = self.kept.borrow_mut();
            let (call_counts, model_counts) = match (&call, cause) {
                (_, Cause::Other) | (Call::Hear { .. } | Call::Write { .. }, Cause::Memory) => (false, false),
                (Call::Hear { .. } | Call::Write { .. }, Cause::Crash) => (true, true),
                (Call::Load { .. }, Cause::Crash | Cause::Memory) => (false, true),
            };
            if call_counts {
                strike(&mut kept.calls, call.value());
            }
            let model = call.model().clone();
            (model_counts && strike(&mut kept.models, model.clone()) >= BREAKER).then_some(model)
        };
        self.write();
        tripped
    }

    // Once it ended the app, or its model did: not to be made while a meeting is recorded, which a second crash would
    // cut.
    pub fn suspect(&self, call: &Call) -> bool {
        let kept = self.kept.borrow();
        strikes(&kept.calls, &call.value()) > 0 || strikes(&kept.models, call.model()) > 0
    }

    pub fn given_up(&self, call: &Call) -> bool {
        strikes(&self.kept.borrow().calls, &call.value()) >= STRIKES
    }

    // Its window written unheard, or its minutes failed: the call will not come again unless the user asks.
    pub fn forget(&self, call: &Call) {
        let value = call.value();
        self.kept.borrow_mut().calls.retain(|struck| struck.of != value);
        self.write();
    }

    // None when what is about to happen cannot be written down: the call is not made, never a risk taken blind.
    pub fn calling(&self, call: &Call) -> Option<Calling<'_>> {
        self.kept.borrow_mut().calling = Some(call.value());
        if self.write() {
            Some(Calling { guard: self, call: call.clone(), ended: false })
        } else {
            self.kept.borrow_mut().calling = None;
            None
        }
    }

    // Whether the file says what the guard holds. Without anything to say, no file.
    fn write(&self) -> bool {
        let kept = self.kept.borrow();
        if kept.calling.is_none() && kept.calls.is_empty() && kept.models.is_empty() {
            return self.library.forget_call().is_ok();
        }
        let written = self.rewrite(&kept);
        // A file that still says a call is under way would be judged a crash at the next launch, or a call judged
        // twice: none is better. What the guard counted stays here, and is written whole with the next call.
        if !written && kept.calling.is_none() {
            let _ = self.library.forget_call();
        }
        written
    }

    fn rewrite(&self, kept: &Kept) -> bool {
        let bytes = serde_json::to_vec(&Kept {
            version: VERSION,
            calling: kept.calling.clone(),
            calls: kept.calls.iter().map(|struck| Struck { of: struck.of.clone(), strikes: struck.strikes }).collect(),
            models: kept
                .models
                .iter()
                .map(|struck| Struck { of: struck.of.clone(), strikes: struck.strikes })
                .collect(),
        });
        bytes.is_ok_and(|bytes| self.library.keep_call(&bytes).is_ok())
    }
}

// A call of a model of the core under way: written down until it is dropped.
pub struct Calling<'a> {
    guard: &'a Guard,
    call: Call,
    ended: bool,
}

impl Calling<'_> {
    // How the call returned: heard, it clears the faults of the call and of its model; failed, its window is written
    // unheard and the call will not come again; stopped, it is made again.
    pub fn ended(mut self, heard: &Result<impl Sized, EngineError>, stopped: bool) {
        self.ended = true;
        let mut kept = self.guard.kept.borrow_mut();
        let value = self.call.value();
        match heard {
            _ if stopped => {}
            Ok(_) => {
                kept.calls.retain(|struck| struck.of != value);
                let model = self.call.model();
                kept.models.retain(|struck| struck.of != *model);
            }
            Err(EngineError::Stopped) => {}
            Err(EngineError::Failed | EngineError::Unavailable) => kept.calls.retain(|struck| struck.of != value),
        }
    }
}

impl Drop for Calling<'_> {
    fn drop(&mut self) {
        // A panic is no crash of the app, but the same fault: counted at once, as a launch would count it.
        if !self.ended && thread::panicking() {
            let mut kept = self.guard.kept.borrow_mut();
            if let Call::Hear { .. } | Call::Write { .. } = self.call {
                strike(&mut kept.calls, self.call.value());
            }
            strike(&mut kept.models, self.call.model().clone());
        }
        self.guard.kept.borrow_mut().calling = None;
        self.guard.write();
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;

    // What the file holds, read back as JSON.
    pub fn file(library: &Library) -> Option<Value> {
        library.call().map(|bytes| serde_json::from_slice(&bytes).unwrap())
    }

    // As an app that died during this call leaves the file.
    pub fn died_during(library: &Arc<Library>, call: &Call) {
        let guard = Guard::open(library.clone());
        std::mem::forget(guard.calling(call).unwrap());
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use serde_json::json;
    use tempfile::TempDir;

    use super::super::tests::{begin, open, recorded, recording, sentences, settles, transcript};
    use super::super::write::tests::owed;
    use super::super::{Caller, Guarded, Pipeline, Shared, Worker};
    use super::testing::{died_during, file};
    use super::*;
    use crate::engine::compiled::testing::{Fake, FakeText, Heard, model_file};
    use crate::engine::compiled::{Load, Refusal, Runtimes};
    use crate::engine::lent::testing::App;
    use crate::engine::lent::{Lender, Offer};
    use crate::engine::{Catalogue, Engines, Stop};
    use crate::library::lock;
    use crate::meeting::testing::id;
    use crate::meeting::{Change, MinutesState};
    use crate::recorder::State;

    // The engines of a session, a model of the fake runtime first, and every engines event as the app reads it.
    struct Session {
        engines: Arc<Engines>,
        told: Arc<Mutex<Vec<Value>>>,
        fake: Arc<Fake>,
    }

    impl Session {
        fn new(fake: &Arc<Fake>) -> Self {
            let told = Arc::new(Mutex::new(Vec::new()));
            let telling = told.clone();
            let engines = Arc::new(Engines::new(Runtimes::of(vec![fake.clone()]), move |catalogue: &Catalogue| {
                telling.lock().unwrap().push(serde_json::to_value(catalogue).unwrap());
            }));
            Self { engines, told, fake: fake.clone() }
        }

        // The model of the fake runtime, and behind it an ear of the app, as the gateway is in debug.
        fn offer(&self, model: &str) {
            let offer = json!([
                {"kind": "speech", "name": "model", "runtime": "fake", "model": model, "build": "1"},
                {"kind": "speech", "name": "gateway", "remote": true, "longestMs": 30_000},
            ]);
            let heard = json!({"type": "heard", "segments": [{"fromMs": 0, "toMs": 900, "text": "Par la gateway."}]});
            let heard = heard.to_string();
            let lender: Arc<dyn Lender> = App::answering(&[heard.as_str(); 8]);
            self.engines.offer(Offer::read(&offer.to_string()).unwrap(), &lender, || {});
        }

        fn chosen(&self) -> Value {
            self.told.lock().unwrap().last().unwrap()["speech"][0]["name"].clone()
        }

        fn refused(&self) -> Value {
            self.told.lock().unwrap().last().unwrap()["refused"].clone()
        }
    }

    fn hear_call(model: &Key, meeting: &str, from_ms: u64) -> Call {
        Call::Hear { model: model.clone(), meeting: id(meeting), from_ms }
    }

    // The key the fake runtime gives this file, as a catalogue holds it.
    fn key_of(session: &Session, model: &str) -> Key {
        session.offer(model);
        session.engines.current().models().next().unwrap().key().cloned().unwrap()
    }

    fn launch(folder: &TempDir, fake: &Arc<Fake>, model: &str) -> (Session, Pipeline, Arc<Library>) {
        let (_, library) = open(folder);
        let session = Session::new(fake);
        let pipeline = Pipeline::spawn(library.clone(), session.engines.clone(), |_| {}).unwrap();
        session.offer(model);
        pipeline.offered();
        (session, pipeline, library)
    }

    #[test]
    fn a_launch_judges_the_call_the_app_died_in_by_how_it_died() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let model = key_of(&Session::new(&Fake::new()), &model_file(folder.path(), "model.bin"));
        let (hear, load) = (hear_call(&model, "recorded-1", 0), Call::Load { model: model.clone() });
        let write = Call::Write { model: model.clone(), meeting: id("recorded-1") };
        // The call, the cause, then the faults counted against the call and against its model.
        let cases: [(&Call, Option<Cause>, u8, u8); 10] = [
            (&hear, Some(Cause::Crash), 1, 1),
            (&hear, None, 1, 1),
            (&hear, Some(Cause::Memory), 0, 0),
            (&hear, Some(Cause::Other), 0, 0),
            (&write, Some(Cause::Crash), 1, 1),
            (&write, Some(Cause::Memory), 0, 0),
            (&write, Some(Cause::Other), 0, 0),
            (&load, Some(Cause::Crash), 0, 1),
            (&load, Some(Cause::Memory), 0, 1),
            (&load, Some(Cause::Other), 0, 0),
        ];
        for (call, cause, faults, of_model) in cases {
            library.forget_call().unwrap();
            died_during(&library, call);
            let guard = Guard::open(library.clone());
            assert_eq!(guard.judge(cause), None);
            assert_eq!(guard.judge(Some(Cause::Crash)), None, "judged once");
            let kept = guard.kept.borrow();
            assert_eq!(
                (strikes(&kept.calls, &call.value()), strikes(&kept.models, &model)),
                (faults, of_model),
                "{call:?} {cause:?}"
            );
            assert!(kept.calling.is_none());
        }
    }

    #[test]
    fn a_model_that_ends_the_app_three_times_in_a_row_trips_and_a_window_heard_clears_its_faults() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let model = key_of(&Session::new(&Fake::new()), &model_file(folder.path(), "model.bin"));
        let tripped: Vec<Option<Key>> = (0..3)
            .map(|edge| {
                died_during(&library, &hear_call(&model, "recorded-1", edge * 10_000));
                Guard::open(library.clone()).judge(None)
            })
            .collect();
        assert_eq!(tripped, [None, None, Some(model.clone())]);
        assert_eq!(Guard::open(library.clone()).crashed(), std::slice::from_ref(&model), "kept for the next launches");

        library.forget_call().unwrap();
        for edge in 0..2 {
            died_during(&library, &hear_call(&model, "recorded-1", edge));
            Guard::open(library.clone()).judge(None);
        }
        let guard = Guard::open(library.clone());
        let heard = guard.calling(&hear_call(&model, "recorded-1", 5)).unwrap();
        heard.ended(&Ok::<(), EngineError>(()), false);
        assert!(!guard.suspect(&Call::Load { model: model.clone() }));
        assert_eq!(file(&library).unwrap()["models"], json!([]));
    }

    #[test]
    fn a_call_written_down_is_wiped_once_it_returns_and_a_panic_counts_as_a_crash() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let model = key_of(&Session::new(&Fake::new()), &model_file(folder.path(), "model.bin"));
        let guard = Guard::open(library.clone());
        let call = hear_call(&model, "recorded-1", 0);
        {
            let _calling = guard.calling(&call).unwrap();
            assert_eq!(file(&library).unwrap()["calling"], call.value());
        }
        assert_eq!(file(&library), None, "nothing to say, no file");
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _calling = guard.calling(&call).unwrap();
            panic!("a fault of the core during the call");
        }));
        assert!(panicked.is_err());
        let kept = file(&library).unwrap();
        assert_eq!((&kept["calls"][0]["strikes"], &kept["models"][0]["strikes"]), (&json!(1), &json!(1)));
        assert_eq!(kept["calling"], Value::Null);
        // Failed, it is not made again: the faults of its model stay, a window heard clears those.
        let failed = guard.calling(&call).unwrap();
        failed.ended(&Err::<(), _>(EngineError::Failed), false);
        drop(guard);
        assert_eq!(file(&library).unwrap()["calls"], json!([]));
    }

    #[test]
    fn a_file_damaged_is_none_and_the_calls_of_a_newer_app_are_kept_as_they_are() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        for damaged in ["", "{", "[]", "{\"version\":2,\"calls\":[]}", "{\"version\":1,\"models\":[{\"of\":1}]}"] {
            fs::write(folder.path().join("call"), damaged).unwrap();
            let guard = Guard::open(library.clone());
            assert_eq!((guard.crashed(), guard.judge(None)), (vec![], None), "{damaged}");
        }
        let newer = json!({"type": "embed", "model": "llama", "meeting": "recorded-1"});
        let kept = json!({"version": 1, "calling": newer, "calls": [{"of": newer, "strikes": 1}], "models": []});
        fs::write(folder.path().join("call"), kept.to_string()).unwrap();
        let guard = Guard::open(library.clone());
        assert_eq!(guard.judge(None), None, "not this app's to judge");
        let model = key_of(&Session::new(&Fake::new()), &model_file(folder.path(), "model.bin"));
        drop(guard.calling(&hear_call(&model, "recorded-2", 0)).unwrap());
        assert_eq!(file(&library).unwrap()["calls"], json!([{"of": newer, "strikes": 1}]));
    }

    #[test]
    fn the_calls_remembered_are_bounded_the_oldest_going_first() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let model = key_of(&Session::new(&Fake::new()), &model_file(folder.path(), "model.bin"));
        for edge in 0..20 {
            died_during(&library, &hear_call(&model, "recorded-1", edge));
            Guard::open(library.clone()).judge(Some(Cause::Crash));
        }
        let kept = file(&library).unwrap();
        let edges: Vec<u64> =
            kept["calls"].as_array().unwrap().iter().map(|call| call["of"]["fromMs"].as_u64().unwrap()).collect();
        assert_eq!(edges, (4..20).collect::<Vec<_>>());
    }

    #[test]
    fn a_guard_that_cannot_be_written_makes_no_call() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let model = key_of(&Session::new(&Fake::new()), &model_file(folder.path(), "model.bin"));
        // Where the file goes, a folder: nothing can be written there.
        fs::create_dir_all(folder.path().join("call").join("in")).unwrap();
        assert!(Guard::open(library.clone()).calling(&hear_call(&model, "recorded-1", 0)).is_none());

        let fake = Fake::new();
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        drop(library);
        let (_, pipeline, library) = launch(&folder, &fake, &model_file(folder.path(), "model.bin"));
        pipeline.settled();
        assert_eq!((fake.loads.load(Ordering::SeqCst), fake.calls.load(Ordering::SeqCst)), (0, 0));
        assert_eq!(library.meeting(&meeting).unwrap().transcribed_ms, Some(0), "aside until the next launch");
    }

    #[test]
    fn a_listener_that_panics_when_a_launch_refuses_a_model_does_not_end_the_pipeline() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        let path = model_file(folder.path(), "model.bin");
        let model = key_of(&Session::new(&Fake::new()), &path);
        for edge in [100, 200] {
            died_during(&library, &hear_call(&model, "recorded-1", edge));
            Guard::open(library.clone()).judge(Some(Cause::Crash));
        }
        // The third death, judged once the app says how it ended: the model is then refused, and the app told.
        died_during(&library, &hear_call(&model, "recorded-1", 300));
        drop(library);
        let (_, library) = open(&folder);
        let panicking = Arc::new(AtomicBool::new(false));
        let session = Session::new(&Fake::new());
        let (told, panics) = (session.told.clone(), panicking.clone());
        let engines = Arc::new(Engines::new(Runtimes::of(vec![session.fake.clone()]), move |catalogue: &Catalogue| {
            told.lock().unwrap().push(serde_json::to_value(catalogue).unwrap());
            assert!(!panics.swap(false, Ordering::AcqRel), "a fault of the app's listener");
        }));
        let session = Session { engines, ..session };
        let pipeline = Pipeline::spawn(library.clone(), session.engines.clone(), |_| {}).unwrap();
        session.offer(&path);
        panicking.store(true, Ordering::Release);
        pipeline.exited(Cause::Crash);
        // Settled, or its thread gone: a dead thread would never settle. At most 30 s.
        for _ in 0..3_000 {
            assert!(!pipeline.thread.as_ref().unwrap().is_finished(), "the pipeline's thread ended");
            let signal = lock(&pipeline.shared.signal);
            if signal.idle == Some(signal.generation) {
                break;
            }
            drop(signal);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!panicking.load(Ordering::Acquire), "told of the refusal");
        assert_eq!(session.refused(), json!([{"kind": "speech", "name": "model", "why": "crashed"}]));
        assert_eq!(transcript(&library, &meeting)[0].text.as_deref(), Some("Par la gateway."));
    }

    #[test]
    fn a_call_that_returns_on_a_full_disk_is_never_judged_a_crash_at_the_next_launch() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let model = key_of(&Session::new(&Fake::new()), &model_file(folder.path(), "model.bin"));
        // A fault counted before: the file has something to say once the call returns.
        died_during(&library, &hear_call(&model, "recorded-1", 0));
        let guard = Guard::open(library.clone());
        guard.judge(Some(Cause::Crash));
        let calling = guard.calling(&hear_call(&model, "recorded-1", 10_000)).unwrap();
        // Where the next write goes, a folder: as a full disk, nothing more can be written.
        fs::create_dir(folder.path().join("call.tmp")).unwrap();
        calling.ended(&Err::<(), _>(EngineError::Failed), false);
        assert_eq!(file(&library), None, "no file still saying a call is under way");
        assert!(guard.suspect(&hear_call(&model, "recorded-1", 0)), "what was counted stays in memory");
        assert_eq!(Guard::open(library.clone()).judge(None), None);
    }

    #[test]
    fn a_cause_said_after_the_turn_began_is_the_one_a_call_is_judged_by() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let session = Session::new(&Fake::new());
        let model = key_of(&session, &model_file(folder.path(), "model.bin"));
        let call = hear_call(&model, "recorded-1", 0);
        died_during(&library, &call);
        let shared = Arc::new(Shared::default());
        let worker = Worker::new(library.clone(), session.engines.clone(), shared.clone(), Box::new(|_| {}));
        // Said by the app once the thread had read the signal, and before the thread read the offer that followed.
        lock(&shared.signal).cause = Some(Cause::Other);
        let catalogue = session.engines.current();
        let hearing = |model: Key| hear_call(&model, "recorded-1", 0);
        let guarded = worker.guarded(catalogue.models().next().unwrap(), hearing, false, &Stop::default());
        assert!(matches!(guarded, Guarded::Go(_)));
        drop(guarded);
        assert!(!worker.guard.suspect(&call), "swiped away: nobody's fault");
    }

    #[test]
    fn one_load_hears_a_whole_recording_and_the_model_goes_once_nothing_is_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let (_, pipeline, library) = launch(&folder, &fake, &model_file(folder.path(), "model.bin"));
        let waker = pipeline.waker();
        waker.recorded(&recording(&id("recorded-1"), 0));
        let meeting = super::super::tests::begin(&library, "recorded-1", 0);
        let mut writer = library.record(&meeting, 1).unwrap();
        let sound = sentences(&[3_000, 3_000, 3_000, 3_000]);
        for (second, sound) in sound.chunks(16_000).enumerate() {
            crate::speech::testing::frames(sound).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
            waker.recorded(&recording(&meeting, (second as u64 + 1) * 1_000));
            pipeline.settled();
            assert!(fake.alive.load(Ordering::SeqCst) <= 1);
        }
        assert_eq!(fake.loads.load(Ordering::SeqCst), 1, "kept from one window to the next");
        writer.finish().unwrap();
        waker.recorded(&crate::recorder::State::Idle);
        pipeline.settled();
        assert_eq!(transcript(&library, &meeting).len(), 4);
        assert_eq!((fake.loads.load(Ordering::SeqCst), fake.alive.load(Ordering::SeqCst)), (1, 0), "given back");
    }

    #[test]
    fn a_model_taken_away_by_an_offer_gives_its_memory_back_at_the_next_step() {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let (_, library) = open(&folder);
        recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        let session = Session::new(&fake);
        let pipeline = Pipeline::spawn(library.clone(), session.engines.clone(), |_| {}).unwrap();
        // Another meeting recorded meanwhile: the model stays while one is, unless no engine of it is chosen.
        pipeline.waker().recorded(&recording(&id("recorded-9"), 1_000));
        session.offer(&model_file(folder.path(), "model.bin"));
        pipeline.offered();
        pipeline.settled();
        assert_eq!(fake.alive.load(Ordering::SeqCst), 1);
        let gateway = json!([{"kind": "speech", "name": "gateway", "remote": true, "longestMs": 30_000}]);
        let lender: Arc<dyn Lender> = App::answering(&[]);
        session.engines.offer(Offer::read(&gateway.to_string()).unwrap(), &lender, || {});
        pipeline.offered();
        pipeline.settled();
        assert_eq!(fake.alive.load(Ordering::SeqCst), 0);
        assert!(library.meeting(&id("recorded-1")).is_ok());
    }

    #[test]
    fn a_model_missing_or_unreadable_is_told_with_its_offer_and_one_failing_to_load_once_it_fails() {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let session = Session::new(&fake);
        session.offer(folder.path().join("none.bin").to_str().unwrap());
        assert_eq!(
            (session.chosen(), session.refused()),
            (json!("gateway"), json!([{"kind": "speech", "name": "model", "why": "missing"}]))
        );
        let junk = folder.path().join("junk.bin");
        fs::write(&junk, b"junk").unwrap();
        session.offer(junk.to_str().unwrap());
        assert_eq!(session.refused(), json!([{"kind": "speech", "name": "model", "why": "unreadable"}]));

        // Fine at a glance, refused once read whole: told, and never read again for this offer.
        fake.opening.lock().unwrap().push_back(Err(Load::Refused(Refusal::Unreadable)));
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let pipeline = Pipeline::spawn(library.clone(), session.engines.clone(), |_| {}).unwrap();
        session.offer(&model_file(folder.path(), "model.bin"));
        assert_eq!(session.refused(), json!([]));
        pipeline.offered();
        pipeline.settled();
        assert_eq!(
            (session.chosen(), session.refused()),
            (json!("gateway"), json!([{"kind": "speech", "name": "model", "why": "unreadable"}]))
        );
        assert_eq!(fake.loads.load(Ordering::SeqCst), 1);
        let lines: Vec<Option<String>> = transcript(&library, &meeting).into_iter().map(|line| line.text).collect();
        assert_eq!(lines, [Some("Par la gateway.".into()), Some("Par la gateway.".into())], "the next engine heard it");
        assert_eq!(session.fake.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_load_stopped_by_a_close_is_no_fault_of_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        fake.opening.lock().unwrap().push_back(Err(Load::Stopped));
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        drop(library);
        let (session, pipeline, library) = launch(&folder, &fake, &model_file(folder.path(), "model.bin"));
        pipeline.settled();
        assert_eq!(session.refused(), json!([]));
        pipeline.offered();
        pipeline.settled();
        assert_eq!(transcript(&library, &meeting).len(), 1);
        assert_eq!(file(&library), None, "no fault was counted");
    }

    // Closing the app while its model hears: the call is stopped and waited for, and the next launch finds no call to
    // judge, so a computer, which never says how its app last ended, counts no crash for it.
    #[test]
    fn a_close_during_a_call_of_a_model_of_the_core_counts_no_fault() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        drop(library);
        let ((called, calling), (go, going)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
        let fake = Fake::hearing(vec![Heard::Hold { called, go: going }]);
        let path = model_file(folder.path(), "model.bin");
        let (_session, pipeline, library) = launch(&folder, &fake, &path);
        calling.recv().unwrap();
        assert_eq!(file(&library).unwrap()["calling"]["type"], "hear", "written down while it hears");
        let shared = pipeline.shared.clone();
        // The model returns a while after the close stopped it: a close that did not wait for it would return first,
        // the call still written down.
        let returning = thread::spawn(move || {
            while !lock(&shared.call).as_ref().is_some_and(|(_, stop)| stop.stopped()) {
                thread::yield_now();
            }
            thread::sleep(std::time::Duration::from_millis(100));
            go.send(()).unwrap();
        });
        drop(pipeline);
        assert_eq!(file(&library), None, "a close is no crash");
        returning.join().unwrap();
        assert_eq!(library.meeting(&meeting).unwrap().transcribed_ms, Some(0), "nothing heard is kept");
        drop(library);

        let fake = Fake::new();
        let (_, pipeline, library) = launch(&folder, &fake, &path);
        pipeline.settled();
        assert!(transcript(&library, &meeting)[0].text.is_some(), "heard at the next launch");
        assert_eq!(file(&library), None);
    }

    #[test]
    fn a_window_that_ended_the_app_twice_is_written_unheard_and_a_model_three_times_is_refused_for_good() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let path = model_file(folder.path(), "model.bin");
        let model = key_of(&Session::new(&Fake::new()), &path);
        for _ in 0..2 {
            died_during(&library, &hear_call(&model, "recorded-1", 0));
            Guard::open(library.clone()).judge(Some(Cause::Crash));
        }
        drop(library);
        let fake = Fake::new();
        let (_, pipeline, library) = launch(&folder, &fake, &path);
        pipeline.settled();
        let lines: Vec<bool> = transcript(&library, &meeting).iter().map(|line| line.text.is_some()).collect();
        assert_eq!(lines, [false, true], "the first window unheard, the second heard");
        assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
        drop((pipeline, library));

        // Three deaths in a row with this model, no window heard in between: refused, told, and kept so.
        let (_, library) = open(&folder);
        let other = recorded(&library, "recorded-2", 30, &sentences(&[3_000]));
        for edge in [100, 200, 300] {
            died_during(&library, &hear_call(&model, "recorded-2", edge));
            Guard::open(library.clone()).judge(None);
        }
        drop(library);
        let fake = Fake::new();
        let (session, pipeline, library) = launch(&folder, &fake, &path);
        pipeline.settled();
        assert_eq!(
            (session.chosen(), session.refused()),
            (json!("gateway"), json!([{"kind": "speech", "name": "model", "why": "crashed"}]))
        );
        assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
        assert_eq!(transcript(&library, &other)[0].text.as_deref(), Some("Par la gateway."));
        drop((pipeline, library));
        let fake = Fake::new();
        let (session, _pipeline, _library) = launch(&folder, &fake, &path);
        assert_eq!(
            session.refused(),
            json!([{"kind": "speech", "name": "model", "why": "crashed"}]),
            "told with the next offer"
        );
    }

    #[test]
    fn an_app_killed_by_its_user_during_a_call_loses_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        let path = model_file(folder.path(), "model.bin");
        let model = key_of(&Session::new(&Fake::new()), &path);
        drop(library);
        for _ in 0..3 {
            let (_, library) = open(&folder);
            died_during(&library, &hear_call(&model, "recorded-1", 0));
            let fake = Fake::new();
            let session = Session::new(&fake);
            let pipeline = Pipeline::spawn(library.clone(), session.engines.clone(), |_| {}).unwrap();
            pipeline.exited(Cause::Other);
            pipeline.settled();
            assert_eq!(file(&library), None);
        }
        let fake = Fake::new();
        let (_, pipeline, library) = launch(&folder, &fake, &path);
        pipeline.settled();
        assert!(transcript(&library, &meeting)[0].text.is_some());
    }

    #[test]
    fn a_call_that_ended_the_app_is_not_made_while_a_meeting_is_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let backlog = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        let path = model_file(folder.path(), "model.bin");
        let model = key_of(&Session::new(&Fake::new()), &path);
        died_during(&library, &hear_call(&model, "recorded-1", 0));
        drop(library);
        let fake = Fake::new();
        let (_, library) = open(&folder);
        let session = Session::new(&fake);
        let pipeline = Pipeline::spawn(library.clone(), session.engines.clone(), |_| {}).unwrap();
        let waker = pipeline.waker();
        waker.recorded(&recording(&id("recorded-9"), 1_000));
        session.offer(&path);
        pipeline.offered();
        pipeline.settled();
        assert_eq!(
            (fake.loads.load(Ordering::SeqCst), library.meeting(&backlog).unwrap().transcribed_ms),
            (0, Some(0))
        );
        waker.recorded(&crate::recorder::State::Idle);
        pipeline.settled();
        assert_eq!(library.meeting(&backlog).unwrap().transcribed_ms, None, "heard once the recording stopped");
        assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_model_that_panics_sets_its_meeting_aside_counts_a_fault_and_is_read_again() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        drop(library);
        let fake = Fake::hearing(vec![Heard::Panic]);
        let path = model_file(folder.path(), "model.bin");
        let (_, pipeline, library) = launch(&folder, &fake, &path);
        pipeline.settled();
        assert_eq!(library.meeting(&meeting).unwrap().transcribed_ms, Some(0), "aside, nothing lost");
        assert_eq!(fake.alive.load(Ordering::SeqCst), 0, "its state no longer trusted");
        assert_eq!(file(&library).unwrap()["calls"][0]["strikes"], json!(1));
        drop((pipeline, library));
        let fake = Fake::new();
        let (_, pipeline, library) = launch(&folder, &fake, &path);
        pipeline.settled();
        assert!(transcript(&library, &meeting)[0].text.is_some());
        assert_eq!(file(&library), None, "heard, its faults are cleared");
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "how long an offer took")]
    fn an_offer_never_waits_for_a_model_that_hears() {
        let folder = tempfile::tempdir().unwrap();
        let ((called, calling), (go, going)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
        let fake = Fake::hearing(vec![Heard::Hold { called, go: going }]);
        let (_, library) = open(&folder);
        recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        drop(library);
        let path = model_file(folder.path(), "model.bin");
        let (session, pipeline, _library) = launch(&folder, &fake, &path);
        calling.recv().unwrap();
        let offering = std::time::Instant::now();
        session.offer(&path);
        let took = offering.elapsed();
        assert!(took < std::time::Duration::from_millis(500), "{took:?}");
        go.send(()).unwrap();
        pipeline.settled();
    }

    // Set for the test binary run again as the app, to the folder it opens.
    const AS_THE_APP: &str = "NOTITIA_DIE_IN";

    // One launch of the app, which plays `test` and dies in a call.
    #[expect(clippy::disallowed_types, reason = "the app that dies is another process")]
    fn dies(test: &str, folder: &TempDir) {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("pipeline::guard::tests::{test}")])
            .args(["--test-threads", "1", "--nocapture"])
            .env(AS_THE_APP, folder.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success(), "the app died");
    }

    // It ends with an abort in the middle of a window, twice. The third launch writes that window unheard and hears
    // the rest.
    #[test]
    fn an_app_that_dies_in_a_call_does_not_die_there_a_third_time() {
        if let Some(folder) = std::env::var_os(AS_THE_APP) {
            let path = std::path::PathBuf::from(folder);
            let (_, library) = super::super::tests::open_at(&path);
            let fake = Fake::hearing(vec![Heard::Abort]);
            let session = Session::new(&fake);
            let pipeline = Pipeline::spawn(library, session.engines.clone(), |_| {}).unwrap();
            session.offer(path.join("model.bin").to_str().unwrap());
            pipeline.offered();
            pipeline.settled();
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let path = model_file(folder.path(), "model.bin");
        drop(library);
        for _ in 0..2 {
            dies("an_app_that_dies_in_a_call_does_not_die_there_a_third_time", &folder);
        }
        let fake = Fake::new();
        let (_, pipeline, library) = launch(&folder, &fake, &path);
        pipeline.settled();
        let lines: Vec<bool> = transcript(&library, &meeting).iter().map(|line| line.text.is_some()).collect();
        assert_eq!(lines, [false, true]);
        assert_eq!(library.meeting(&meeting).unwrap().transcribed_ms, None);
    }

    // A model of the core that hears and one that writes, offered as the phone offers them. Their files written once:
    // written again, they would be other models.
    fn writing(folder: &Path) -> (Arc<Engines>, Arc<Fake>, Arc<FakeText>) {
        let fake = Fake::new();
        let text = FakeText::beside(&fake);
        let engines = Arc::new(Engines::new(Runtimes::of(vec![fake.clone()]).writing(vec![text.clone()]), |_| {}));
        let model = |name: &str| {
            let path = folder.join(name);
            if path.exists() { path.to_str().unwrap().to_owned() } else { model_file(folder, name) }
        };
        let (ear, scribe) = (model("ear.bin"), model("scribe.gguf"));
        let offer = json!([
            {"kind": "speech", "name": "ear", "runtime": "fake", "model": ear, "build": "1"},
            {"kind": "text", "name": "scribe", "runtime": "fake-text", "model": scribe, "build": "1"},
        ]);
        let lender: Arc<dyn Lender> = App::answering(&[]);
        engines.offer(Offer::read(&offer.to_string()).unwrap(), &lender, || {});
        (engines, fake, text)
    }

    fn summary(library: &Library, meeting: &MeetingId) -> Option<String> {
        match library.meeting(meeting).unwrap().minutes {
            MinutesState::Written { minutes } => Some(minutes.summary),
            _ => None,
        }
    }

    #[test]
    fn minutes_a_model_of_the_core_writes_wait_for_the_recording_to_end() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        let (engines, fake, text) = writing(folder.path());
        let pipeline = Arc::new(Pipeline::spawn(library.clone(), engines, |_| {}).unwrap());
        let waker = pipeline.waker();
        waker.recorded(&recording(&id("recorded-9"), 0));
        begin(&library, "recorded-9", 120);
        settles(&pipeline);
        let heard = library.meeting(&meeting).unwrap();
        assert_eq!((heard.transcribed_ms, heard.minutes), (None, MinutesState::Writing), "heard, not written");
        assert_eq!(text.loads.load(Ordering::SeqCst), 0);
        waker.recorded(&State::Idle);
        settles(&pipeline);
        assert_eq!(summary(&library, &meeting).as_deref(), Some("Écrit dans le cœur."));
        assert_eq!(fake.most_alive.load(Ordering::SeqCst), 1, "one model in memory at a time");
        assert_eq!(fake.alive.load(Ordering::SeqCst), 0, "and none once the work is done");
        assert_eq!(file(&library), None, "no call under way, no fault counted");
    }

    #[test]
    fn minutes_that_ended_the_app_twice_fail_and_are_written_again_when_asked() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        let (engines, _, _) = writing(folder.path());
        let scribe = engines.current().text().unwrap().model().unwrap().key().cloned().unwrap();
        for _ in 0..2 {
            died_during(&library, &Call::Write { model: scribe.clone(), meeting: meeting.clone() });
            Guard::open(library.clone()).judge(Some(Cause::Crash));
        }
        drop(library);
        let (_, library) = open(&folder);
        let (engines, _, text) = writing(folder.path());
        let pipeline = Arc::new(Pipeline::spawn(library.clone(), engines, |_| {}).unwrap());
        settles(&pipeline);
        assert_eq!(library.meeting(&meeting).unwrap().minutes, MinutesState::Failed);
        assert_eq!(text.calls.load(Ordering::SeqCst), 0, "not called a third time");
        assert!(library.change(Change::Rewrite { meeting: meeting.clone() }));
        pipeline.changed();
        settles(&pipeline);
        assert!(summary(&library, &meeting).is_some());
    }

    // Its first part is written at each launch, and says nothing of the second: the faults of the second still add up.
    #[test]
    fn an_app_that_dies_at_a_later_part_of_long_minutes_does_not_die_there_a_third_time() {
        if let Some(folder) = std::env::var_os(AS_THE_APP) {
            let path = std::path::PathBuf::from(folder);
            let (engines, _, text) = writing(&path);
            text.written.lock().unwrap().extend([Heard::Said, Heard::Abort]);
            let (_, library) = super::super::tests::open_at(&path);
            Pipeline::spawn(library, engines, |_| {}).unwrap().settled();
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let meeting = owed(&folder, "recorded-1", 30);
        writing(folder.path());
        for _ in 0..2 {
            dies("an_app_that_dies_at_a_later_part_of_long_minutes_does_not_die_there_a_third_time", &folder);
        }
        let (_, library) = open(&folder);
        let (engines, _, text) = writing(folder.path());
        let pipeline = Arc::new(Pipeline::spawn(library.clone(), engines, |_| {}).unwrap());
        settles(&pipeline);
        assert_eq!(library.meeting(&meeting).unwrap().minutes, MinutesState::Failed);
        assert_eq!(text.calls.load(Ordering::SeqCst), 0, "not called a third time");
        assert_eq!(file(&library).unwrap()["models"][0]["strikes"], json!(2), "one more and the model is refused");
        assert!(library.change(Change::Rewrite { meeting: meeting.clone() }));
        pipeline.changed();
        settles(&pipeline);
        assert!(summary(&library, &meeting).is_some());
        assert_eq!(text.calls.load(Ordering::SeqCst), 3, "two parts, then their summaries");
        assert_eq!(file(&library), None, "written to their end, they clear the faults");
    }

    #[test]
    fn a_recording_that_begins_stops_the_minutes_a_model_of_the_core_writes_and_gets_its_memory() {
        let folder = tempfile::tempdir().unwrap();
        let meeting = owed(&folder, "recorded-1", 30);
        let (_, library) = open(&folder);
        let (engines, fake, text) = writing(folder.path());
        let ((called, calling), (go, going)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
        text.written.lock().unwrap().extend([Heard::Said, Heard::Hold { called, go: going }]);
        let pipeline = Arc::new(Pipeline::spawn(library.clone(), engines, |_| {}).unwrap());
        calling.recv().unwrap();
        let waker = pipeline.waker();
        waker.recorded(&recording(&id("recorded-9"), 0));
        begin(&library, "recorded-9", 120);
        go.send(()).unwrap();
        settles(&pipeline);
        assert_eq!(library.meeting(&meeting).unwrap().minutes, MinutesState::Writing);
        assert_eq!(text.calls.load(Ordering::SeqCst), 2, "the second part was cut short, and no other begun");
        assert_eq!(fake.alive.load(Ordering::SeqCst), 0, "its memory is the recorder's");
        assert_eq!(file(&library), None, "no fault of the model");
        waker.recorded(&State::Idle);
        settles(&pipeline);
        assert!(summary(&library, &meeting).is_some());
        assert_eq!(
            text.calls.load(Ordering::SeqCst),
            4,
            "the second part again, then the summaries: the first is kept"
        );
    }

    // The turn read the signal before the recording began, and is about to call a model: the call stops itself.
    #[test]
    fn a_recording_that_begins_just_before_a_call_stops_only_the_minutes_of_a_model_of_the_core() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let shared = Arc::new(Shared::default());
        let worker = Worker::new(library, Engines::quiet(Catalogue::default()), shared.clone(), Box::new(|_| {}));
        assert!(!worker.calling(Caller::Scribe(id("recorded-1"))).stopped());
        lock(&shared.signal).held = Some(id("recorded-9"));
        assert!(worker.calling(Caller::Scribe(id("recorded-1"))).stopped());
        assert!(!worker.calling(Caller::Meeting(id("recorded-1"))).stopped(), "heard, or written by the app");
        assert!(!worker.calling(Caller::Question).stopped());
    }
}
