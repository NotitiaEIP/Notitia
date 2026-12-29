use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use crate::audio::AudioError;
use crate::engine::compiled::{Key, Load, Model, Refusal};
use crate::engine::{Catalogue, EngineError, Engines, Hint, SpeechEngine, Stop};
use crate::library::{Library, lock};
use crate::meeting::{Change, Meeting, MeetingId, MinutesState};
use crate::minutes::Draft;
use crate::recorder::State;
use crate::search::{Answer, Answering, Building, Question};
use crate::speech::{self, Next, Windows};

mod answer;
pub mod guard;
mod index;
mod write;

use answer::Asked;

use guard::{Call, Calling, Cause, Guard};

// What the core does with a meeting once it is heard: transcribe it, write its minutes and index it for the search,
// and before all of that answer the question the user asks. One thread, so one model in memory at a time, and one engine
// call a step: what is more awaited comes in between. docs/adr/0012-traitement.md, docs/adr/0013-compte-rendu.md,
// docs/adr/0023-recherche.md.

// The meetings are said in French until the app speaks another language: it will then give it with `start`.
const LANGUAGE: &str = "fr";

// The work left, found from the state of the meetings alone: a launch finds what a killed app left, and no queue is
// kept on the disk.
#[derive(Clone)]
#[cfg_attr(test, derive(Debug, PartialEq))]
enum Job {
    Transcribe(MeetingId),
    // Heard whole, its minutes owed.
    Write(MeetingId),
    // Heard whole, the search file of its text owed, under this tag (src/search.rs).
    Index(MeetingId, String),
}

impl Job {
    // What a meeting owes: its transcript first, then its minutes.
    fn owed(meeting: &Meeting) -> Option<Self> {
        if meeting.transcribed_ms.is_some() {
            Some(Job::Transcribe(meeting.id.clone()))
        } else if meeting.minutes == MinutesState::Writing {
            Some(Job::Write(meeting.id.clone()))
        } else {
            None
        }
    }

    fn meeting(&self) -> &MeetingId {
        match self {
            Job::Transcribe(meeting) | Job::Write(meeting) | Job::Index(meeting, _) => meeting,
        }
    }
}

// What the engines in force can do now.
#[derive(Clone, Copy)]
struct Able {
    hear: bool,
    write: bool,
    embed: bool,
}

// The most awaited first. `owed`: what the meetings kept owe, the latest first. The one being recorded comes before
// them, its text awaited as it is said (US-26). Then each meeting from the latest, the one just stopped (US-39), to its
// end: transcribed, then its minutes written. The search files last, which nobody waits for.
fn next(owed: &[Job], held: Option<&MeetingId>, resting: impl Fn(&MeetingId) -> bool, able: Able) -> Option<Job> {
    let doable = |job: &&Job| {
        let can = match job {
            Job::Transcribe(_) => able.hear,
            Job::Write(_) => able.write,
            Job::Index(..) => able.embed,
        };
        can && !resting(job.meeting())
    };
    let live = owed.iter().find(|job| matches!(job, Job::Transcribe(meeting) if Some(meeting) == held));
    live.into_iter().chain(owed).find(doable).cloned()
}

// What wakes the thread. Each wake moves the generation on: what rested at one is tried again at the next, so a wake
// that comes during a step is never lost, and nothing is tried twice in a row for nothing.
#[derive(Default)]
struct Signal {
    generation: u64,
    // Moved on by each offer of engines alone: an engine that said it was not available waits for the next.
    offers: u64,
    // The meeting the recorder holds, and the seconds it has recorded: its audio grows by whole seconds.
    held: Option<MeetingId>,
    seconds: u64,
    // How the app's previous process ended, as the app says it at launch: taken by the thread once.
    cause: Option<Cause>,
    closing: bool,
    // The generation at which the thread found nothing to do.
    idle: Option<u64>,
    // What the user last asked of the search, until the thread takes it.
    asking: Option<Asking>,
}

enum Asking {
    // In place of the question before.
    Ask(Question),
    // The question under way is no longer awaited.
    Stop,
}

// Whom an engine call is for: a delete stops the calls of its meetings, a question every call but the one it is, and a
// recording that begins the minutes a model of the core writes.
enum Caller {
    Meeting(MeetingId),
    Scribe(MeetingId),
    Question,
}

impl Caller {
    fn meeting(&self) -> Option<&MeetingId> {
        match self {
            Caller::Meeting(meeting) | Caller::Scribe(meeting) => Some(meeting),
            Caller::Question => None,
        }
    }
}

#[derive(Default)]
struct Shared {
    signal: Mutex<Signal>,
    woken: Condvar,
    // Deleted, for as long as the app runs. Held while an audio is open, so that whoever deletes waits for it.
    forgotten: Mutex<HashSet<MeetingId>>,
    // The engine call under way, to stop it.
    call: Mutex<Option<(Caller, Arc<Stop>)>>,
}

impl Shared {
    // `change` says whether the thread has something new to look at.
    fn wake(&self, change: impl FnOnce(&mut Signal) -> bool) {
        let mut signal = lock(&self.signal);
        if change(&mut signal) {
            signal.generation += 1;
            self.woken.notify_all();
        }
    }

    fn wait<'a>(&self, signal: MutexGuard<'a, Signal>) -> MutexGuard<'a, Signal> {
        self.woken.wait(signal).unwrap_or_else(PoisonError::into_inner)
    }
}

// Tells the pipeline what the recorder holds, from the recorder's thread. Never waits for the pipeline.
#[derive(Clone)]
pub struct Waker(Arc<Shared>);

impl Waker {
    pub fn recorded(&self, state: &State) {
        let progress = state.progress();
        let held = progress.and_then(|progress| progress.meeting.as_ref());
        let seconds = progress.map_or(0, |progress| progress.recorded_ms / 1_000);
        let mut begins = false;
        self.0.wake(|signal| {
            begins = signal.held.is_none() && held.is_some();
            let changed = signal.held.as_ref() != held || signal.seconds != seconds;
            if changed {
                (signal.held, signal.seconds) = (held.cloned(), seconds);
            }
            changed
        });
        if begins && let Some((Caller::Scribe(_), stop)) = &*lock(&self.0.call) {
            stop.stop();
        }
    }
}

// The one owner of the work on the meetings. Its state changes on its thread alone. The others only wake it.
pub struct Pipeline {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Pipeline {
    // The guard is read here, before the app can offer a model: one that took the app down before is refused at once.
    // `tell`: where a question is, from the thread.
    pub fn spawn(
        library: Arc<Library>,
        engines: Arc<Engines>,
        tell: impl Fn(&Answer) + Send + 'static,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let worker = Worker::new(library, engines, shared.clone(), Box::new(tell));
        let thread = thread::Builder::new().name("notitia-pipeline".into()).spawn(move || worker.run())?;
        Ok(Self { shared, thread: Some(thread) })
    }

    pub fn waker(&self) -> Waker {
        Waker(self.shared.clone())
    }

