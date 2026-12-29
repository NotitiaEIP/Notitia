use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use super::{
    About, Engine, EngineError, Hint, LONGEST_CONTEXT, LONGEST_MS, SHORTEST_MS, SHORTEST_PROMPT, Segment, SpeechEngine,
    Stop, TextEngine, Window, bounded,
};
use crate::audio::SAMPLES_PER_MS;
use crate::library::lock;

// The models the core runs itself, compiled into it: whisper.cpp hears (engine/whisper.rs), llama.cpp writes
// (engine/llama.rs). They run in the memory of the app, one at a time, on the pipeline's thread alone, and a fault in one
// ends the app with no error to catch: pipeline/guard.rs keeps that from happening twice.
// docs/adr/0018-modeles-du-coeur.md.

pub trait SpeechRuntime: Send + Sync {
    // As an offer names it: "whisper".
    fn name(&self) -> &'static str;

    // Of the library that runs the models: a model refused for taking the app down is tried again once it changes.
    fn version(&self) -> &'static str;

    // The longest sound one call takes, from SHORTEST_MS to LONGEST_MS.
    fn longest_ms(&self) -> u32;

    // Cheap, on any thread: whether the file is there, and looks like a model this runtime reads without ending the app.
    fn check(&self, path: &Path) -> Result<(), Refusal>;

    // Seconds and hundreds of megabytes, on the pipeline's thread. `stop` is read as often as the runtime can.
    fn load(&self, path: &Path, stop: &Stop) -> Result<Box<dyn SpeechModel>, Load>;
}

pub trait SpeechModel: Send {
    // As SpeechEngine::transcribe, the sound never longer than the runtime takes nor empty.
    fn transcribe(&mut self, sound: &[i16], hint: &Hint, stop: &Stop) -> Result<Vec<Segment>, EngineError>;
}

pub trait TextRuntime: Send + Sync {
    // As an offer names it: "llama".
    fn name(&self) -> &'static str;

    fn version(&self) -> &'static str;

    // What its models hold in one call: the memory of their cache is set aside when they load.
    fn window(&self) -> Window;

    fn check(&self, path: &Path) -> Result<(), Refusal>;

    fn load(&self, path: &Path, stop: &Stop) -> Result<Box<dyn TextModel>, Load>;
}

pub trait TextModel: Send {
    // With the tokenizer of the model: None for a text it cannot read.
    fn tokens(&mut self, text: &str) -> Option<usize>;

    // As TextEngine::complete.
    fn complete(&mut self, system: &str, prompt: &str, stop: &Stop) -> Result<String, EngineError>;
}

// Two cores are left to the app: the microphone and the encoder of the recorder must keep up while a meeting is heard
// live, or the recording is cut. Four at most until the phones are measured with more (docs/adr/0019-whisper.md).
#[cfg(feature = "whisper")]
pub(super) fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |cores| cores.get()).saturating_sub(2).clamp(1, 4)
}

// Why an engine of the core is not used. Told with the engines; carries no word of a meeting.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    // This core, or this processor, does not run it: the iPhone without whisper, a phone without the instructions.
    Unsupported,
    Missing,
    Unreadable,
    // Read, but not opened: the memory of the phone, most likely. Tried again with the next offer, never at each window,
    // which would read hundreds of megabytes for nothing.
    Failed,
    // It took the app down again and again (pipeline/guard.rs), until another file or another library.
    Crashed,
}

impl Refusal {
    const ALL: [Refusal; 5] =
        [Refusal::Unsupported, Refusal::Missing, Refusal::Unreadable, Refusal::Failed, Refusal::Crashed];
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Load {
    Refused(Refusal),
    // Asked to stop meanwhile, by a deleted meeting or a closing app: the file is not at fault.
    Stopped,
}

// The runtimes this build holds and this processor runs.
#[derive(Clone, Default)]
pub struct Runtimes {
    speech: Vec<Arc<dyn SpeechRuntime>>,
    text: Vec<Arc<dyn TextRuntime>>,
}

impl Runtimes {
    #[cfg_attr(not(feature = "whisper"), expect(unused_mut, reason = "filled by the runtimes this build holds"))]
    pub fn built_in() -> Self {
        let mut runtimes = Self::default();
        #[cfg(feature = "whisper")]
        if let Some(whisper) = super::whisper::Whisper::supported() {
            runtimes.speech.push(Arc::new(whisper));
        }
        #[cfg(feature = "llama")]
        if let Some(llama) = super::llama::Llama::supported() {
            runtimes.text.push(Arc::new(llama));
        }
        runtimes
    }

