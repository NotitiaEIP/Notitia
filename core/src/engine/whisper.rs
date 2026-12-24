use std::path::Path;

use notitia_ggml::whisper::{self as ggml, Hear, Open};

use super::compiled::{Load, Refusal, SpeechModel, SpeechRuntime};
use super::{EngineError, Hint, Segment, Stop};

// Whisper, run by whisper.cpp inside the core (the crate notitia-ggml): the open model of the computers, and of the
// phones without a model of their own system. docs/adr/0019-whisper.md.
pub struct Whisper;

// What the model hears in one call: the 30 s it was trained on.
const LONGEST_MS: u32 = 30_000;

// Two cores are left to the app: the microphone and the encoder of the recorder must keep up while a meeting is heard
// live, or the recording is cut. Four at most until the phones are measured with more (docs/adr/0019-whisper.md).
pub(super) fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |cores| cores.get()).saturating_sub(2).clamp(1, 4)
}

impl Whisper {
    // None on a processor without the instructions whisper.cpp was compiled with: it would end the app.
    pub fn supported() -> Option<Self> {
        notitia_ggml::supported().then_some(Self)
    }
}

impl SpeechRuntime for Whisper {
    fn name(&self) -> &'static str {
        "whisper"
    }

    fn version(&self) -> &'static str {
        ggml::version()
    }

    fn longest_ms(&self) -> u32 {
        LONGEST_MS
    }

    fn check(&self, path: &Path) -> Result<(), Refusal> {
        ggml::check(path).map_err(refused)
    }

    fn load(&self, path: &Path, stop: &Stop) -> Result<Box<dyn SpeechModel>, Load> {
        match ggml::Model::open(path, threads(), stop.flag()) {
            Ok(model) => Ok(Box::new(Model(model))),
            Err(Open::Stopped) => Err(Load::Stopped),
            Err(open) => Err(Load::Refused(refused(open))),
        }
    }
}

fn refused(open: Open) -> Refusal {
    match open {
        Open::Missing => Refusal::Missing,
        Open::Failed => Refusal::Failed,
        Open::Unreadable | Open::Stopped => Refusal::Unreadable,
    }
}

struct Model(ggml::Model);

impl SpeechModel for Model {
    // The end of what was said before keeps the model on the names and the words of the meeting. Each window stands
    // alone otherwise, the same after a launch. speech/text.rs cleans what the model makes up.
    fn transcribe(&mut self, sound: &[i16], hint: &Hint, stop: &Stop) -> Result<Vec<Segment>, EngineError> {
        let samples: Vec<f32> = sound.iter().map(|sample| f32::from(*sample) / 32_768.0).collect();
        let heard =
            self.0.transcribe(&samples, hint.language, hint.previous, stop.flag()).map_err(|hear| match hear {
                Hear::Failed => EngineError::Failed,
                Hear::Stopped => EngineError::Stopped,
            })?;
        let segments = heard.into_iter().map(|said| Segment {
            from_ms: milliseconds(said.from_cs),
            to_ms: milliseconds(said.to_cs),
            text: said.text,
        });
        Ok(segments.collect())
    }
}

// whisper.cpp counts hundredths of a second. Brought into the window afterwards (CompiledSpeech).
fn milliseconds(hundredths: i64) -> u32 {
    u32::try_from(hundredths.max(0).saturating_mul(10)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::compiled::Runtimes;

    #[test]
    fn hundredths_of_whisper_become_milliseconds() {
        assert_eq!(milliseconds(0), 0);
        assert_eq!(milliseconds(123), 1_230);
        assert_eq!(milliseconds(-5), 0);
        assert_eq!(milliseconds(i64::MAX), u32::MAX);
    }

    #[test]
    fn a_model_that_cannot_open_is_refused_for_what_it_is() {
        assert_eq!(refused(Open::Missing), Refusal::Missing);
        assert_eq!(refused(Open::Unreadable), Refusal::Unreadable);
        assert_eq!(refused(Open::Failed), Refusal::Failed);
        let folder = tempfile::tempdir().unwrap();
        let whisper = Whisper;
        assert_eq!(whisper.check(&folder.path().join("none.bin")), Err(Refusal::Missing));
        let stop = Stop::default();
        assert_eq!(whisper.load(&folder.path().join("none.bin"), &stop).err(), Some(Load::Refused(Refusal::Missing)));
    }

    #[test]
    fn whisper_leaves_two_cores_to_the_app_and_takes_four_at_most() {
        assert!((1..=4).contains(&threads()));
    }

    // The machines that build the core run it: the CI's, the team's laptops and phones.
    #[test]
    fn this_machine_runs_whisper() {
        assert!(Whisper::supported().is_some());
        assert_eq!(Runtimes::built_in().names()[0], "whisper");
        assert_eq!(Whisper.version(), notitia_ggml::WHISPER);
    }
}