    // Other engines, or the same back: what waited for one goes on.
    pub fn offered(&self) {
        self.shared.wake(|signal| {
            signal.offers += 1;
            true
        });
    }

    // A meeting an app changed may owe what it did not: minutes asked again.
    pub fn changed(&self) {
        self.shared.wake(|_| true);
    }

    // The question of the user, in place of the one before. It goes before every other work, and the engine call under
    // way, whatever it is, stops to let it through: that call is made again after it (docs/adr/0023-recherche.md).
    pub(crate) fn ask(&self, question: Question) {
        // Held before the question is told: the thread cannot begin the call that answers it until the call under way is
        // stopped, or that stop would reach its own call and have it made twice.
        let call = lock(&self.shared.call);
        self.shared.wake(|signal| {
            signal.asking = Some(Asking::Ask(question));
            true
        });
        if let Some((_, stop)) = &*call {
            stop.stop();
        }
    }

    // The question under way is no longer awaited: nothing more is told of it.
    pub(crate) fn stop_search(&self) {
        self.shared.wake(|signal| {
            signal.asking = Some(Asking::Stop);
            true
        });
        if let Some((Caller::Question, stop)) = &*lock(&self.shared.call) {
            stop.stop();
        }
    }

    // How the app's previous process ended: before its first offer, so that the call it died in is judged by it.
    pub fn exited(&self, cause: Cause) {
        self.shared.wake(|signal| {
            signal.cause = Some(cause);
            true
        });
    }

    // Returns once no audio of these meetings is open, and stops the engine call under way on one of them: a system
    // that refuses to delete an open file (Windows) can then delete it, and nothing heard of it is kept.
    pub fn forget(&self, meetings: &[MeetingId]) {
        lock(&self.shared.forgotten).extend(meetings.iter().cloned());
        if let Some((caller, stop)) = &*lock(&self.shared.call)
            && caller.meeting().is_some_and(|meeting| meetings.contains(meeting))
        {
            stop.stop();
        }
    }

    // Returns once the thread holds no audio open: it opens one only under this lock, and none whose meeting is marked
    // erased, so whoever erases one after marking it deletes a file nobody reads.
    pub fn let_go(&self) {
        drop(lock(&self.shared.forgotten));
    }

    // Once the thread has done all it can for now.
    #[cfg(any(test, feature = "testing"))]
    pub fn settled(&self) {
        let mut signal = lock(&self.shared.signal);
        while !signal.closing && signal.idle != Some(signal.generation) {
            signal = self.shared.wait(signal);
        }
    }
}

impl Drop for Pipeline {
    // Waits for the engine call under way, stopped: an engine of the app can only be told once it returns. Nothing
    // is written after that, so another session may open the same folder.
    fn drop(&mut self) {
        self.shared.wake(|signal| {
            signal.closing = true;
            true
        });
        if let Some((_, stop)) = &*lock(&self.shared.call) {
            stop.stop();
        }
        // Dropped by its own listener, the thread cannot wait for itself: it ends once the listener returns.
        if let Some(thread) = self.thread.take().filter(|thread| thread.thread().id() != thread::current().id()) {
            let _ = thread.join();
        }
    }
}

// The windows of the meeting heard last, kept from one step to the next so that what was read is not read again:
// while it is recorded, a Wait leaves frames read that the next window needs.
struct Held {
    meeting: MeetingId,
    engine: String,
    longest_ms: u32,
    edge: u64,
    windows: Windows,
}

struct Worker {
    library: Arc<Library>,
    engines: Arc<Engines>,
    guard: Guard,
    // Waiting for the recording to stop: a call that ended the app before is not made while a meeting is recorded.
    deferred: HashSet<MeetingId>,
    shared: Arc<Shared>,
    // Taken out for a step, and put back only by a step that leaves them true to the meeting: a window taken from
    // them and not heard is never skipped.
    windows: Option<Held>,
    // The minutes being written, meeting by meeting: what a call wrote is not asked again while the app runs, whatever
    // came in between. Only of meetings that still owe them.
    drafts: HashMap<MeetingId, Draft>,
    // At the end of what is recorded, until the next generation.
    resting: HashMap<MeetingId, u64>,
    // The offer whose engine of that kind said it was not available: asked again once the app offers again, not at
    // each second recorded, which would be a call a second to a gateway out of reach.
    speech_resting: Option<u64>,
    text_resting: Option<u64>,
    embedding_resting: Option<u64>,
    // Its file or its audio cannot be read, or the work on it failed: left until the next launch, nothing marked, as
    // the fault may pass.
    aside: HashSet<MeetingId>,
    // The tags of the search files of the folder, meeting by meeting: listed once, then kept by the thread, which alone
    // writes them. A meeting is indexed once its tag is there. A meeting deleted takes its files, and is listed no more.
    indexed: HashMap<MeetingId, BTreeSet<String>>,
    // The vectors of the meeting being indexed, under the tag they are made for: what a call made is not asked again
    // while the app runs, whatever came in between.
    building: Option<(MeetingId, String, Building)>,
    // The tag of the search file that failed, meeting by meeting: made again at the next launch, or once the text
    // changes. Its index alone waits: the rest of the work on the meeting goes on.
    unindexable: HashMap<MeetingId, String>,
    // The question the user waits for, one at a time: the last asked.
    question: Option<Asked>,
    tell: Box<dyn Fn(&Answer) + Send>,
}

impl Worker {
    fn new(
        library: Arc<Library>,
        engines: Arc<Engines>,
        shared: Arc<Shared>,
        tell: Box<dyn Fn(&Answer) + Send>,
    ) -> Self {
        let guard = Guard::open(library.clone());
        guard.crashed().into_iter().for_each(|model| engines.compiled().crash(model));
        // A folder that cannot be listed indexes its meetings again: the files written replace those of before.
        let mut indexed: HashMap<MeetingId, BTreeSet<String>> = HashMap::new();
        for (meeting, tag) in library.searches().unwrap_or_default() {
            indexed.entry(meeting).or_default().insert(tag);
        }
        Self {
            library,
            engines,
            guard,
            deferred: HashSet::new(),
            shared,
            windows: None,
            drafts: HashMap::new(),
            resting: HashMap::new(),
            speech_resting: None,
            text_resting: None,
            embedding_resting: None,
            aside: HashSet::new(),
            indexed,
            building: None,
            unindexable: HashMap::new(),
            question: None,
            tell,
        }
    }