    #[cfg(test)]
    pub fn of(speech: Vec<Arc<dyn SpeechRuntime>>) -> Self {
        Self { speech, text: Vec::new() }
    }

    #[cfg(test)]
    pub fn writing(mut self, text: Vec<Arc<dyn TextRuntime>>) -> Self {
        self.text = text;
        self
    }

    #[cfg(test)]
    pub fn names(&self) -> Vec<&'static str> {
        let speech = self.speech.iter().map(|runtime| runtime.name());
        speech.chain(self.text.iter().map(|runtime| runtime.name())).collect()
    }

    fn speech(&self, name: &str) -> Option<&Arc<dyn SpeechRuntime>> {
        self.speech.iter().find(|runtime| runtime.name() == name)
    }

    fn text(&self, name: &str) -> Option<&Arc<dyn TextRuntime>> {
        self.text.iter().find(|runtime| runtime.name() == name)
    }
}

// The runtime of a model, of whatever kind.
#[derive(Clone)]
enum Runtime {
    Speech(Arc<dyn SpeechRuntime>),
    Text(Arc<dyn TextRuntime>),
}

impl Runtime {
    fn name(&self) -> &'static str {
        match self {
            Runtime::Speech(runtime) => runtime.name(),
            Runtime::Text(runtime) => runtime.name(),
        }
    }

    fn version(&self) -> &'static str {
        match self {
            Runtime::Speech(runtime) => runtime.version(),
            Runtime::Text(runtime) => runtime.version(),
        }
    }

    fn check(&self, path: &Path) -> Result<(), Refusal> {
        match self {
            Runtime::Speech(runtime) => runtime.check(path),
            Runtime::Text(runtime) => runtime.check(path),
        }
    }

    fn load(&self, path: &Path, stop: &Stop) -> Result<Loaded, Load> {
        match self {
            Runtime::Speech(runtime) => runtime.load(path, stop).map(Loaded::Speech),
            Runtime::Text(runtime) => runtime.load(path, stop).map(Loaded::Text),
        }
    }
}

// A model as its file was when offered, and by which build of the app: a file delivered again, a library updated, or
// an app updated is another model, and what the guard knew of the one before no longer holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Key {
    runtime: String,
    version: String,
    // Absent from a file written before it was part of the key: then like the key of no build that offers models now.
    #[serde(default)]
    build: String,
    // Its name, not its folder: an AppImage mounts the model the installer brought at another folder each launch, and
    // the same file there is the same model. Absent from a file written before, as the build is.
    #[serde(default)]
    file: String,
    bytes: u64,
    modified_ns: u64,
}

impl Key {
    // None for a file that is not there, or a path that names no file the core can find: a relative one names one
    // relative to wherever the app runs from.
    fn of(runtime: &Runtime, build: &str, path: &Path) -> Option<Self> {
        if !path.is_absolute() {
            return None;
        }
        let metadata = std::fs::metadata(path).ok()?;
        let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self {
            runtime: runtime.name().into(),
            version: runtime.version().into(),
            build: build.into(),
            file: path.file_name()?.to_str()?.into(),
            bytes: metadata.len(),
            modified_ns: u64::try_from(modified.as_nanos()).ok()?,
        })
    }
}

enum Loaded {
    Speech(Box<dyn SpeechModel>),
    Text(Box<dyn TextModel>),
}

// The one model of the core in memory, whatever the catalogue. The pipeline's thread alone takes it, for a whole call:
// an offer, on the app's thread, never waits for a transcription. Never locked with another lock, nor while the app is
// told.
#[derive(Default)]
pub struct Resident(Mutex<Option<(Key, Loaded)>>);

impl Resident {
    fn holds(&self, key: &Key) -> bool {
        lock(&self.0).as_ref().is_some_and(|(held, _)| held == key)
    }

