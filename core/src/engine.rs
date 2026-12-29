use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize, Serializer};

use crate::library::lock;

pub mod compiled;
pub mod known;
pub mod lent;
#[cfg(feature = "llama")]
pub mod llama;
#[cfg(feature = "whisper")]
pub mod whisper;

use compiled::{Compiled, Model, Refusal, Runtimes};

// What the core asks of a model, and nothing of how or where it runs: compiled into the core (engine/compiled.rs), lent
// by the app (the gateway, Gemini Nano, Apple's), or trained by the team. The core picks one per kind of work.
// docs/adr/0010-moteurs.md.

// The work an engine does, as an offer names it and as the catalogue tells it back.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Speech,
    Text,
    Embedding,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct About {
    // Unique among the engines the core knows, and changed with the model (gemini-nano-2): vectors made under another
    // name are made again, never compared with those of another model.
    pub name: String,
    // What it is given leaves the device. Last choice, whatever the order it was offered in (product rule 1).
    pub remote: bool,
}

pub trait Engine: Send + Sync {
    fn about(&self) -> &About;

    // The model of an engine the core runs itself: None for one the app runs.
    fn model(&self) -> Option<&Model> {
        None
    }
}

// What `longest_ms` may say. Shorter than a second holds no sentence. Longer than ten minutes, 19 MB of sound, would be
// held whole in memory to be heard.
pub const SHORTEST_MS: u32 = 1_000;
pub const LONGEST_MS: u32 = 600_000;

pub trait SpeechEngine: Engine {
    // The longest sound one call takes, from SHORTEST_MS to LONGEST_MS: Whisper hears 30 s at once, another model more.
    fn longest_ms(&self) -> u32;

    // The sound of one window, 16 kHz on one channel; times from the start of that window.
    fn transcribe(&self, sound: &[i16], hint: &Hint, stop: &Stop) -> Result<Vec<Segment>, EngineError>;
}

// What may keep a model on track. An engine is free to ignore it.
pub struct Hint<'a> {
    pub language: &'a str,
    // The end of what was heard before this window.
    pub previous: &'a str,
}

// Carries what was said: no Debug outside the tests, as for Meeting.
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct Segment {
    pub from_ms: u32,
    pub to_ms: u32,
    pub text: String,
}

// What an engine heard, brought into its window of `end_ms` (at most LONGEST_MS) and put in order: a model that dates
// a few milliseconds past the sound it heard loses no text. Stable: two lines said at the same time keep their order.
pub(crate) fn bounded(said: impl IntoIterator<Item = (u64, u64, String)>, end_ms: u64) -> Vec<Segment> {
    let end_ms = end_ms.min(u64::from(LONGEST_MS));
    let mut segments: Vec<Segment> = said
        .into_iter()
        .map(|(from_ms, to_ms, text)| {
            let from = from_ms.min(end_ms);
            Segment { from_ms: from as u32, to_ms: to_ms.clamp(from, end_ms) as u32, text }
        })
        .collect();
    segments.sort_by_key(|segment| segment.from_ms);
    segments
}

// What a text engine leaves a prompt once its reply is set aside, at least: below that, the instructions of the minutes
// and a few lines of a transcript do not fit one call.
pub const SHORTEST_PROMPT: usize = 1_024;

// The largest window a text engine may say it has: past the models that run on a phone or a computer by far, and far
// from the sums of `usize` that would overflow.
pub const LONGEST_CONTEXT: usize = 1_048_576;

pub trait TextEngine: Engine {
    fn window(&self) -> Window;

    // Exact for an engine that holds its tokenizer, an average otherwise: what is cut to fit a window keeps a margin.
    fn tokens(&self, text: &str) -> usize;

    fn complete(&self, system: &str, prompt: &str, stop: &Stop) -> Result<String, EngineError>;
}

// In tokens: what a call may hold, the reply included, and the longest reply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub context: usize,
    pub reply: usize,
}

pub trait EmbeddingEngine: Engine {
    // One vector per text, in the same order and of one dimension.
    fn embed(&self, texts: &[&str], stop: &Stop) -> Result<Vec<Vec<f32>>, EngineError>;
}

