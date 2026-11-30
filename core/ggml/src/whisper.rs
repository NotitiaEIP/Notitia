use std::ffi::{CStr, CString, c_int, c_void};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::sys;

// Why a model is not open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Open {
    Missing,
    // A file, but not a model whisper.cpp reads whole: cut, of another kind, or that it would refuse by ending the app.
    Unreadable,
    // Asked to stop while it was read.
    Stopped,
    // A model it reads, that it could not open now: memory, most likely.
    Failed,
}

// Why a window is not heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hear {
    Failed,
    Stopped,
}

// Carries what was said: no Debug outside the tests (product rule 1).
#[cfg_attr(test, derive(Debug, PartialEq))]
pub struct Segment {
    // In hundredths of a second from the start of the window, as whisper.cpp counts.
    pub from_cs: i64,
    pub to_cs: i64,
    pub text: String,
}

// The smallest Whisper model, tiny quantised, weighs 31 MB: a file shorter than this was cut, and whisper.cpp takes a
// file cut after its header for the empty model of its own tests.
const SMALLEST: u64 = 16 * 1024 * 1024;

// "ggml", as whisper.cpp writes the head of its models (GGML_FILE_MAGIC, little-endian), then eleven numbers.
const MAGIC: u32 = 0x6767_6d6c;
const HEAD: usize = 4 + 11 * 4;

// The kinds of weights whisper.cpp reads (enum ggml_ftype). Another ends the app in ggml (GGML_ASSERT) rather than
// failing: it is refused here, before whisper.cpp sees it.
const WEIGHTS: &[i32] = &[0, 1, 2, 3, 7, 8, 9, 10, 11, 12, 13, 14];
// Past GGML_QNT_VERSION, quantised weights of a newer ggml.
const NEWEST_QUANTISATION: i32 = 2;

pub fn version() -> &'static str {
    // SAFETY: the shim returns whisper_version(), a string literal of the library, valid for the whole process.
    unsafe { CStr::from_ptr(sys::notitia_whisper_version()) }.to_str().unwrap_or("")
}

// What whisper.cpp and ggml wanted to log, and that nobody saw.
pub fn swallowed() -> u64 {
    // SAFETY: reads an atomic counter of the shim.
    unsafe { sys::notitia_swallowed() }
}

// Cheap, from any thread: the file is there, long enough, and its head is one whisper.cpp reads without ending the
// app. A fault further in is for the guard of the core (src/pipeline/guard.rs).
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
    if u32::from_le_bytes([head[0], head[1], head[2], head[3]]) != MAGIC {
        return Err(Open::Unreadable);
    }
    let numbers: Vec<i32> = head[4..].as_chunks::<4>().0.iter().map(|bytes| i32::from_le_bytes(*bytes)).collect();
    let [
        vocab,
        audio_ctx,
        audio_state,
        audio_heads,
        audio_layers,
        text_ctx,
        text_state,
        text_heads,
        text_layers,
        mels,
        kind,
    ] = numbers[..]
    else {
        return Err(Open::Unreadable);
    };
    // As OpenAI's models are, every size from tiny to large-v3-turbo.
    let whisper = (51_864..=51_866).contains(&vocab)
        && audio_ctx == 1_500
        && text_ctx == 448
        && audio_state == text_state
        && [384, 512, 768, 1_024, 1_280].contains(&audio_state)
        && audio_heads > 0
        && audio_state % audio_heads == 0
        && text_heads > 0
        && text_state % text_heads == 0
        && [4, 6, 12, 24, 32].contains(&audio_layers)
        && (2..=32).contains(&text_layers)
        && [80, 128].contains(&mels)
        && (0..=NEWEST_QUANTISATION).contains(&(kind / 1_000))
        && WEIGHTS.contains(&(kind % 1_000));
    if whisper { Ok(()) } else { Err(Open::Unreadable) }
}

// One model and the state its calls reuse, so that no window allocates its buffers again.
pub struct Model {
    raw: NonNull<sys::Whisper>,
}

// SAFETY: the context and its state are only reached through &mut self, one call at a time, and whisper.cpp keeps no
// state tied to the thread that opened them.
unsafe impl Send for Model {}

// Read by ggml between two steps of its work, on its own threads.
extern "C" fn stopped(stop: *mut c_void) -> bool {
    // SAFETY: `stop` is the flag a call borrows for all of its length; it is only read, and never unwinds.
    unsafe { &*stop.cast::<AtomicBool>() }.load(Ordering::Relaxed)
}

fn flag(stop: &AtomicBool) -> *mut c_void {
    ptr::from_ref(stop).cast_mut().cast()
}

impl Model {
    // Seconds and hundreds of megabytes: on the thread of the work. `stop` is read between two tensors.
    pub fn open(path: &Path, threads: usize, stop: &AtomicBool) -> Result<Self, Open> {
        check(path)?;
        Self::read(path, threads, stop)
    }