    // Lets go of another model first: the peak of memory is the larger of the two, never their sum.
    fn load(&self, key: &Key, read: impl FnOnce() -> Result<Loaded, Load>) -> Result<(), Load> {
        let mut held = lock(&self.0);
        if held.as_ref().is_some_and(|(kept, _)| kept == key) {
            return Ok(());
        }
        *held = None;
        *held = Some((key.clone(), read()?));
        Ok(())
    }

    fn with<T>(&self, key: &Key, call: impl FnOnce(&mut Loaded) -> T) -> Option<T> {
        match &mut *lock(&self.0) {
            Some((held, loaded)) if held == key => Some(call(loaded)),
            _ => None,
        }
    }

    // Unless it is one of the models `kept`: none lets go of whatever is held.
    pub fn keep_only(&self, kept: &[&Key]) {
        let mut held = lock(&self.0);
        if held.as_ref().is_some_and(|(key, _)| !kept.contains(&key)) {
            *held = None;
        }
    }
}

// What the engines of the core share, whatever the catalogue: the runtimes, the model in memory, and the models that
// took the app down.
#[derive(Default)]
pub struct Compiled {
    runtimes: Runtimes,
    pub resident: Resident,
    crashed: Mutex<HashSet<Key>>,
}

impl Compiled {
    pub fn new(runtimes: Runtimes) -> Self {
        Self { runtimes, ..Self::default() }
    }

    // From now on refused with any offer, until another file or another library.
    pub fn crash(&self, key: Key) {
        lock(&self.crashed).insert(key);
    }

    pub(super) fn has_crashed(&self, key: &Key) -> bool {
        lock(&self.crashed).contains(key)
    }

    // An engine of the core for this entry of an offer. None when this core does not run it. What a glance at its file
    // tells is told with the offer itself, not at the first meeting.
    pub(super) fn speech(
        self: &Arc<Self>,
        name: String,
        runtime: &str,
        path: &str,
        build: &str,
    ) -> Option<Arc<dyn SpeechEngine>> {
        let runtime = self.runtimes.speech(runtime)?.clone();
        let longest_ms = runtime.longest_ms().clamp(SHORTEST_MS, LONGEST_MS);
        let model = self.model(Runtime::Speech(runtime), path, build);
        Some(Arc::new(CompiledSpeech { about: About { name, remote: false }, model, longest_ms }))
    }

    pub(super) fn text(
        self: &Arc<Self>,
        name: String,
        runtime: &str,
        path: &str,
        build: &str,
    ) -> Option<Arc<dyn TextEngine>> {
        let runtime = self.runtimes.text(runtime)?.clone();
        // A window no draft could use is the runtime's fault, refused here rather than at the first meeting.
        let window = runtime.window();
        let room = window.context.checked_sub(window.reply).is_some_and(|room| room >= SHORTEST_PROMPT);
        let held = room && window.reply > 0 && window.context <= LONGEST_CONTEXT;
        let model = self.model(Runtime::Text(runtime), path, build);
        if !held {
            model.refuse(Refusal::Unsupported);
        }
        Some(Arc::new(CompiledText { about: About { name, remote: false }, model, window }))
    }

    fn model(self: &Arc<Self>, runtime: Runtime, path: &str, build: &str) -> Model {
        let path = PathBuf::from(path);
        let key = Key::of(&runtime, build, &path);
        let checked = match &key {
            None => Err(Refusal::Missing),
            Some(key) if self.has_crashed(key) => Err(Refusal::Crashed),
            Some(_) => runtime.check(&path),
        };
        let model = Model { path, key, refused: AtomicU8::new(0), compiled: self.clone(), runtime };
        if let Err(why) = checked {
            model.refuse(why);
        }
        model
    }
}

// What an engine of the core knows of its model.
pub struct Model {
    path: PathBuf,
    // As the file was when offered: None for a file that was not there.
    key: Option<Key>,
    // 0, or 1 + the place of the refusal in Refusal::ALL.
    refused: AtomicU8,
    compiled: Arc<Compiled>,
    runtime: Runtime,
}

impl Model {
    pub fn key(&self) -> Option<&Key> {
        self.key.as_ref()
    }

    pub fn refused(&self) -> Option<Refusal> {
        let at = usize::from(self.refused.load(Ordering::Acquire));
        at.checked_sub(1).and_then(|at| Refusal::ALL.get(at)).copied()
    }