// Carries nothing that was said: it may end up in a log (product rule 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EngineError {
    // Not now: a model still downloading, a gateway out of reach. The work waits for the app to offer its engines
    // again, and nothing is marked.
    Unavailable,
    // This input failed: the work moves on without it.
    Failed,
    // Asked to stop, by a deleted meeting or a closing app.
    Stopped,
}

// Raised by whoever holds the work, read by the engine as often as it can: between two tokens, two windows, or before
// and after a call it cannot cut.
#[derive(Default)]
pub struct Stop(AtomicBool);

impl Stop {
    // Relaxed: the flag publishes no other value.
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    // For a library that reads the flag from its own threads.
    #[cfg(feature = "whisper")]
    pub(crate) fn flag(&self) -> &AtomicBool {
        &self.0
    }
}

// The engines in force, and all the core keeps of them: one owner, read from any thread, by the session and by the
// pipeline at each step, which keeps the catalogue it started with.
pub struct Engines {
    current: Mutex<Arc<Catalogue>>,
    // Held from a catalogue taking effect to the app being told, and while a refusal is told: whatever the threads, the
    // last engines told are those in force. Never held with the lock of `current`, so a listener may read them back.
    telling: Mutex<()>,
    compiled: Arc<Compiled>,
    tell: Box<dyn Fn(&Catalogue) + Send + Sync>,
}

impl Engines {
    pub fn new(runtimes: Runtimes, tell: impl Fn(&Catalogue) + Send + Sync + 'static) -> Self {
        Self {
            current: Mutex::default(),
            telling: Mutex::default(),
            compiled: Arc::new(Compiled::new(runtimes)),
            tell: Box::new(tell),
        }
    }

    pub fn current(&self) -> Arc<Catalogue> {
        lock(&self.current).clone()
    }

    pub fn compiled(&self) -> &Compiled {
        &self.compiled
    }

    // In place of those offered before. A glance at the file of each model of the core, on the caller's thread: a few
    // microseconds. `before_telling` once they are in force and before the app is told, so a listener that panics does
    // not keep them from the pipeline.
    pub fn offer(&self, offer: lent::Offer, lender: &Arc<dyn lent::Lender>, before_telling: impl FnOnce()) {
        let catalogue = Arc::new(offer.lend(lender, &self.compiled));
        let _told = lock(&self.telling);
        *lock(&self.current) = catalogue.clone();
        before_telling();
        (self.tell)(&catalogue);
    }

    // Once the session opens, and once a model in force is refused: the app reads which engine works now.
    pub fn retell(&self) {
        let _told = lock(&self.telling);
        let catalogue = self.current();
        (self.tell)(&catalogue);
    }

    // What the tests offer, past the bridge.
    #[cfg(test)]
    pub fn set(&self, catalogue: Catalogue) {
        *lock(&self.current) = Arc::new(catalogue);
    }

    #[cfg(test)]
    pub fn quiet(catalogue: Catalogue) -> Arc<Self> {
        let engines = Arc::new(Self::new(Runtimes::default(), |_| {}));
        engines.set(catalogue);
        engines
    }
}

// The engines the core knows, by kind, the preferred first: the first one not refused is the one a work takes. Never
// changed once made but for a refusal of a model of the core: a new offer makes another, and a call already under way
// keeps the engine it started with.
#[derive(Default)]
pub struct Catalogue {
    speech: Vec<Arc<dyn SpeechEngine>>,
    text: Vec<Arc<dyn TextEngine>>,
    embedding: Vec<Arc<dyn EmbeddingEngine>>,
    // Offered, and that this core does not run: told, in the order offered.
    unsupported: Vec<(Kind, String)>,
}

fn usable<E: Engine + ?Sized>(engine: &&Arc<E>) -> bool {
    engine.model().is_none_or(|model| model.refused().is_none())
}