    fn run(mut self) {
        loop {
            // Listed before the recorder's state is read: the recorder tells which meeting it holds before it begins
            // it, so a meeting listed and still recorded is never taken for one that ended. Only the meetings this
            // device recorded: the audio of a copy is not whole, and what it would hear would win over the recorder's.
            let mut owed = self.library.ours(Job::owed);
            let (generation, offers, held, cause, asking) = {
                let mut signal = lock(&self.shared.signal);
                if signal.closing {
                    return;
                }
                (signal.generation, signal.offers, signal.held.clone(), signal.cause.take(), signal.asking.take())
            };
            // A listener that panics when told of a refused model leaves it refused, and the thread goes on.
            if cause.is_some() {
                let _ = panic::catch_unwind(AssertUnwindSafe(|| self.judge(cause)));
            }
            // Nothing is told of the question it replaces.
            match asking {
                Some(Asking::Ask(question)) => self.question = Some(Asked::new(question)),
                Some(Asking::Stop) => self.question = None,
                None => {}
            }
            if held.is_none() {
                self.deferred.clear();
            }
            self.resting.retain(|_, at| *at == generation);
            // A meeting written, deleted, or whose minutes failed, lets its draft go.
            self.drafts.retain(|meeting, _| owed.iter().any(|job| matches!(job, Job::Write(owed) if owed == meeting)));
            let catalogue = self.engines.current();
            // Minutes written by a model of the core wait for the recording to end: its gigabytes would take the memory
            // and the cores the recorder needs, and push the model that hears out of memory at each window.
            let scribe = catalogue.text().and_then(|engine| engine.model());
            let writing_now = scribe.is_none() || held.is_none();
            // The model in memory is one of a chosen engine that may work now, or none: an offer that took it away, or
            // a recording, gives its memory back. One that hears and one that writes both stay chosen, so a long draft
            // does not read its model at each call.
            let ear = catalogue.speech().and_then(|engine| engine.model()).and_then(Model::key);
            let scribe = scribe.filter(|_| writing_now).and_then(Model::key);
            let chosen: Vec<&Key> = ear.into_iter().chain(scribe).collect();
            self.engines.compiled().resident.keep_only(&chosen);
            // Before every work on the meetings, the one being recorded included: the user waits for it.
            if let Some(asked) = self.question.as_ref().map(|asked| asked.question.clone()) {
                if panic::catch_unwind(AssertUnwindSafe(|| self.answer(&catalogue, offers))).is_err() {
                    *lock(&self.shared.call) = None;
                    self.question = None;
                    self.tell(&asked, Answering::Failed);
                }
                continue;
            }
            let able = Able {
                hear: catalogue.speech().is_some() && self.speech_resting != Some(offers),
                write: catalogue.text().is_some() && self.text_resting != Some(offers) && writing_now,
                embed: catalogue.embedding().is_some() && self.embedding_resting != Some(offers),
            };
            // While nothing is recorded: the call of an engine of the app cannot be cut, and the text said is awaited.
            if let Some(engine) = catalogue.embedding().filter(|_| able.embed && held.is_none()) {
                let unindexed = self.unindexed(&engine.about().name);
                // Indexed, deleted or changed since: its vectors go.
                self.building.take_if(|(meeting, tag, _)| {
                    !unindexed.iter().any(|job| matches!(job, Job::Index(owed, owes) if owed == meeting && owes == tag))
                });
                owed.extend(unindexed);
            }
            let resting = |meeting: &MeetingId| {
                self.aside.contains(meeting) || self.resting.contains_key(meeting) || self.deferred.contains(meeting)
            };
            let Some(job) = next(&owed, held.as_ref(), resting, able) else {
                self.rest(generation, held.is_none());
                continue;
            };
            let step = AssertUnwindSafe(|| self.step(&job, (generation, offers), held.as_ref(), &catalogue));
            if panic::catch_unwind(step).is_err() {
                // A fault of the core, of an engine or of the app's listener: this meeting waits for the next launch,
                // only its search when it is its search that failed, and the others go on.
                *lock(&self.shared.call) = None;
                self.windows = None;
                self.drafts.remove(job.meeting());
                self.building.take_if(|(meeting, ..)| meeting == job.meeting());
                match &job {
                    Job::Index(meeting, tag) => self.unindexable(meeting, tag),
                    Job::Transcribe(meeting) | Job::Write(meeting) => {
                        self.aside.insert(meeting.clone());
                    }
                }
                // Its state no longer to be trusted: the guard counted the fault, the next call reads the model again.
                self.engines.compiled().resident.keep_only(&[]);
            }
        }
    }

    // `idle`: nothing is recorded, so the model in memory goes before the thread says it is done, and a phone gets its
    // memory back. While a meeting is recorded it stays, from one window to the next.
    fn rest(&self, generation: u64, idle: bool) {
        if idle {
            self.engines.compiled().resident.keep_only(&[]);
        }
        let mut signal = lock(&self.shared.signal);
        signal.idle = Some(generation);
        self.shared.woken.notify_all();
        while signal.generation == generation && !signal.closing {
            signal = self.shared.wait(signal);
        }
    }

    // `at`: the generation and the offers the step began with.
    fn step(&mut self, job: &Job, at: (u64, u64), held: Option<&MeetingId>, catalogue: &Catalogue) {
        match job {
            Job::Transcribe(meeting) => {
                if let Some(engine) = catalogue.speech() {
                    self.transcribe(meeting, at, (held != Some(meeting), held.is_some()), engine);
                }
            }
            Job::Write(meeting) => {
                if let Some(engine) = catalogue.text() {
                    self.write(meeting, at.1, engine);
                }
            }
            Job::Index(meeting, tag) => {
                if let Some(engine) = catalogue.embedding() {
                    self.index(meeting, tag, at.1, engine);
                }
            }
        }
    }