    // The library itself, past the check: the tests reach it with files the check would refuse.
    fn read(path: &Path, threads: usize, stop: &AtomicBool) -> Result<Self, Open> {
        let path = path.to_str().and_then(|path| CString::new(path).ok()).ok_or(Open::Unreadable)?;
        let threads = c_int::try_from(threads.max(1)).unwrap_or(c_int::MAX);
        let mut raw = ptr::null_mut();
        // SAFETY: the path and the stop outlive the call, which writes `raw` on success alone.
        let opened = unsafe { sys::notitia_whisper_open(path.as_ptr(), threads, stopped, flag(stop), &raw mut raw) };
        match (opened, NonNull::new(raw)) {
            (sys::OK, Some(raw)) => Ok(Self { raw }),
            (sys::MISSING, _) => Err(Open::Missing),
            (sys::STOPPED, _) => Err(Open::Stopped),
            (sys::FAILED, _) => Err(Open::Failed),
            _ => Err(Open::Unreadable),
        }
    }

    // One window, 16 kHz on one channel, as floats from -1 to 1.
    pub fn transcribe(
        &mut self,
        samples: &[f32],
        language: &str,
        prompt: &str,
        stop: &AtomicBool,
    ) -> Result<Vec<Segment>, Hear> {
        let count = c_int::try_from(samples.len()).map_err(|_| Hear::Failed)?;
        let language = CString::new(language).map_err(|_| Hear::Failed)?;
        // Cut at a NUL rather than lost: the end of what was said before only keeps the model on its words.
        let prompt = CString::new(prompt.split('\0').next().unwrap_or_default()).map_err(|_| Hear::Failed)?;
        let mut segments: c_int = 0;
        // SAFETY: the model is held by &mut self for the call; the samples, the strings and the stop outlive it.
        let ran = unsafe {
            sys::notitia_whisper_run(
                self.raw.as_ptr(),
                samples.as_ptr(),
                count,
                language.as_ptr(),
                prompt.as_ptr(),
                stopped,
                flag(stop),
                &raw mut segments,
            )
        };
        match ran {
            sys::OK => (0..segments).map(|segment| self.segment(segment)).collect(),
            sys::STOPPED => Err(Hear::Stopped),
            _ => Err(Hear::Failed),
        }
    }

    fn segment(&mut self, segment: c_int) -> Result<Segment, Hear> {
        let (mut from_cs, mut to_cs, mut text) = (0, 0, ptr::null());
        // SAFETY: the shim writes the three on success alone, from the state this model holds.
        let read = unsafe {
            sys::notitia_whisper_segment(self.raw.as_ptr(), segment, &raw mut from_cs, &raw mut to_cs, &raw mut text)
        };
        if read != sys::OK || text.is_null() {
            return Err(Hear::Failed);
        }
        // SAFETY: a string of the state ending in NUL, valid until the next run, copied at once. A word cut inside a
        // letter is kept as a replacement character.
        let text = unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned();
        Ok(Segment { from_cs, to_cs, text })
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        // SAFETY: the model is ours, and dropped once.
        unsafe { sys::notitia_whisper_close(self.raw.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    // A head as the small model of whisper.cpp writes it, q5_1.
    fn small() -> Vec<u8> {
        let numbers: [i32; 11] = [51_865, 1_500, 768, 12, 12, 448, 768, 12, 12, 80, 1_009];
        let mut head = MAGIC.to_le_bytes().to_vec();
        numbers.iter().for_each(|number| head.extend_from_slice(&number.to_le_bytes()));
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
    fn a_head_whisper_reads_passes_the_check() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(check(&model_like(folder.path(), "small.bin", &small())), Ok(()));
    }

    #[test]
    fn a_file_missing_cut_or_of_another_kind_is_refused_before_whisper_reads_it() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(check(&folder.path().join("none.bin")), Err(Open::Missing));
        assert_eq!(check(folder.path()), Err(Open::Unreadable), "a folder");
        let short = folder.path().join("short.bin");
        fs::write(&short, small()).unwrap();
        assert_eq!(check(&short), Err(Open::Unreadable), "cut after its head");
        // Each number of the head changed to one whisper.cpp would read as garbage, or end the app on.
        let wrong: [(usize, i32); 9] =
            [(0, 32_000), (1, 3_000), (2, 700), (3, 0), (4, 5), (6, 512), (9, 40), (10, 1_004), (10, 3_009)];
        for (at, value) in wrong {
            let mut head = small();
            head[4 + at * 4..8 + at * 4].copy_from_slice(&value.to_le_bytes());
            assert_eq!(check(&model_like(folder.path(), "wrong.bin", &head)), Err(Open::Unreadable), "{at}: {value}");
        }
        let mut gguf = small();
        gguf[..4].copy_from_slice(b"GGUF");
        assert_eq!(check(&model_like(folder.path(), "llama.gguf", &gguf)), Err(Open::Unreadable));
    }

    #[test]
    fn a_path_with_accents_is_opened() {
        let folder = tempfile::tempdir().unwrap();
        let named = folder.path().join("Clément é");
        fs::create_dir(&named).unwrap();
        // Read by the shim itself, past the check: a file that is not a model, so whisper.cpp stops at its head.
        let path = named.join("modèle.bin");
        fs::write(&path, b"not a model at all").unwrap();
        let stop = AtomicBool::new(false);
        assert_eq!(Model::read(&path, 1, &stop).err(), Some(Open::Unreadable), "found, then refused");
        assert_eq!(Model::read(&named.join("absent.bin"), 1, &stop).err(), Some(Open::Missing));
    }

    #[test]
    fn the_version_built_is_the_one_pinned() {
        assert_eq!(version(), crate::WHISPER);
    }
}