    // For the life of this catalogue: the next offer looks again.
    pub fn refuse(&self, why: Refusal) {
        let at = Refusal::ALL.iter().position(|refusal| *refusal == why).unwrap_or_default();
        self.refused.store(u8::try_from(at + 1).unwrap_or(u8::MAX), Ordering::Release);
    }

    pub fn loaded(&self) -> bool {
        self.key.as_ref().is_some_and(|key| self.compiled.resident.holds(key))
    }

    // On the pipeline's thread, under its guard: the only place a model is read.
    pub fn load(&self, stop: &Stop) -> Result<(), Load> {
        let key = self.key.as_ref().ok_or(Load::Refused(Refusal::Missing))?;
        self.compiled.resident.load(key, || self.runtime.load(&self.path, stop))
    }
}

struct CompiledSpeech {
    about: About,
    model: Model,
    longest_ms: u32,
}

impl Engine for CompiledSpeech {
    fn about(&self) -> &About {
        &self.about
    }

    fn model(&self) -> Option<&Model> {
        Some(&self.model)
    }
}

impl SpeechEngine for CompiledSpeech {
    fn longest_ms(&self) -> u32 {
        self.longest_ms
    }

    fn transcribe(&self, sound: &[i16], hint: &Hint, stop: &Stop) -> Result<Vec<Segment>, EngineError> {
        // As for an engine of the app: never more than the runtime takes, and no sound is nothing said.
        if sound.len() > self.longest_ms as usize * SAMPLES_PER_MS {
            return Err(EngineError::Failed);
        }
        if sound.is_empty() {
            return Ok(Vec::new());
        }
        if stop.stopped() {
            return Err(EngineError::Stopped);
        }
        // Loaded by the pipeline first, under its guard: a model not loaded is never loaded here, where a crash would
        // be counted against a window rather than the model.
        let key = self.model.key.as_ref().ok_or(EngineError::Failed)?;
        let heard = self.model.compiled.resident.with(key, |loaded| match loaded {
            Loaded::Speech(model) => model.transcribe(sound, hint, stop),
            Loaded::Text(_) => Err(EngineError::Failed),
        });
        let segments = heard.ok_or(EngineError::Failed)??;
        let end = (sound.len() / SAMPLES_PER_MS) as u64;
        Ok(bounded(segments.into_iter().map(|said| (u64::from(said.from_ms), u64::from(said.to_ms), said.text)), end))
    }
}

struct CompiledText {
    about: About,
    model: Model,
    window: Window,
}

impl Engine for CompiledText {
    fn about(&self) -> &About {
        &self.about
    }

    fn model(&self) -> Option<&Model> {
        Some(&self.model)
    }
}

impl TextEngine for CompiledText {
    fn window(&self) -> Window {
        self.window
    }

    // Counted by the model once the pipeline loaded it, as a draft is cut. Before, a token a byte: never fewer than
    // the model counts, and no call is made with a model not loaded anyway.
    fn tokens(&self, text: &str) -> usize {
        let counted = self.model.key.as_ref().and_then(|key| {
            self.model.compiled.resident.with(key, |loaded| match loaded {
                Loaded::Text(model) => model.tokens(text),
                Loaded::Speech(_) => None,
            })
        });
        counted.flatten().unwrap_or(text.len())
    }

    fn complete(&self, system: &str, prompt: &str, stop: &Stop) -> Result<String, EngineError> {
        if stop.stopped() {
            return Err(EngineError::Stopped);
        }
        // Loaded by the pipeline first, under its guard, as for a model that hears.
        let key = self.model.key.as_ref().ok_or(EngineError::Failed)?;
        let written = self.model.compiled.resident.with(key, |loaded| match loaded {
            Loaded::Text(model) => model.complete(system, prompt, stop),
            Loaded::Speech(_) => Err(EngineError::Failed),
        });
        written.ok_or(EngineError::Failed)?
    }
}

#[cfg(test)]
pub mod testing {
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicUsize;

    use super::*;

    // What one call of a fake model does.
    pub enum Heard {
        Said,
        Fail,
        Panic,
        // Ends the process, as an abort of a C++ library does: only in a child process of a test.
        Abort,
        // Says it was called, then waits for the test.
        Hold { called: std::sync::mpsc::Sender<()>, go: std::sync::mpsc::Receiver<()> },
    }