    // One window: read, heard, then added to the meeting with the edge it reaches.
    // `ended`: this meeting is no longer recorded. `recording`: a meeting is, this one or another.
    fn transcribe(
        &mut self,
        id: &MeetingId,
        (generation, offers): (u64, u64),
        (ended, recording): (bool, bool),
        engine: &dyn SpeechEngine,
    ) {
        let Ok(meeting) = self.library.meeting(id) else { return self.set_aside(id) };
        // Heard whole since it was listed.
        let Some(from_ms) = meeting.transcribed_ms else { return };
        let (name, longest_ms) = (&engine.about().name, engine.longest_ms());
        let same = |held: &Held| {
            held.meeting == *id && held.engine == *name && held.longest_ms == longest_ms && held.edge == from_ms
        };
        let mut held = self.windows.take().filter(same).unwrap_or_else(|| Held {
            meeting: id.clone(),
            engine: name.clone(),
            longest_ms,
            edge: from_ms,
            windows: Windows::at(from_ms, longest_ms),
        });
        let found = {
            let forgotten = lock(&self.shared.forgotten);
            if forgotten.contains(id) {
                drop(forgotten);
                return self.set_aside(id);
            }
            // Closed before the engine is called, which may take seconds: a delete waits for no engine.
            self.library.audio(id).and_then(|mut audio| held.windows.next(&mut audio, ended))
        };
        let (lines, until_ms) = match found {
            Ok(Next::Window(window)) => {
                // Known before a model is loaded: a delete or a close stops the loading too.
                let stop = self.call(id);
                let hint = Hint { language: LANGUAGE, previous: &speech::previous(&meeting.transcript) };
                let heard = match engine.model() {
                    None => Ok(engine.transcribe(&window.sound, &hint, &stop)),
                    Some(model) => match self.guarded(model, hearing(id, from_ms), recording, &stop) {
                        Guarded::Go(calling) => {
                            let heard = engine.transcribe(&window.sound, &hint, &stop);
                            calling.ended(&heard, stop.stopped());
                            Ok(heard)
                        }
                        Guarded::Instead(instead) => Err(instead),
                    },
                };
                *lock(&self.shared.call) = None;
                let heard = match heard {
                    Ok(heard) => heard,
                    Err(Instead::GiveUp) => Err(EngineError::Failed),
                    Err(Instead::Wait) => return,
                    Err(Instead::Defer) => {
                        self.deferred.insert(id.clone());
                        return;
                    }
                    Err(Instead::Aside) => return self.set_aside(id),
                };
                let lines = match heard {
                    Ok(segments) => {
                        let last = meeting.transcript.last().and_then(|line| line.text.as_deref());
                        speech::lines(&window, segments, last)
                    }
                    // Cut short by a delete or a close: whatever the engine says of it, the window is heard again.
                    Err(_) if stop.stopped() => return,
                    Err(EngineError::Unavailable) => {
                        self.speech_resting = Some(offers);
                        return;
                    }
                    // Stopped when nobody stopped it: asking again would ask for ever.
                    Err(EngineError::Failed | EngineError::Stopped) => vec![speech::unheard(&window)],
                };
                (lines, Some(window.until_ms))
            }
            // Nothing left to hear: the end of the audio, a recording that failed before its first second, or an
            // audio deleted since (D).
            Ok(Next::End) | Err(AudioError::Absent) if ended => (Vec::new(), None),
            Err(_) if ended => return self.set_aside(id),
            // While it is recorded: more once there is more sound. An audio not made yet, or read as a second was
            // being written, is read again with the next second. An audio that ended never waits: should it, it is
            // not marked either.
            Ok(Next::Wait | Next::End) | Err(_) => {
                self.resting.insert(id.clone(), generation);
                self.windows = Some(held);
                return;
            }
        };
        let heard = Change::Heard { meeting: id.clone(), lines, from_ms, until_ms };
        if !self.library.change(heard) {
            // Its audio erased meanwhile, its transcript closed: what it owes now is found at the next turn. Still at
            // this edge, deleted, or its file unreadable, trying again could call the engine on the same window for ever.
            let edge = self.library.kept(|kept| (kept.id == *id).then_some(kept.transcribed_ms));
            if edge.first().is_none_or(|edge| *edge == Some(from_ms)) {
                self.set_aside(id);
            }
            return;
        }
        match until_ms {
            Some(edge) => {
                held.edge = edge;
                self.windows = Some(held);
            }
            // Heard whole, its reader closed above: an audio the user keeps until then goes now.
            None => {
                self.library.erase_heard(id);
            }
        }
    }

    // The stop of a call on a meeting, known to whoever deletes, closes or asks before the call starts.
    fn call(&self, id: &MeetingId) -> Arc<Stop> {
        self.calling(Caller::Meeting(id.clone()))
    }

    fn calling(&self, caller: Caller) -> Arc<Stop> {
        let stop = Arc::new(Stop::default());
        let (question, scribe) = (matches!(caller, Caller::Question), matches!(caller, Caller::Scribe(_)));
        let meeting = caller.meeting().cloned();
        *lock(&self.shared.call) = Some((caller, stop.clone()));
        // Read once the stop is known: a delete, a close, a recording or a question that came just before is not
        // missed, even one that came after this turn read the signal. A question stops every call but its own, which
        // only a newer question or a search stopped stops.
        let forgotten = meeting.is_some_and(|id| lock(&self.shared.forgotten).contains(&id));
        let signal = lock(&self.shared.signal);
        let asked = match signal.asking {
            Some(Asking::Ask(_)) => true,
            Some(Asking::Stop) => question,
            None => false,
        };
        if forgotten || signal.closing || asked || (scribe && signal.held.is_some()) {
            stop.stop();
        }
        stop
    }

    fn set_aside(&mut self, id: &MeetingId) {
        self.aside.insert(id.clone());
    }

    // The call of a model of the core, loaded first if it must be, both under the guard. `called`: the call, once the
    // model's key is known. `recording`: a meeting is being recorded, which a second crash would cut.
    pub(super) fn guarded(
        &self,
        model: &Model,
        called: impl FnOnce(Key) -> Call,
        recording: bool,
        stop: &Stop,
    ) -> Guarded<'_> {
        // Before any call of a model: a launch whose app never said how its last process ended judges it a crash. The
        // cause is taken here too: the app says it before its offer, so a catalogue read after the turn began may hold
        // the model while the cause is still waiting in the signal.
        let cause = lock(&self.shared.signal).cause.take();
        self.judge(cause);
        let Some(key) = model.key() else {
            model.refuse(Refusal::Missing);
            self.retell();
            return Guarded::Instead(Instead::Wait);
        };
        if self.guard.has_crashed(key) {
            self.crash(key);
            return Guarded::Instead(Instead::Wait);
        }
        let load = Call::Load { model: key.clone() };
        let call = called(key.clone());
        if recording && (self.guard.suspect(&load) || self.guard.suspect(&call)) {
            return Guarded::Instead(Instead::Defer);
        }
        if !model.loaded() {
            let Some(loading) = self.guard.calling(&load) else { return Guarded::Instead(Instead::Aside) };
            let loaded = model.load(stop);
            drop(loading);
            match loaded {
                Ok(()) => {}
                // A delete, a close or a recording: the file is not at fault, the next turn finds what to do.
                Err(Load::Stopped) => return Guarded::Instead(Instead::Wait),
                Err(Load::Refused(why)) => {
                    model.refuse(why);
                    self.retell();
                    return Guarded::Instead(Instead::Wait);
                }
            }
        }
        if self.guard.given_up(&call) {
            self.guard.forget(&call);
            return Guarded::Instead(Instead::GiveUp);
        }
        self.guard.calling(&call).map_or(Guarded::Instead(Instead::Aside), Guarded::Go)
    }

    // The model stays refused whatever the app's listener does: a fault of it must not put the meeting aside.
    fn retell(&self) {
        let _ = panic::catch_unwind(AssertUnwindSafe(|| self.engines.retell()));
    }

    // The call the app last died in, judged once: a model it trips is refused from now on, and the app told.
    fn judge(&self, cause: Option<Cause>) {
        if let Some(model) = self.guard.judge(cause) {
            self.crash(&model);
        }
    }

    fn crash(&self, model: &Key) {
        self.engines.compiled().crash(model.clone());
        let current = self.engines.current();
        current.models().filter(|held| held.key() == Some(model)).for_each(|held| held.refuse(Refusal::Crashed));
        self.retell();
    }
}