impl Catalogue {
    // In the order given, those of the device first.
    pub fn new(
        mut speech: Vec<Arc<dyn SpeechEngine>>,
        mut text: Vec<Arc<dyn TextEngine>>,
        mut embedding: Vec<Arc<dyn EmbeddingEngine>>,
    ) -> Self {
        // Stable: among the engines of the device, and among the remote ones, the order given stands.
        speech.sort_by_key(|engine| engine.about().remote);
        text.sort_by_key(|engine| engine.about().remote);
        embedding.sort_by_key(|engine| engine.about().remote);
        Self { speech, text, embedding, unsupported: Vec::new() }
    }

    fn unsupported(mut self, names: Vec<(Kind, String)>) -> Self {
        self.unsupported = names;
        self
    }

    pub fn speech(&self) -> Option<&dyn SpeechEngine> {
        self.speech.iter().find(usable).map(|engine| &**engine)
    }

    pub fn text(&self) -> Option<&dyn TextEngine> {
        self.text.iter().find(usable).map(|engine| &**engine)
    }

    // Who answers a question: for now, an engine of the app alone. A question is asked while a meeting is recorded too,
    // when a model of the core that writes would take the memory of the recorder (docs/adr/0026-llama.md).
    pub fn answering(&self) -> Option<&dyn TextEngine> {
        self.text.iter().find(|engine| engine.model().is_none()).map(|engine| &**engine)
    }

    pub fn embedding(&self) -> Option<&dyn EmbeddingEngine> {
        self.embedding.iter().find(usable).map(|engine| &**engine)
    }

    // Every model of the core it holds, of every kind.
    pub(crate) fn models(&self) -> impl Iterator<Item = &Model> {
        let speech = self.speech.iter().filter_map(|engine| engine.model());
        let text = self.text.iter().filter_map(|engine| engine.model());
        speech.chain(text).chain(self.embedding.iter().filter_map(|engine| engine.model()))
    }
}

