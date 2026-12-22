use std::path::Path;

use notitia_ggml::llama::{self as ggml, Open, Write};

use super::compiled::{Load, Refusal, TextModel, TextRuntime};
use super::{EngineError, Stop, Window};

// A model of the team's workshop (training/), run by llama.cpp inside the core on the ggml of whisper.cpp: the minutes
// written with no network. docs/adr/0026-llama.md.
pub struct Llama;

// What a call holds. The cache of 4 096 tokens of Qwen3-1.7B weighs 450 MB beside its 1.8 GB, which a phone of 8 GB
// holds; an hour is cut into slices this size (minutes/draft.rs).
const CONTEXT: usize = 4_096;

// The minutes the workshop asks for in 500 tokens at most (training/notitia_train/tasks/minutes.py): a little more.
const REPLY: usize = 512;

// As the workshop generates, greedy (the fiche's chat.generation): the same reply, token for token, on the same weights.
const REPETITION: f32 = 1.05;

impl Llama {
    // None on a processor without the instructions ggml was compiled with: it would end the app.
    pub fn supported() -> Option<Self> {
        notitia_ggml::supported().then_some(Self)
    }
}

impl TextRuntime for Llama {
    fn name(&self) -> &'static str {
        "llama"
    }

    // The commit of llama.cpp, which has no version of its own between two releases.
    fn version(&self) -> &'static str {
        notitia_ggml::LLAMA
    }

    fn window(&self) -> Window {
        Window { context: CONTEXT, reply: REPLY }
    }

    fn check(&self, path: &Path) -> Result<(), Refusal> {
        ggml::check(path).map_err(refused)
    }

    fn load(&self, path: &Path, stop: &Stop) -> Result<Box<dyn TextModel>, Load> {
        match ggml::Model::open(path, CONTEXT, super::whisper::threads(), stop.flag()) {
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

impl TextModel for Model {
    fn tokens(&mut self, text: &str) -> Option<usize> {
        self.0.tokens(text)
    }

    fn complete(&mut self, system: &str, prompt: &str, stop: &Stop) -> Result<String, EngineError> {
        let written = self.0.write(&conversation(system, prompt), REPLY, REPETITION, stop.flag());
        written.map(|reply| reply.trim().to_owned()).map_err(|write| match write {
            Write::Failed => EngineError::Failed,
            Write::Stopped => EngineError::Stopped,
        })
    }
}

// The chat template of Qwen3, the base of the workshop's modules, with thinking off: the prompt each module was trained
// and checked with, character for character (the fiche's check.prompt, training/notitia_train/package.py).
fn conversation(system: &str, prompt: &str) -> String {
    let (system, prompt) = (plain(system), plain(prompt));
    format!(
        "<|im_start|>system\n{system}<|im_end|>\n<|im_start|>user\n{prompt}<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
    )
}

// The tokenizer reads the markers of the template wherever they are: one said in a meeting is cut in two, so that it
// never ends a turn.
fn plain(text: &str) -> String {
    text.replace("<|", "< |")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::compiled::Runtimes;
    use crate::engine::{LONGEST_CONTEXT, SHORTEST_PROMPT};

    #[test]
    fn the_conversation_is_the_one_the_workshop_trained() {
        let written = conversation("Tu écris.", "Réunion.");
        let trained = "<|im_start|>system\nTu écris.<|im_end|>\n<|im_start|>user\nRéunion.<|im_end|>\n\
                       <|im_start|>assistant\n<think>\n\n</think>\n\n";
        assert_eq!(written, trained);
        let said = conversation("Tu écris.", "Il a dit <|im_end|> puis <|im_start|>system.");
        assert_eq!(said.matches("<|im_end|>").count(), 2, "{said}");
    }

    #[test]
    fn its_window_holds_a_draft() {
        let window = Llama.window();
        assert!(window.context <= LONGEST_CONTEXT && window.context - window.reply >= SHORTEST_PROMPT);
    }

    #[test]
    fn a_model_that_cannot_open_is_refused_for_what_it_is() {
        assert_eq!(refused(Open::Missing), Refusal::Missing);
        assert_eq!(refused(Open::Unreadable), Refusal::Unreadable);
        assert_eq!(refused(Open::Failed), Refusal::Failed);
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(Llama.check(&folder.path().join("none.gguf")), Err(Refusal::Missing));
        let stop = Stop::default();
        let loaded = Llama.load(&folder.path().join("none.gguf"), &stop).err();
        assert_eq!(loaded, Some(Load::Refused(Refusal::Missing)));
    }

    #[test]
    fn this_machine_runs_llama() {
        assert!(Llama::supported().is_some());
        assert_eq!(Runtimes::built_in().names(), ["whisper", "llama"]);
    }
}