fn hearing(meeting: &MeetingId, from_ms: u64) -> impl FnOnce(Key) -> Call {
    let meeting = meeting.clone();
    move |model| Call::Hear { model, meeting, from_ms }
}

// What the guard lets a call of a model of the core do.
enum Guarded<'a> {
    Go(Calling<'a>),
    Instead(Instead),
}

#[derive(Clone, Copy)]
enum Instead {
    // It ended the app twice: its window is written unheard, its minutes failed.
    GiveUp,
    // Not now: refused, stopped, or found crashed. The next turn takes another engine, or rests.
    Wait,
    // Suspect while a meeting is recorded: once the recording stops.
    Defer,
    // What is about to happen cannot be written down: until the next launch.
    Aside,
}

#[cfg(test)]
mod tests {
    use crate::library::Origin;
    use std::collections::VecDeque;
    use std::fs;
    use std::sync::mpsc;

    use tempfile::TempDir;
    use time::macros::utc_datetime;
    use time::{Duration, UtcDateTime};

    use super::*;
    use crate::engine::{About, Engine, Segment};
    use crate::library::link::Document;
    use crate::library::{Event, LibraryError, Listener};
    use crate::meeting::testing::{id, meeting};
    use crate::meeting::{MinutesDraft, TranscriptLine};
    use crate::recorder::Progress;
    use crate::secret::testing::key;
    use crate::speech::testing::{frames, quiet, talk};

    pub(super) const NOW: UtcDateTime = utc_datetime!(2026-11-24 8:00);

    // What one call of the engine does.
    pub(super) enum Answer {
        Heard,
        Fail,
        Unavailable,
        Panic,
        // Says it was stopped when it was not.
        Stopped,
        // Says it was called, then waits for the test before hearing: a call that takes its time. Once stopped, says
        // `stopped` as an engine of the app does.
        Hold { called: mpsc::Sender<()>, go: mpsc::Receiver<()> },
        // As Hold, but once stopped it says it failed, as a model cut short may.
        HoldThenFail { called: mpsc::Sender<()>, go: mpsc::Receiver<()> },
    }

    #[derive(Clone, Debug, PartialEq)]
    pub(super) struct Call {
        samples: usize,
        previous: String,
        pub(super) stopped: bool,
    }

    // Says what it was given: the same sound gives the same text, wherever it is heard from.
    pub(super) struct Ear {
        about: About,
        longest_ms: u32,
        // One a call, then Heard once they run out.
        answers: Mutex<VecDeque<Answer>>,
        calls: Mutex<Vec<Call>>,
    }

    impl Ear {
        pub(super) fn new(longest_ms: u32, answers: Vec<Answer>) -> Arc<Self> {
            let about = About { name: format!("ear-{longest_ms}"), remote: false };
            Arc::new(Self { about, longest_ms, answers: Mutex::new(answers.into()), calls: Mutex::default() })
        }

        pub(super) fn calls(&self) -> Vec<Call> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Engine for Ear {
        fn about(&self) -> &About {
            &self.about
        }
    }

    impl SpeechEngine for Ear {
        fn longest_ms(&self) -> u32 {
            self.longest_ms
        }

        fn transcribe(&self, sound: &[i16], hint: &Hint, stop: &Stop) -> Result<Vec<Segment>, EngineError> {
            let answer = self.answers.lock().unwrap().pop_front().unwrap_or(Answer::Heard);
            if let Answer::Hold { called, go } | Answer::HoldThenFail { called, go } = &answer {
                called.send(()).unwrap();
                let _ = go.recv();
            }
            let call = Call { samples: sound.len(), previous: hint.previous.into(), stopped: stop.stopped() };
            self.calls.lock().unwrap().push(call);
            match answer {
                Answer::Heard | Answer::Hold { .. } if stop.stopped() => Err(EngineError::Stopped),
                Answer::HoldThenFail { .. } if stop.stopped() => Err(EngineError::Failed),
                Answer::Heard | Answer::Hold { .. } | Answer::HoldThenFail { .. } => Ok(heard(sound)),
                Answer::Fail => Err(EngineError::Failed),
                Answer::Unavailable => Err(EngineError::Unavailable),
                Answer::Panic => panic!("a faulty engine"),
                Answer::Stopped => Err(EngineError::Stopped),
            }
        }
    }

    fn heard(sound: &[i16]) -> Vec<Segment> {
        let sum: i64 = sound.iter().map(|sample| i64::from(*sample)).sum();
        vec![Segment { from_ms: 0, to_ms: (sound.len() / 16) as u32, text: format!("{} {sum}.", sound.len()) }]
    }

    #[derive(Default)]
    pub(super) struct Told(Mutex<Vec<Event>>);

    impl Listener for Told {
        fn on_event(&self, event: &Event) {
            self.0.lock().unwrap().push(event.clone());
        }
    }

    impl Told {
        // How far the meeting was heard, each time it changed.
        fn edges(&self, meeting: &MeetingId) -> Vec<Option<u64>> {
            let changed = |event: &Event| match event {
                Event::Changed { meeting: changed, .. } if changed.id == *meeting => Some(changed.transcribed_ms),
                _ => None,
            };
            self.0.lock().unwrap().iter().filter_map(changed).collect()
        }
    }

    pub(super) fn open(folder: &TempDir) -> (Arc<Told>, Arc<Library>) {
        open_at(folder.path())
    }

    pub(super) fn open_at(folder: &std::path::Path) -> (Arc<Told>, Arc<Library>) {
        let told = Arc::new(Told::default());
        let library = Library::open_at(folder.into(), Some(key(1)), told.clone(), Box::new(|| NOW)).unwrap();
        (told, Arc::new(library))
    }

    fn engines(ear: &Arc<Ear>) -> Arc<Engines> {
        Engines::quiet(Catalogue::new(vec![ear.clone()], vec![], vec![]))
    }

    pub(super) fn begin(library: &Library, name: &str, minute: i64) -> MeetingId {
        let meeting = id(name);
        let started_at = utc_datetime!(2026-11-24 9:00) + Duration::minutes(minute);
        library.apply(Change::Begin { id: meeting.clone(), started_at, offset_minutes: 60 });
        meeting
    }

    // Begun `minute` after nine, the later the higher in the list, and recorded whole.
    pub(super) fn recorded(library: &Library, name: &str, minute: i64, sound: &[i16]) -> MeetingId {
        let meeting = begin(library, name, minute);
        let mut writer = library.record(&meeting, 1).unwrap();
        frames(sound).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
        writer.finish().unwrap();
        meeting
    }

    pub(super) fn recording(meeting: &MeetingId, recorded_ms: u64) -> State {
        let progress = Progress { meeting: Some(meeting.clone()), started_at: NOW, recorded_ms };
        State::Recording { progress, level: 0.0 }
    }

    // Sentences, a pause after each.
    pub(super) fn sentences(talks_ms: &[u64]) -> Vec<i16> {
        talks_ms.iter().flat_map(|ms| [talk(*ms), quiet(2_500)].concat()).collect()
    }

