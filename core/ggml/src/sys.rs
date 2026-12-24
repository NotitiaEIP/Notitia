// The functions of shim/notitia.h, as declared there. Only src/whisper.rs and src/llama.rs call them.

use std::ffi::{c_char, c_int, c_void};

pub const OK: c_int = 0;
pub const MISSING: c_int = 1;
pub const STOPPED: c_int = 3;
pub const FAILED: c_int = 4;

// Opaque: its fields belong to the shim.
#[repr(C)]
pub struct Whisper {
    _private: [u8; 0],
}

#[cfg(feature = "llama")]
#[repr(C)]
pub struct Llama {
    _private: [u8; 0],
}

pub type Stopped = extern "C" fn(stop: *mut c_void) -> bool;

unsafe extern "C" {
    pub fn notitia_whisper_version() -> *const c_char;

    pub fn notitia_swallowed() -> u64;

    pub fn notitia_whisper_open(
        path: *const c_char,
        threads: c_int,
        stopped: Stopped,
        stop: *mut c_void,
        model: *mut *mut Whisper,
    ) -> c_int;

    pub fn notitia_whisper_close(model: *mut Whisper);

    pub fn notitia_whisper_run(
        model: *mut Whisper,
        samples: *const f32,
        count: c_int,
        language: *const c_char,
        prompt: *const c_char,
        stopped: Stopped,
        stop: *mut c_void,
        segments: *mut c_int,
    ) -> c_int;

    pub fn notitia_whisper_segment(
        model: *mut Whisper,
        segment: c_int,
        from: *mut i64,
        to: *mut i64,
        text: *mut *const c_char,
    ) -> c_int;
}

#[cfg(feature = "llama")]
unsafe extern "C" {
    pub fn notitia_llama_open(
        path: *const c_char,
        context: c_int,
        threads: c_int,
        stopped: Stopped,
        stop: *mut c_void,
        model: *mut *mut Llama,
    ) -> c_int;

    pub fn notitia_llama_close(model: *mut Llama);

    pub fn notitia_llama_tokens(model: *mut Llama, text: *const c_char, count: *mut c_int) -> c_int;

    pub fn notitia_llama_write(
        model: *mut Llama,
        prompt: *const c_char,
        longest: c_int,
        repetition: f32,
        stopped: Stopped,
        stop: *mut c_void,
        reply: *mut *const c_char,
    ) -> c_int;
}
