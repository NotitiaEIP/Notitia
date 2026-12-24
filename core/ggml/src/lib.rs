// The models the core runs, in C and C++, behind safe functions: the one crate of the core that holds unsafe code, each
// block saying why it holds. The core reaches it through its features `whisper` (src/engine/whisper.rs) and `llama`
// (src/engine/llama.rs). docs/adr/0019-whisper.md, docs/adr/0026-llama.md.
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "llama")]
pub mod llama;
mod sys;
pub mod whisper;

// The version of whisper.cpp the submodule is pinned at, written once: a submodule moved by hand fails a test.
pub const WHISPER: &str = "1.9.6";

// The commit of llama.cpp the submodule is pinned at, the one whisper.cpp builds with its own ggml: llama.cpp has no
// version of its own between two releases. A submodule moved by hand fails a test.
#[cfg(feature = "llama")]
pub const LLAMA: &str = "a956a852c9c8bc1fb07206364838ddef299178c0";

// Read by ggml between two steps of its work, on its own threads.
extern "C" fn stopped(stop: *mut c_void) -> bool {
    // SAFETY: `stop` is the flag a call borrows for all of its length; it is only read, and never unwinds.
    unsafe { &*stop.cast::<AtomicBool>() }.load(Ordering::Relaxed)
}

fn flag(stop: &AtomicBool) -> *mut c_void {
    ptr::from_ref(stop).cast_mut().cast()
}

// The instructions ggml is compiled with (build.rs): without one of them, the first model would end the app on an
// instruction this processor does not know.
const FEATURES: &str = env!("NOTITIA_GGML_FEATURES");

// Whether this processor runs what this crate compiled. Checked before any model is opened.
pub fn supported() -> bool {
    cfg!(any(target_arch = "aarch64", target_arch = "x86_64"))
        && FEATURES.split(',').all(|feature| has(feature) == Some(true))
}

// None for an instruction this crate does not know how to look for: then the processor is never trusted with it.
fn has(feature: &str) -> Option<bool> {
    #[cfg(target_arch = "aarch64")]
    {
        use std::arch::is_aarch64_feature_detected as detected;
        match feature {
            "dotprod" => Some(detected!("dotprod")),
            "fp16" => Some(detected!("fp16")),
            _ => None,
        }
    }
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::is_x86_feature_detected as detected;
        match feature {
            "sse4.2" => Some(detected!("sse4.2")),
            "avx" => Some(detected!("avx")),
            "avx2" => Some(detected!("avx2")),
            "fma" => Some(detected!("fma")),
            "f16c" => Some(detected!("f16c")),
            "bmi1" => Some(detected!("bmi1")),
            "bmi2" => Some(detected!("bmi2")),
            "lzcnt" => Some(detected!("lzcnt")),
            _ => None,
        }
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        let _ = feature;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_instruction_ggml_is_compiled_with_is_looked_for() {
        assert!(!FEATURES.is_empty());
        for feature in FEATURES.split(',') {
            assert!(has(feature).is_some(), "{feature}");
        }
    }

    // The machines that build and test the core, and the phones of the team: each has them.
    #[test]
    fn this_machine_runs_what_was_compiled() {
        assert!(supported());
    }
}