    // A runtime of the tests: its models say how long the sound was, and count how many of them are alive at once.
    #[derive(Default)]
    pub struct Fake {
        pub loads: AtomicUsize,
        pub alive: Arc<AtomicUsize>,
        pub most_alive: Arc<AtomicUsize>,
        // One a load, then a model once they run out.
        pub opening: Mutex<VecDeque<Result<(), Load>>>,
        // One a call, then Said.
        pub heard: Arc<Mutex<VecDeque<Heard>>>,
        pub calls: Arc<AtomicUsize>,
        pub version: &'static str,
        pub name: &'static str,
    }

    impl Fake {
        pub fn new() -> Arc<Self> {
            Self::named("fake")
        }

        // As the example offer names its runtime.
        pub fn named(name: &'static str) -> Arc<Self> {
            Arc::new(Self { version: "1", name, ..Self::default() })
        }

        pub fn hearing(heard: Vec<Heard>) -> Arc<Self> {
            let fake = Self::new();
            fake.heard.lock().unwrap().extend(heard);
            fake
        }
    }

    struct FakeModel {
        alive: Arc<AtomicUsize>,
        heard: Arc<Mutex<VecDeque<Heard>>>,
        calls: Arc<AtomicUsize>,
    }

    impl Drop for FakeModel {
        fn drop(&mut self) {
            self.alive.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl SpeechModel for FakeModel {
        fn transcribe(&mut self, sound: &[i16], _: &Hint, stop: &Stop) -> Result<Vec<Segment>, EngineError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let next = self.heard.lock().unwrap().pop_front().unwrap_or(Heard::Said);
            if let Heard::Hold { called, go } = &next {
                called.send(()).unwrap();
                let _ = go.recv();
            }
            if stop.stopped() {
                return Err(EngineError::Stopped);
            }
            let to_ms = (sound.len() / SAMPLES_PER_MS) as u32;
            match next {
                Heard::Said | Heard::Hold { .. } => {
                    Ok(vec![Segment { from_ms: 0, to_ms, text: format!("{} samples.", sound.len()) }])
                }
                Heard::Fail => Err(EngineError::Failed),
                Heard::Panic => panic!("a faulty model"),
                #[expect(clippy::disallowed_methods, reason = "what this fake is for")]
                Heard::Abort => std::process::abort(),
            }
        }
    }

    impl SpeechRuntime for Fake {
        fn name(&self) -> &'static str {
            self.name
        }

        fn version(&self) -> &'static str {
            self.version
        }

        fn longest_ms(&self) -> u32 {
            30_000
        }

        // A model of the tests is any file that says it is one.
        fn check(&self, path: &Path) -> Result<(), Refusal> {
            match std::fs::read(path) {
                Ok(bytes) if bytes.starts_with(b"model") => Ok(()),
                Ok(_) => Err(Refusal::Unreadable),
                Err(_) => Err(Refusal::Missing),
            }
        }