    // What an engine that hears every window adds to the meeting: the transcript the pipeline must end with.
    pub(super) fn expected(library: &Library, meeting: &MeetingId, longest_ms: u32) -> Vec<TranscriptLine> {
        let mut windows = Windows::at(0, longest_ms);
        let mut lines: Vec<TranscriptLine> = Vec::new();
        while let Next::Window(window) = windows.next(&mut library.audio(meeting).unwrap(), true).unwrap() {
            let last = lines.last().and_then(|line| line.text.clone());
            lines.extend(speech::lines(&window, heard(&window.sound), last.as_deref()));
        }
        lines
    }

    pub(super) fn transcript(library: &Library, meeting: &MeetingId) -> Vec<TranscriptLine> {
        library.meeting(meeting).unwrap().transcript
    }

    #[test]
    fn the_work_comes_in_order() {
        let (one, two, three) = (id("recorded-1"), id("recorded-2"), id("recorded-3"));
        let unheard = [Job::Transcribe(three.clone()), Job::Transcribe(two.clone()), Job::Transcribe(one.clone())];
        let none = |_: &MeetingId| false;
        let hear = Able { hear: true, write: true, embed: true };
        let transcribe = |meeting: &MeetingId| Some(Job::Transcribe(meeting.clone()));
        assert_eq!(next(&unheard, None, none, hear), transcribe(&three), "the latest first");
        assert_eq!(next(&unheard, Some(&one), none, hear), transcribe(&one), "the one being recorded first");
        assert_eq!(next(&unheard, None, |meeting| *meeting == three, hear), transcribe(&two), "one at rest is skipped");
        let resting = |meeting: &MeetingId| *meeting == one;
        assert_eq!(next(&unheard, Some(&one), resting, hear), transcribe(&three), "recorded, at rest");
        assert_eq!(next(&unheard, Some(&id("recorded-9")), none, hear), transcribe(&three), "recorded, not heard");
        assert_eq!(next(&unheard, None, |_| true, hear), None);
        let deaf = Able { hear: false, write: true, embed: true };
        assert_eq!(next(&unheard, Some(&one), none, deaf), None, "no engine to hear with");
        assert_eq!(next(&[], None, none, hear), None);
    }

    #[test]
    fn a_meeting_owes_its_transcript_then_its_minutes() {
        let heard_on = Meeting { transcribed_ms: Some(0), minutes: MinutesState::Writing, ..meeting("recorded-1") };
        let owed = Meeting { transcribed_ms: None, ..heard_on.clone() };
        assert_eq!(Job::owed(&heard_on), Some(Job::Transcribe(id("recorded-1"))));
        assert_eq!(Job::owed(&owed), Some(Job::Write(id("recorded-1"))));
        for minutes in [MinutesState::Failed, MinutesState::Unavailable, meeting("recorded-1").minutes] {
            assert_eq!(Job::owed(&Meeting { minutes, ..owed.clone() }), None);
        }
    }

    #[test]
    fn a_recorded_meeting_is_heard_window_by_window_then_is_whole() {
        let folder = tempfile::tempdir().unwrap();
        let (told, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 2_000, 4_000]));
        let whole = expected(&library, &meeting, 30_000);
        assert_eq!(whole.len(), 3);
        let ear = Ear::new(30_000, vec![]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        pipeline.settled();
        let heard = library.meeting(&meeting).unwrap();
        assert_eq!(heard.transcript, whole);
        assert!(whole[1].at_ms > 5_000, "dated from the start of the meeting");
        assert_eq!((heard.transcribed_ms, heard.minutes), (None, MinutesState::Writing));
        // The edge moved on window by window, each time told.
        let edges = told.edges(&meeting);
        assert_eq!(edges.len(), 5, "{edges:?}");
        assert_eq!((edges[0], edges[4]), (Some(0), None));
        assert!(edges[1..4].windows(2).all(|pair| pair[0] < pair[1]) && edges[1] > Some(0));
        // Each window is told the end of what was said before it.
        let previous: Vec<String> = ear.calls().into_iter().map(|call| call.previous).collect();
        let said = |rank: usize| whole[rank].text.clone().unwrap();
        assert_eq!(previous, [String::new(), said(0), format!("{} {}", said(0), said(1))]);
    }

