use std::ffi::{CStr, CString, c_int};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::atomic::AtomicBool;

use crate::{flag, stopped, sys};

// Why a model is not open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Open {
    Missing,
    // A file, but not a model llama.cpp reads whole: cut, of another kind, or of an architecture it does not know.
    Unreadable,
    // Asked to stop while it was read.
    Stopped,
    // A model it reads, that it could not open now: memory, most likely.
    Failed,
}

// Why a reply is not written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Write {
    // Longer than the context holds, or a fault of the model.
    Failed,
    Stopped,
}

// The smallest model that writes minutes, Qwen3-0.6B in 4 bits, weighs 400 MB: a file shorter than this was cut, or is
// not one.
const SMALLEST: u64 = 64 * 1024 * 1024;

// "GGUF", its version, then how many tensors and keys follow (ggml/include/gguf.h).
const MAGIC: &[u8; 4] = b"GGUF";
const HEAD: usize = 4 + 4 + 8 + 8;
// What ggml reads: the first version, long gone, it refuses.
const VERSIONS: [u32; 2] = [2, 3];
// Far past what any model holds: a count beyond is garbage, which llama.cpp would try to allocate.
const MOST: u64 = 1 << 20;

// Cheap, from any thread: the file is there, long enough, and its head is one of a GGUF. What lies further, the tensors
// cut or an architecture llama.cpp does not know, refuses the model when it loads, without ending the app.
pub fn check(path: &Path) -> Result<(), Open> {
    let mut file = File::open(path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => Open::Missing,
        _ => Open::Unreadable,
    })?;
    let long = file.metadata().is_ok_and(|metadata| metadata.is_file() && metadata.len() >= SMALLEST);
    let mut head = [0; HEAD];
    if !long || file.read_exact(&mut head).is_err() {
        return Err(Open::Unreadable);
    }
    let number = |at: usize| u64::from_le_bytes(head[at..at + 8].try_into().unwrap_or_default());
    let version = u32::from_le_bytes(head[4..8].try_into().unwrap_or_default());
    let gguf = head.starts_with(MAGIC)
        && VERSIONS.contains(&version)
        && (1..MOST).contains(&number(8))
        && (1..MOST).contains(&number(16));
    if gguf { Ok(()) } else { Err(Open::Unreadable) }
}

// One model and the context its calls reuse, so that no call allocates its cache again.
pub struct Model {
    raw: NonNull<sys::Llama>,
}

// SAFETY: the model and its context are only reached through &mut self, one call at a time, and llama.cpp keeps no
// state tied to the thread that opened them.
unsafe impl Send for Model {}

impl Model {
    // Seconds and hundreds of megabytes: on the thread of the work. `stop` is read between two tensors. `context`: the
    // tokens a call holds, its prompt and its reply.
    pub fn open(path: &Path, context: usize, threads: usize, stop: &AtomicBool) -> Result<Self, Open> {
        check(path)?;
        Self::read(path, context, threads, stop)
    }

    // The library itself, past the check: the tests reach it with files the check would refuse.
    fn read(path: &Path, context: usize, threads: usize, stop: &AtomicBool) -> Result<Self, Open> {
        let path = path.to_str().and_then(|path| CString::new(path).ok()).ok_or(Open::Unreadable)?;
        let context = c_int::try_from(context).map_err(|_| Open::Failed)?;
        let threads = c_int::try_from(threads.max(1)).unwrap_or(c_int::MAX);
        let mut raw = ptr::null_mut();
        // SAFETY: the path and the stop outlive the call, which writes `raw` on success alone.
        let opened =
            unsafe { sys::notitia_llama_open(path.as_ptr(), context, threads, stopped, flag(stop), &raw mut raw) };
        match (opened, NonNull::new(raw)) {
            (sys::OK, Some(raw)) => Ok(Self { raw }),
            (sys::MISSING, _) => Err(Open::Missing),
            (sys::STOPPED, _) => Err(Open::Stopped),
            (sys::FAILED, _) => Err(Open::Failed),
            _ => Err(Open::Unreadable),
        }
    }

    // None for a text no prompt can carry: one that holds a NUL.
    pub fn tokens(&mut self, text: &str) -> Option<usize> {
        let text = CString::new(text).ok()?;
        let mut count: c_int = 0;
        // SAFETY: the model is held by &mut self for the call; the text outlives it.
        let counted = unsafe { sys::notitia_llama_tokens(self.raw.as_ptr(), text.as_ptr(), &raw mut count) };
        (counted == sys::OK).then(|| usize::try_from(count).ok()).flatten()
    }