        fn load(&self, _: &Path, stop: &Stop) -> Result<Box<dyn SpeechModel>, Load> {
            self.loads.fetch_add(1, Ordering::SeqCst);
            self.opening.lock().unwrap().pop_front().unwrap_or(Ok(()))?;
            if stop.stopped() {
                return Err(Load::Stopped);
            }
            let alive = self.alive.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_alive.fetch_max(alive, Ordering::SeqCst);
            Ok(Box::new(FakeModel { alive: self.alive.clone(), heard: self.heard.clone(), calls: self.calls.clone() }))
        }
    }

    // A runtime of the tests that writes minutes of any prompt, and counts a token a word. Its models count as alive
    // with those of the runtime that hears beside it: one model at a time, whatever their kind.
    pub struct FakeText {
        pub loads: AtomicUsize,
        pub alive: Arc<AtomicUsize>,
        pub most_alive: Arc<AtomicUsize>,
        // One a call, then Said.
        pub written: Arc<Mutex<VecDeque<Heard>>>,
        pub calls: Arc<AtomicUsize>,
        pub window: Window,
    }

    impl FakeText {
        pub fn beside(ear: &Fake) -> Arc<Self> {
            Arc::new(Self {
                loads: AtomicUsize::new(0),
                alive: ear.alive.clone(),
                most_alive: ear.most_alive.clone(),
                written: Arc::default(),
                calls: Arc::default(),
                window: Window { context: 4_096, reply: 1_024 },
            })
        }
    }

    struct FakeWriter {
        alive: Arc<AtomicUsize>,
        written: Arc<Mutex<VecDeque<Heard>>>,
        calls: Arc<AtomicUsize>,
    }

    impl Drop for FakeWriter {
        fn drop(&mut self) {
            self.alive.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl TextModel for FakeWriter {
        fn tokens(&mut self, text: &str) -> Option<usize> {
            Some(text.split_whitespace().count())
        }

        fn complete(&mut self, _: &str, _: &str, stop: &Stop) -> Result<String, EngineError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let next = self.written.lock().unwrap().pop_front().unwrap_or(Heard::Said);
            if let Heard::Hold { called, go } = &next {
                called.send(()).unwrap();
                let _ = go.recv();
            }
            if stop.stopped() {
                return Err(EngineError::Stopped);
            }
            match next {
                Heard::Said | Heard::Hold { .. } => Ok("SUMMARY: Écrit dans le cœur.\nDECISION: -\nACTION: -".into()),
                Heard::Fail => Err(EngineError::Failed),
                Heard::Panic => panic!("a faulty model"),
                #[expect(clippy::disallowed_methods, reason = "what this fake is for")]
                Heard::Abort => std::process::abort(),
            }
        }
    }

    impl TextRuntime for FakeText {
        fn name(&self) -> &'static str {
            "fake-text"
        }

        fn version(&self) -> &'static str {
            "1"
        }

        fn window(&self) -> Window {
            self.window
        }

        fn check(&self, path: &Path) -> Result<(), Refusal> {
            Fake::new().check(path)
        }

        fn load(&self, _: &Path, stop: &Stop) -> Result<Box<dyn TextModel>, Load> {
            self.loads.fetch_add(1, Ordering::SeqCst);
            if stop.stopped() {
                return Err(Load::Stopped);
            }
            let alive = self.alive.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_alive.fetch_max(alive, Ordering::SeqCst);
            let (alive, written, calls) = (self.alive.clone(), self.written.clone(), self.calls.clone());
            Ok(Box::new(FakeWriter { alive, written, calls }))
        }
    }

    // An engine of the core that writes with this runtime, as an offer makes it.
    pub fn scribe(text: &Arc<FakeText>, model: &str) -> Arc<dyn TextEngine> {
        let compiled = Arc::new(Compiled::new(Runtimes::default().writing(vec![text.clone()])));
        compiled.text("scribe".into(), "fake-text", model, "1").unwrap()
    }

    // A file the fake runtime takes for a model.
    pub fn model_file(folder: &Path, name: &str) -> String {
        let path = folder.join(name);
        std::fs::write(&path, b"model").unwrap();
        path.to_str().unwrap().into()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn compiled(fake: &Arc<Fake>) -> Arc<Compiled> {
        Arc::new(Compiled::new(Runtimes::of(vec![fake.clone()])))
    }

    fn hint() -> Hint<'static> {
        Hint { language: "fr", previous: "" }
    }

    #[test]
    fn a_model_is_loaded_once_then_heard_and_its_segments_stay_in_the_window() {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let compiled = compiled(&fake);
        let engine = compiled.speech("ear".into(), "fake", &model_file(folder.path(), "ear.bin"), "1").unwrap();
        let model = engine.model().unwrap();
        assert_eq!((model.refused(), model.loaded()), (None, false));
        assert_eq!(engine.transcribe(&[1; 16_000], &hint(), &Stop::default()), Err(EngineError::Failed), "not loaded");
        model.load(&Stop::default()).unwrap();
        model.load(&Stop::default()).unwrap();
        assert_eq!(fake.loads.load(Ordering::SeqCst), 1);
        let heard = engine.transcribe(&[1; 16_000], &hint(), &Stop::default()).unwrap();
        assert_eq!(heard, vec![Segment { from_ms: 0, to_ms: 1_000, text: "16000 samples.".into() }]);
        assert_eq!(engine.transcribe(&[], &hint(), &Stop::default()), Ok(vec![]));
        assert_eq!(engine.transcribe(&vec![1; 30_001 * 16], &hint(), &Stop::default()), Err(EngineError::Failed));
        assert_eq!(engine.about(), &About { name: "ear".into(), remote: false });
    }

    #[test]
    fn what_a_glance_at_the_file_tells_is_known_when_offered() {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let compiled = compiled(&fake);
        let refused = |path: &str| compiled.speech("ear".into(), "fake", path, "1").unwrap().model().unwrap().refused();
        assert_eq!(refused(folder.path().join("none.bin").to_str().unwrap()), Some(Refusal::Missing));
        assert_eq!(refused("relative/ear.bin"), Some(Refusal::Missing), "names no file wherever the app runs");
        let junk = folder.path().join("junk.bin");
        std::fs::write(&junk, b"junk").unwrap();
        assert_eq!(refused(junk.to_str().unwrap()), Some(Refusal::Unreadable));
        let good = model_file(folder.path(), "ear.bin");
        assert_eq!(refused(&good), None);
        let key = compiled.speech("ear".into(), "fake", &good, "1").unwrap().model().unwrap().key().cloned().unwrap();
        compiled.crash(key);
        assert_eq!(refused(&good), Some(Refusal::Crashed));
        let updated = compiled.speech("ear".into(), "fake", &good, "2").unwrap();
        assert_eq!(updated.model().unwrap().refused(), None, "an app updated tries the same file again");
        assert!(compiled.speech("ear".into(), "llama", &good, "1").is_none(), "a runtime this core does not hold");
        assert_eq!(fake.loads.load(Ordering::SeqCst), 0, "nothing is read whole when offered");
    }

    #[test]
    fn the_same_file_in_another_folder_is_the_same_model_and_another_name_is_not() {
        let (here, there) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let compiled = compiled(&Fake::new());
        let key =
            |path: &str| compiled.speech("ear".into(), "fake", path, "1").unwrap().model().unwrap().key().cloned();
        let first = model_file(here.path(), "ear.bin");
        // As an AppImage mounts it at each launch: the same bytes, written at the same time, in another folder.
        let moved = model_file(there.path(), "ear.bin");
        let renamed = model_file(there.path(), "other.bin");
        let written = std::fs::metadata(&first).unwrap().modified().unwrap();
        for copy in [&moved, &renamed] {
            std::fs::File::options().write(true).open(copy).unwrap().set_modified(written).unwrap();
        }
        assert_eq!(key(&moved), key(&first));
        assert_ne!(key(&renamed), key(&first));
        compiled.crash(key(&first).unwrap());
        let refused = compiled.speech("ear".into(), "fake", &moved, "1").unwrap().model().unwrap().refused();
        assert_eq!(refused, Some(Refusal::Crashed), "what the guard knew follows the file");
    }

    #[test]
    fn a_key_written_with_its_folder_still_reads_and_matches_no_new_one() {
        let before = serde_json::json!({
            "runtime": "fake", "version": "1", "build": "1", "path": "/models/ear.bin", "bytes": 5, "modifiedNs": 1,
        });
        let key: Key = serde_json::from_value(before).unwrap();
        assert_eq!(key.file, "");
    }

    #[test]
    fn one_model_at_a_time_is_held_whatever_the_engines_and_the_same_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let compiled = compiled(&fake);
        let (a, b) = (model_file(folder.path(), "a.bin"), model_file(folder.path(), "b.bin"));
        let first = compiled.speech("a".into(), "fake", &a, "1").unwrap();
        let second = compiled.speech("b".into(), "fake", &b, "1").unwrap();
        // The same file offered again, as a new catalogue holds it.
        let again = compiled.speech("a again".into(), "fake", &a, "1").unwrap();
        for engine in [&first, &second, &first, &again] {
            engine.model().unwrap().load(&Stop::default()).unwrap();
        }
        assert_eq!(fake.loads.load(Ordering::SeqCst), 3, "the same file is not read again");
        assert_eq!(fake.most_alive.load(Ordering::SeqCst), 1);
        assert!(again.model().unwrap().loaded() && !second.model().unwrap().loaded());
        compiled.resident.keep_only(&[again.model().unwrap().key().unwrap()]);
        assert_eq!(fake.alive.load(Ordering::SeqCst), 1);
        compiled.resident.keep_only(&[second.model().unwrap().key().unwrap()]);
        assert_eq!(fake.alive.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_model_that_writes_is_loaded_then_counts_and_writes_and_holds_the_memory_alone() {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        let text = FakeText::beside(&fake);
        let compiled = Arc::new(Compiled::new(Runtimes::of(vec![fake.clone()]).writing(vec![text.clone()])));
        let ear = compiled.speech("ear".into(), "fake", &model_file(folder.path(), "ear.bin"), "1").unwrap();
        let scribe =
            compiled.text("scribe".into(), "fake-text", &model_file(folder.path(), "scribe.gguf"), "1").unwrap();
        assert!(compiled.text("scribe".into(), "fake", &model_file(folder.path(), "x.gguf"), "1").is_none());
        assert_eq!(scribe.window(), text.window);
        assert_eq!(scribe.tokens("trois mots là"), 14, "a token a byte before it is loaded");
        assert_eq!(scribe.complete("Tu écris.", "Réunion.", &Stop::default()), Err(EngineError::Failed), "not loaded");
        ear.model().unwrap().load(&Stop::default()).unwrap();
        scribe.model().unwrap().load(&Stop::default()).unwrap();
        assert!(scribe.model().unwrap().loaded() && !ear.model().unwrap().loaded());
        assert_eq!(fake.most_alive.load(Ordering::SeqCst), 1, "the model that hears went first");
        assert_eq!(scribe.tokens("trois mots là"), 3, "counted by the model");
        assert!(scribe.complete("Tu écris.", "Réunion.", &Stop::default()).unwrap().starts_with("SUMMARY: "));
        assert_eq!(ear.transcribe(&[1; 16_000], &hint(), &Stop::default()), Err(EngineError::Failed), "not its model");
        compiled.resident.keep_only(&[ear.model().unwrap().key().unwrap(), scribe.model().unwrap().key().unwrap()]);
        assert!(scribe.model().unwrap().loaded(), "either of the chosen stays");
    }

    #[test]
    fn a_runtime_that_writes_in_a_window_no_draft_uses_is_refused_when_offered() {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        for window in [Window { context: 1_500, reply: 512 }, Window { context: 4_096, reply: 0 }] {
            let text = Arc::new(FakeText { window, ..Arc::into_inner(FakeText::beside(&fake)).unwrap() });
            let compiled = Arc::new(Compiled::new(Runtimes::default().writing(vec![text])));
            let scribe =
                compiled.text("scribe".into(), "fake-text", &model_file(folder.path(), "s.gguf"), "1").unwrap();
            assert_eq!(scribe.model().unwrap().refused(), Some(Refusal::Unsupported), "{window:?}");
        }
    }

    #[test]
    fn a_load_that_fails_or_is_stopped_holds_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let fake = Fake::new();
        fake.opening.lock().unwrap().extend([Err(Load::Refused(Refusal::Unreadable)), Err(Load::Stopped)]);
        let compiled = compiled(&fake);
        let engine = compiled.speech("ear".into(), "fake", &model_file(folder.path(), "ear.bin"), "1").unwrap();
        let model = engine.model().unwrap();
        assert_eq!(model.load(&Stop::default()), Err(Load::Refused(Refusal::Unreadable)));
        assert_eq!(model.load(&Stop::default()), Err(Load::Stopped));
        assert!(!model.loaded());
        let stopped = Stop::default();
        stopped.stop();
        assert_eq!(model.load(&stopped), Err(Load::Stopped));
        assert_eq!(fake.alive.load(Ordering::SeqCst), 0);
    }

    #[test]
    #[cfg(feature = "whisper")]
    fn a_model_leaves_two_cores_to_the_app_and_takes_four_at_most() {
        assert!((1..=4).contains(&threads()));
    }

    #[test]
    fn a_refusal_reads_back_as_it_was_set() {
        let folder = tempfile::tempdir().unwrap();
        let compiled = compiled(&Fake::new());
        let engine = compiled.speech("ear".into(), "fake", &model_file(folder.path(), "ear.bin"), "1").unwrap();
        for why in Refusal::ALL {
            engine.model().unwrap().refuse(why);
            assert_eq!(engine.model().unwrap().refused(), Some(why));
        }
    }

    #[test]
    fn a_model_is_shared_by_the_threads_of_the_core() {
        fn shared<T: Send + Sync + ?Sized>() {}
        shared::<Compiled>();
        shared::<Model>();
        shared::<dyn SpeechRuntime>();
        shared::<dyn TextRuntime>();
    }
}