    #[test]
    fn taken_up_at_each_edge_the_text_is_the_one_heard_without_a_stop() {
        // Sentences, then someone who never stops: cuts in pauses and in the middle of speech.
        let sound = [sentences(&[4_000]), talk(70_000), sentences(&[3_000])].concat();
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sound);
        let whole = expected(&library, &meeting, 30_000);
        assert_eq!(whole.len(), 4);
        let mut windows = Windows::at(0, 30_000);
        let mut forced = 0;
        while let Next::Window(window) = windows.next(&mut library.audio(&meeting).unwrap(), true).unwrap() {
            forced += usize::from(window.overlap_ms > 0);
        }
        assert_eq!(forced, 2);
        drop(library);
        let mut launches = 0;
        loop {
            let (_, library) = open(&folder);
            if library.meeting(&meeting).unwrap().transcribed_ms.is_none() {
                assert_eq!(transcript(&library, &meeting), whole);
                break;
            }
            // One window a launch: the engine is gone after it.
            let ear = Ear::new(30_000, vec![Answer::Heard, Answer::Unavailable]);
            let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
            pipeline.settled();
            launches += 1;
            assert!(launches <= whole.len());
        }
        assert_eq!(launches, whole.len());
    }

    #[test]
    fn the_text_comes_while_the_meeting_is_recorded_and_ends_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let ear = Ear::new(30_000, vec![]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        let waker = pipeline.waker();
        // As the recorder does: the meeting is told held before it is begun.
        waker.recorded(&recording(&id("recorded-1"), 0));
        let meeting = begin(&library, "recorded-1", 0);
        let mut writer = library.record(&meeting, 1).unwrap();
        let mut recorded_ms = 0;
        for (sound, lines) in [(sentences(&[3_000]), 1), (talk(3_000), 1)] {
            frames(&sound).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
            recorded_ms += sound.len() as u64 / 16;
            waker.recorded(&recording(&meeting, recorded_ms));
            pipeline.settled();
            // Someone still speaking: nothing to cut yet.
            let heard = library.meeting(&meeting).unwrap();
            assert_eq!((heard.transcript.len(), heard.transcribed_ms.is_some()), (lines, true));
        }
        frames(&quiet(500)).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
        writer.finish().unwrap();
        waker.recorded(&State::Idle);
        pipeline.settled();
        let heard = library.meeting(&meeting).unwrap();
        assert_eq!((heard.transcript, heard.transcribed_ms), (expected(&library, &meeting, 30_000), None));
        assert_eq!(ear.calls().len(), 2);
    }

    #[test]
    fn the_meeting_being_recorded_is_heard_before_the_others() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        // Begun earlier than the meeting left to hear, which the list puts first.
        let live = begin(&library, "recorded-1", 0);
        let mut writer = library.record(&live, 1).unwrap();
        frames(&sentences(&[5_000])).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
        let backlog = recorded(&library, "recorded-2", 30, &sentences(&[2_000, 2_000]));
        // No engine until the pipeline knows what is recorded.
        let engines = Engines::quiet(Catalogue::default());
        let pipeline = Pipeline::spawn(library.clone(), engines.clone(), |_| {}).unwrap();
        pipeline.waker().recorded(&recording(&live, 7_500));
        let ear = Ear::new(30_000, vec![]);
        engines.set(Catalogue::new(vec![ear.clone()], vec![], vec![]));
        pipeline.offered();
        pipeline.settled();
        let lengths: Vec<bool> = ear.calls().iter().map(|call| call.samples > 16 * 4_000).collect();
        assert_eq!(lengths, [true, false, false]);
        assert_eq!(library.meeting(&backlog).unwrap().transcribed_ms, None);
        assert_eq!(transcript(&library, &live).len(), 1);
        assert!(library.meeting(&live).unwrap().transcribed_ms.is_some());
    }

    #[test]
    fn a_window_the_engine_fails_says_where_and_the_next_ones_are_heard() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let whole = expected(&library, &meeting, 30_000);
        let ear = Ear::new(30_000, vec![Answer::Fail]);
        Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap().settled();
        let unheard = TranscriptLine { text: None, ..whole[0].clone() };
        assert_eq!(transcript(&library, &meeting), [unheard, whole[1].clone()]);
        assert_eq!(library.meeting(&meeting).unwrap().transcribed_ms, None);
    }

    #[test]
    fn an_engine_not_available_marks_nothing_and_waits_for_the_next_wake() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let ear = Ear::new(30_000, vec![Answer::Unavailable]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        pipeline.settled();
        pipeline.settled();
        let waiting = library.meeting(&meeting).unwrap();
        assert_eq!(
            (waiting.transcribed_ms, waiting.minutes, waiting.transcript),
            (Some(0), MinutesState::Writing, vec![])
        );
        assert_eq!(ear.calls().len(), 1, "never asked again in a loop");
        pipeline.offered();
        pipeline.settled();
        assert_eq!(transcript(&library, &meeting), expected(&library, &meeting, 30_000));
        assert_eq!(ear.calls().len(), 3);
    }

    fn held_call() -> (Answer, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let ((called, calling), (go, going)) = (mpsc::channel(), mpsc::channel());
        (Answer::Hold { called, go: going }, calling, go)
    }

    #[test]
    fn a_call_stopped_by_a_close_never_marks_its_window_lost_whatever_the_engine_says() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let ((called, calling), (go, going)) = (mpsc::channel(), mpsc::channel());
        let ear = Ear::new(30_000, vec![Answer::HoldThenFail { called, go: going }]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        calling.recv().unwrap();
        let shared = pipeline.shared.clone();
        let closing = std::thread::spawn(move || drop(pipeline));
        while !lock(&shared.call).as_ref().is_some_and(|(_, stop)| stop.stopped()) {
            std::thread::yield_now();
        }
        go.send(()).unwrap();
        closing.join().unwrap();
        assert_eq!(library.meeting(&meeting).unwrap().transcribed_ms, Some(0));
        Pipeline::spawn(library.clone(), engines(&Ear::new(30_000, vec![])), |_| {}).unwrap().settled();
        assert_eq!(transcript(&library, &meeting), expected(&library, &meeting, 30_000));
    }

    #[test]
    fn a_meeting_deleted_during_a_call_is_stopped_and_does_not_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let (told, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let (hold, calling, go) = held_call();
        let ear = Ear::new(30_000, vec![hold]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        calling.recv().unwrap();
        pipeline.forget(std::slice::from_ref(&meeting));
        library.apply(Change::Delete { meetings: vec![meeting.clone()] });
        // Its audio is not held open by the call: every system deletes it. What the deletion left of it stays.
        let files =
            fs::read_dir(folder.path()).unwrap().filter_map(|entry| entry.unwrap().file_name().into_string().ok());
        assert_eq!(files.filter(|name| name.starts_with("recorded-1")).collect::<Vec<_>>(), ["recorded-1.deleted"]);
        let changes = told.edges(&meeting).len();
        go.send(()).unwrap();
        pipeline.settled();
        assert!(ear.calls()[0].stopped);
        assert_eq!((ear.calls().len(), told.edges(&meeting).len()), (1, changes));
        assert_eq!(library.meeting(&meeting).err(), Some(LibraryError::NotFound));
    }

    #[test]
    fn closing_waits_for_the_call_under_way_stopped_and_the_next_launch_resumes() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let (hold, calling, go) = held_call();
        let ear = Ear::new(30_000, vec![hold]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        calling.recv().unwrap();
        let shared = pipeline.shared.clone();
        let closing = std::thread::spawn(move || drop(pipeline));
        while !lock(&shared.call).as_ref().is_some_and(|(_, stop)| stop.stopped()) {
            std::thread::yield_now();
        }
        go.send(()).unwrap();
        closing.join().unwrap();
        assert!(ear.calls()[0].stopped);
        let left = library.meeting(&meeting).unwrap();
        assert_eq!((left.transcribed_ms, left.transcript), (Some(0), vec![]));
        let ear = Ear::new(30_000, vec![]);
        Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap().settled();
        assert_eq!(transcript(&library, &meeting), expected(&library, &meeting, 30_000));
    }

    #[test]
    fn an_engine_that_panics_sets_its_meeting_aside_and_the_others_are_heard() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let earlier = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        let latest = recorded(&library, "recorded-2", 30, &sentences(&[3_000]));
        let ear = Ear::new(30_000, vec![Answer::Panic]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        pipeline.settled();
        assert_eq!(library.meeting(&latest).unwrap().transcribed_ms, Some(0));
        assert_eq!(transcript(&library, &earlier), expected(&library, &earlier, 30_000));
        pipeline.offered();
        pipeline.settled();
        assert_eq!(library.meeting(&latest).unwrap().transcribed_ms, Some(0), "aside until the next launch");
    }

    #[test]
    fn a_meeting_without_audio_is_whole_once_it_is_no_longer_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let failed = begin(&library, "recorded-1", 0);
        let ear = Ear::new(30_000, vec![]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        // As the recorder does: the meeting it holds is told before it is begun, so the thread never takes it for one
        // that ended, whenever its first turn comes.
        pipeline.waker().recorded(&recording(&id("recorded-2"), 0));
        let starting = begin(&library, "recorded-2", 30);
        pipeline.changed();
        pipeline.settled();
        let whole = library.meeting(&failed).unwrap();
        assert_eq!(
            (whole.transcribed_ms, whole.transcript, whole.minutes),
            (None, vec![], MinutesState::from(MinutesDraft::owed(&[])))
        );
        let waiting = library.meeting(&starting).unwrap();
        assert_eq!((waiting.transcribed_ms, waiting.minutes), (Some(0), MinutesState::Writing));
        assert_eq!(ear.calls(), []);
    }

    // Being heard on the phone, its audio only partly here: heard from here, its transcript would end where the audio
    // does, and its mark, the later, would win over the device that is still hearing it.
    #[test]
    fn a_meeting_recorded_elsewhere_is_never_heard_here_and_is_left_as_it_came() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let elsewhere = Meeting {
            recorded_on: Some("phone-1".into()),
            transcribed_ms: Some(0),
            minutes: MinutesState::Writing,
            ..meeting("recorded-1")
        };
        library.receive(Document::Meeting(elsewhere.clone()), &Origin::first_sync()).unwrap();
        // Its audio, as far as it has come: enough for an engine to be called, were the meeting heard here.
        let mut writer = library.record(&id("recorded-1"), 1).unwrap();
        frames(&sentences(&[5_000])).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
        writer.finish().unwrap();
        let ear = Ear::new(30_000, vec![]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        pipeline.changed();
        pipeline.settled();
        assert_eq!(ear.calls(), []);
        assert_eq!(library.meeting(&id("recorded-1")), Ok(elsewhere));
    }

    #[test]
    fn the_windows_follow_the_engine_offered() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &[talk(50_000), quiet(2_500)].concat());
        let long = Ear::new(30_000, vec![Answer::Heard, Answer::Unavailable]);
        let engines = engines(&long);
        let pipeline = Pipeline::spawn(library.clone(), engines.clone(), |_| {}).unwrap();
        pipeline.settled();
        let short = Ear::new(5_000, vec![]);
        engines.set(Catalogue::new(vec![short.clone()], vec![], vec![]));
        pipeline.offered();
        pipeline.settled();
        assert!(long.calls()[0].samples > 16 * 25_000);
        let shorts: Vec<usize> = short.calls().iter().map(|call| call.samples).collect();
        assert!(shorts.len() >= 4 && shorts.iter().all(|samples| *samples <= 16 * 5_000), "{shorts:?}");
        let heard = library.meeting(&meeting).unwrap();
        assert_eq!((heard.transcript.len(), heard.transcribed_ms), (1 + shorts.len(), None));
    }

    #[test]
    fn a_window_the_meetings_refuse_sets_its_meeting_aside_until_the_next_launch() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let path = folder.path().join("recorded-1.notitia");
        let file = fs::read(&path).unwrap();
        let (hold, calling, go) = held_call();
        let ear = Ear::new(30_000, vec![hold]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        calling.recv().unwrap();
        // Its lines cannot be read to add the window to them.
        fs::write(&path, "{\"version\":").unwrap();
        go.send(()).unwrap();
        pipeline.settled();
        fs::write(&path, &file).unwrap();
        pipeline.offered();
        pipeline.settled();
        assert_eq!(ear.calls().len(), 1, "never the same window again and again");
        assert_eq!(library.meeting(&meeting).unwrap().transcribed_ms, Some(0));
        drop((pipeline, library));
        let (_, library) = open(&folder);
        Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap().settled();
        assert_eq!(transcript(&library, &meeting), expected(&library, &meeting, 30_000));
    }

    // Fails rather than hangs when the thread never rests.
    pub(super) fn settles(pipeline: &Arc<Pipeline>) {
        let (rested, resting) = mpsc::channel();
        let waiting = pipeline.clone();
        std::thread::spawn(move || {
            waiting.settled();
            let _ = rested.send(());
        });
        resting.recv_timeout(std::time::Duration::from_secs(10)).expect("the thread works in a loop");
    }

    #[test]
    fn a_meeting_forgotten_is_never_worked_on_again() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000]));
        let engines = Engines::quiet(Catalogue::default());
        let pipeline = Arc::new(Pipeline::spawn(library.clone(), engines.clone(), |_| {}).unwrap());
        pipeline.forget(std::slice::from_ref(&meeting));
        let ear = Ear::new(30_000, vec![]);
        engines.set(Catalogue::new(vec![ear.clone()], vec![], vec![]));
        pipeline.offered();
        settles(&pipeline);
        assert_eq!(ear.calls(), []);
    }

    #[test]
    fn an_engine_that_says_it_was_stopped_when_it_was_not_failed_its_window() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let meeting = recorded(&library, "recorded-1", 0, &sentences(&[3_000, 3_000]));
        let whole = expected(&library, &meeting, 30_000);
        let ear = Ear::new(30_000, vec![Answer::Stopped]);
        settles(&Arc::new(Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap()));
        let unheard = TranscriptLine { text: None, ..whole[0].clone() };
        assert_eq!(transcript(&library, &meeting), [unheard, whole[1].clone()]);
    }

    #[test]
    fn an_audio_that_cannot_be_read_while_it_is_recorded_is_read_again_with_the_next_second() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let ear = Ear::new(30_000, vec![]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        let waker = pipeline.waker();
        waker.recorded(&recording(&id("recorded-1"), 0));
        let meeting = begin(&library, "recorded-1", 0);
        let mut writer = library.record(&meeting, 1).unwrap();
        frames(&sentences(&[3_000])).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
        // Its mark changed for a moment: the audio reads as a newer app's.
        let path = folder.path().join("recorded-1.audio");
        let sealed = fs::read(&path).unwrap();
        fs::write(&path, [b"XTTAUDIO".as_slice(), &sealed[8..]].concat()).unwrap();
        waker.recorded(&recording(&meeting, 5_000));
        pipeline.settled();
        fs::write(&path, &sealed).unwrap();
        waker.recorded(&recording(&meeting, 6_000));
        pipeline.settled();
        assert_eq!(transcript(&library, &meeting).len(), 1);
    }

    #[test]
    fn an_engine_not_available_is_not_asked_again_at_each_second_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let (_, library) = open(&folder);
        let ear = Ear::new(30_000, vec![Answer::Unavailable]);
        let pipeline = Pipeline::spawn(library.clone(), engines(&ear), |_| {}).unwrap();
        let waker = pipeline.waker();
        waker.recorded(&recording(&id("recorded-1"), 0));
        let meeting = begin(&library, "recorded-1", 0);
        let mut writer = library.record(&meeting, 1).unwrap();
        let sound = sentences(&[3_000, 3_000]);
        for (second, sound) in sound.chunks(16_000).enumerate() {
            frames(sound).iter().for_each(|frame| writer.write(&[*frame]).unwrap());
            waker.recorded(&recording(&meeting, (second as u64 + 1) * 1_000));
            pipeline.settled();
        }
        assert_eq!(ear.calls().len(), 1);
        pipeline.offered();
        pipeline.settled();
        assert_eq!(transcript(&library, &meeting).len(), 2);
    }

    #[test]
    fn the_pipeline_is_shared_by_the_threads_of_an_app() {
        fn shared<T: Send + Sync>() {}
        shared::<Pipeline>();
        shared::<Waker>();
    }
}