    // `prompt`: the whole conversation, as the model's chat template writes it. At most `longest` tokens, greedy, each
    // token already in the context made less likely by `repetition`.
    pub fn write(&mut self, prompt: &str, longest: usize, repetition: f32, stop: &AtomicBool) -> Result<String, Write> {
        let prompt = CString::new(prompt).map_err(|_| Write::Failed)?;
        let longest = c_int::try_from(longest).map_err(|_| Write::Failed)?;
        let mut reply = ptr::null();
        // SAFETY: the model is held by &mut self for the call; the prompt and the stop outlive it.
        let written = unsafe {
            sys::notitia_llama_write(
                self.raw.as_ptr(),
                prompt.as_ptr(),
                longest,
                repetition,
                stopped,
                flag(stop),
                &raw mut reply,
            )
        };
        match written {
            sys::OK if !reply.is_null() => {
                // SAFETY: a string of the model ending in NUL, valid until the next call, copied at once. A reply cut
                // inside a letter by `longest` keeps a replacement character.
                Ok(unsafe { CStr::from_ptr(reply) }.to_string_lossy().into_owned())
            }
            sys::STOPPED => Err(Write::Stopped),
            _ => Err(Write::Failed),
        }
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: the model is ours, and dropped once.
        unsafe { sys::notitia_llama_close(self.raw.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    // A head as llama.cpp's converter writes it for Qwen3-1.7B: version 3, 310 tensors, 33 keys.
    fn qwen() -> Vec<u8> {
        let mut head = MAGIC.to_vec();
        head.extend_from_slice(&3_u32.to_le_bytes());
        head.extend_from_slice(&310_u64.to_le_bytes());
        head.extend_from_slice(&33_u64.to_le_bytes());
        head
    }

    // A file of this head and zeros, as long as a model: the check reads no further than the head.
    fn model_like(folder: &Path, name: &str, head: &[u8]) -> std::path::PathBuf {
        let path = folder.join(name);
        fs::write(&path, head).unwrap();
        File::options().write(true).open(&path).unwrap().set_len(SMALLEST).unwrap();
        path
    }

    #[test]
    fn a_head_llama_reads_passes_the_check() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(check(&model_like(folder.path(), "qwen.gguf", &qwen())), Ok(()));
    }

    #[test]
    fn a_file_missing_cut_or_of_another_kind_is_refused_before_llama_reads_it() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(check(&folder.path().join("none.gguf")), Err(Open::Missing));
        assert_eq!(check(folder.path()), Err(Open::Unreadable), "a folder");
        let short = folder.path().join("short.gguf");
        fs::write(&short, qwen()).unwrap();
        assert_eq!(check(&short), Err(Open::Unreadable), "cut after its head");
        let wrong: [(usize, &[u8]); 6] = [
            (0, b"GGML"),
            (4, &1_u32.to_le_bytes()),
            (4, &4_u32.to_le_bytes()),
            (8, &0_u64.to_le_bytes()),
            (8, &u64::MAX.to_le_bytes()),
            (16, &(1_u64 << 40).to_le_bytes()),
        ];
        for (at, bytes) in wrong {
            let mut head = qwen();
            head[at..at + bytes.len()].copy_from_slice(bytes);
            assert_eq!(check(&model_like(folder.path(), "wrong.gguf", &head)), Err(Open::Unreadable), "{at}");
        }
        let mut whisper = qwen();
        whisper[..4].copy_from_slice(&0x6767_6d6c_u32.to_le_bytes());
        assert_eq!(check(&model_like(folder.path(), "ggml-small.bin", &whisper)), Err(Open::Unreadable));
    }

    #[test]
    fn a_file_llama_cannot_read_is_refused_without_ending_the_process() {
        let folder = tempfile::tempdir().unwrap();
        let named = folder.path().join("Clément é");
        fs::create_dir(&named).unwrap();
        let stop = AtomicBool::new(false);
        // Past the check: a GGUF head with nothing behind it, then a file that is no model at all.
        let cut = named.join("coupé.gguf");
        fs::write(&cut, qwen()).unwrap();
        assert_eq!(Model::read(&cut, 512, 1, &stop).err(), Some(Open::Unreadable));
        let text = named.join("modèle.gguf");
        fs::write(&text, b"not a model at all").unwrap();
        assert_eq!(Model::read(&text, 512, 1, &stop).err(), Some(Open::Unreadable));
        assert_eq!(Model::read(&named.join("absent.gguf"), 512, 1, &stop).err(), Some(Open::Missing));
    }

    // Read in the submodule's git folder, or the one its .git file names: the core starts no program, git least of all.
    #[test]
    fn the_commit_built_is_the_one_pinned() {
        let dot_git = Path::new(env!("CARGO_MANIFEST_DIR")).join("llama.cpp/.git");
        let folder = match fs::read_to_string(&dot_git) {
            Ok(named) => Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("llama.cpp")
                .join(named.trim().trim_start_matches("gitdir: ")),
            Err(_) => dot_git,
        };
        assert_eq!(fs::read_to_string(folder.join("HEAD")).unwrap().trim(), crate::LLAMA);
    }
}