// As an app reads it: each kind, the chosen engine first, then the engines not used and why.
impl Serialize for Catalogue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Refused<'a> {
            kind: Kind,
            name: &'a str,
            why: Refusal,
        }
        #[derive(Serialize)]
        struct Told<'a> {
            speech: Vec<&'a About>,
            text: Vec<&'a About>,
            embedding: Vec<&'a About>,
            refused: Vec<Refused<'a>>,
        }
        fn kept<E: Engine + ?Sized>(engines: &[Arc<E>]) -> Vec<&About> {
            engines.iter().filter(usable).map(|engine| engine.about()).collect()
        }
        fn refused<'a, E: Engine + ?Sized>(kind: Kind, engines: &'a [Arc<E>]) -> impl Iterator<Item = Refused<'a>> {
            engines.iter().filter_map(move |engine| {
                let why = engine.model()?.refused()?;
                Some(Refused { kind, name: &engine.about().name, why })
            })
        }
        let unsupported = self.unsupported.iter();
        let unsupported = unsupported.map(|(kind, name)| Refused { kind: *kind, name, why: Refusal::Unsupported });
        Told {
            speech: kept(&self.speech),
            text: kept(&self.text),
            embedding: kept(&self.embedding),
            refused: refused(Kind::Speech, &self.speech)
                .chain(refused(Kind::Text, &self.text))
                .chain(refused(Kind::Embedding, &self.embedding))
                .chain(unsupported)
                .collect(),
        }
        .serialize(serializer)
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;

    // Hears every window as one sentence, says the same text, and gives every text the same vector.
    pub struct Fake(pub About);

    pub fn fake(name: &str, remote: bool) -> Arc<Fake> {
        Arc::new(Fake(About { name: name.into(), remote }))
    }

    impl Engine for Fake {
        fn about(&self) -> &About {
            &self.0
        }
    }

    impl SpeechEngine for Fake {
        fn longest_ms(&self) -> u32 {
            30_000
        }

        fn transcribe(&self, sound: &[i16], _: &Hint, _: &Stop) -> Result<Vec<Segment>, EngineError> {
            let to_ms = (sound.len() / 16) as u32;
            Ok(vec![Segment { from_ms: 0, to_ms, text: self.0.name.clone() }])
        }
    }

    impl TextEngine for Fake {
        fn window(&self) -> Window {
            Window { context: 4_096, reply: 1_024 }
        }

        fn tokens(&self, text: &str) -> usize {
            text.len()
        }

        fn complete(&self, _: &str, _: &str, _: &Stop) -> Result<String, EngineError> {
            Ok(self.0.name.clone())
        }
    }

    impl EmbeddingEngine for Fake {
        fn embed(&self, texts: &[&str], _: &Stop) -> Result<Vec<Vec<f32>>, EngineError> {
            Ok(texts.iter().map(|_| vec![1.0]).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::testing::fake;
    use super::*;

    fn names(catalogue: &Catalogue) -> serde_json::Value {
        let names = |engines: &serde_json::Value| -> Vec<String> {
            engines.as_array().unwrap().iter().map(|about| about["name"].as_str().unwrap().to_owned()).collect()
        };
        let told = serde_json::to_value(catalogue).unwrap();
        json!({"speech": names(&told["speech"]), "text": names(&told["text"]), "embedding": names(&told["embedding"])})
    }

    #[test]
    fn the_engines_of_the_device_come_before_the_remote_ones_then_the_order_given() {
        // The engines offered, each with whether it is remote, then the order the core keeps.
        type Case = (&'static [(&'static str, bool)], &'static [&'static str]);
        let cases: &[Case] = &[
            (&[], &[]),
            (&[("a", false)], &["a"]),
            (&[("a", true)], &["a"]),
            (&[("gateway", true), ("device", false)], &["device", "gateway"]),
            (&[("a", false), ("b", false)], &["a", "b"]),
            (&[("b", false), ("a", false)], &["b", "a"]),
            (&[("r1", true), ("d1", false), ("r2", true), ("d2", false)], &["d1", "d2", "r1", "r2"]),
        ];
        for (offered, chosen) in cases {
            let engines: Vec<_> = offered.iter().map(|(name, remote)| fake(name, *remote)).collect();
            let catalogue = Catalogue::new(
                engines.iter().map(|engine| engine.clone() as Arc<dyn SpeechEngine>).collect(),
                engines.iter().map(|engine| engine.clone() as Arc<dyn TextEngine>).collect(),
                engines.iter().map(|engine| engine.clone() as Arc<dyn EmbeddingEngine>).collect(),
            );
            assert_eq!(
                names(&catalogue),
                json!({"speech": chosen, "text": chosen, "embedding": chosen}),
                "{offered:?}"
            );
            let first = chosen.first().copied();
            assert_eq!(catalogue.speech().map(|engine| engine.about().name.as_str()), first);
            assert_eq!(catalogue.text().map(|engine| engine.about().name.as_str()), first);
            assert_eq!(catalogue.embedding().map(|engine| engine.about().name.as_str()), first);
        }
    }

    #[test]
    fn each_kind_is_chosen_on_its_own() {
        let catalogue = Catalogue::new(vec![fake("gateway", true)], vec![fake("nano", false)], vec![]);
        assert_eq!(catalogue.speech().unwrap().about(), &About { name: "gateway".into(), remote: true });
        assert_eq!(catalogue.text().unwrap().about().name, "nano");
        assert!(catalogue.embedding().is_none());
        let told = serde_json::to_value(&catalogue).unwrap();
        let expected = json!({
            "speech": [{"name": "gateway", "remote": true}],
            "text": [{"name": "nano", "remote": false}],
            "embedding": [],
            "refused": [],
        });
        assert_eq!(told, expected);
    }

    #[test]
    fn a_stop_is_seen_from_another_thread() {
        let stop = Arc::new(Stop::default());
        assert!(!stop.stopped());
        let raised = stop.clone();
        std::thread::spawn(move || raised.stop()).join().unwrap();
        assert!(stop.stopped());
    }

    #[test]
    fn an_engine_is_shared_by_the_threads_of_the_core() {
        fn shared<T: Send + Sync + ?Sized>() {}
        shared::<dyn SpeechEngine>();
        shared::<dyn TextEngine>();
        shared::<dyn EmbeddingEngine>();
        shared::<Catalogue>();
        shared::<Stop>();
    }
}
