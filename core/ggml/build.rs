// CMakeLists.txt builds whisper.cpp, its ggml, llama.cpp with the feature `llama`, and the shim the Rust side calls: the
// only C and C++ of the core. docs/adr/0019-whisper.md, docs/adr/0026-llama.md.
#![expect(clippy::expect_used, clippy::panic, reason = "a build that cannot go on stops with its message")]

use std::env;
use std::path::Path;

// Compiled C++ takes hundreds of megabytes a file: more at once fills the memory of a 14 GB laptop, and cargo would
// hand CMake one job per core.
const JOBS: usize = 4;

fn main() {
    let arch = target("ARCH");
    let os = target("OS");
    let llama = env::var_os("CARGO_FEATURE_LLAMA").is_some();
    for (submodule, wanted) in [("whisper.cpp", true), ("llama.cpp", llama)] {
        if wanted && !Path::new(submodule).join("CMakeLists.txt").exists() {
            panic!("core/ggml/{submodule} is empty: run `bash core/ggml/fetch.sh` from the repo, or ./notitia doctor");
        }
    }
    for watched in [
        "build.rs",
        "CMakeLists.txt",
        "shim",
        "whisper.cpp/CMakeLists.txt",
        "whisper.cpp/cmake",
        "whisper.cpp/src",
        "whisper.cpp/include",
        "whisper.cpp/ggml",
    ] {
        println!("cargo:rerun-if-changed={watched}");
    }
    // Only where it is built: a path that does not exist would run this script again at every build.
    if llama {
        for watched in ["llama.cpp/CMakeLists.txt", "llama.cpp/cmake", "llama.cpp/src", "llama.cpp/include"] {
            println!("cargo:rerun-if-changed={watched}");
        }
    }

    // The instructions ggml is compiled with, which the processor must have: src/lib.rs checks the same names before
    // anything is opened, so a phone without them never meets an unknown instruction.
    let features: &[&str] = match arch.as_str() {
        "aarch64" => &["dotprod", "fp16"],
        "x86_64" => &["sse4.2", "avx", "avx2", "fma", "f16c", "bmi1", "bmi2", "lzcnt"],
        _ => &[],
    };
    println!("cargo:rustc-env=NOTITIA_GGML_FEATURES={}", features.join(","));

    let mut cmake = cmake::Config::new(".");
    // Release whatever the profile of the core: ggml compiled in debug is tens of times slower.
    cmake.profile("Release");
    for (option, value) in [
        ("BUILD_SHARED_LIBS", "OFF"),
        ("CMAKE_INSTALL_LIBDIR", "lib"),
        // Built from the commit of a release: its version is the release's, without -dev.
        ("WHISPER_BUILD_IS_DEV", "OFF"),
        ("WHISPER_BUILD_TESTS", "OFF"),
        ("WHISPER_BUILD_EXAMPLES", "OFF"),
        ("WHISPER_BUILD_SERVER", "OFF"),
        ("WHISPER_ALL_WARNINGS", "OFF"),
        ("NOTITIA_LLAMA", if llama { "ON" } else { "OFF" }),
        // The library alone: its tools, its server and its common code would bring a network library and more.
        ("LLAMA_BUILD_COMMON", "OFF"),
        ("LLAMA_BUILD_TESTS", "OFF"),
        ("LLAMA_BUILD_TOOLS", "OFF"),
        ("LLAMA_BUILD_EXAMPLES", "OFF"),
        ("LLAMA_BUILD_SERVER", "OFF"),
        ("LLAMA_BUILD_APP", "OFF"),
        ("LLAMA_ALL_WARNINGS", "OFF"),
        ("GGML_ALL_WARNINGS", "OFF"),
        ("GGML_CCACHE", "OFF"),
        // Built for the processors the app runs on, never for the machine that builds it.
        ("GGML_NATIVE", "OFF"),
        // ggml's own threads: OpenMP would bring a library more, and spin cores between two windows.
        ("GGML_OPENMP", "OFF"),
        // One path of computation on every system for now: the processor alone.
        ("GGML_METAL", "OFF"),
        ("GGML_BLAS", "OFF"),
        ("GGML_ACCELERATE", "OFF"),
        ("GGML_CPU_KLEIDIAI", "OFF"),
    ] {
        cmake.define(option, value);
    }
    match arch.as_str() {
        "aarch64" => {
            cmake.define("GGML_CPU_ARM_ARCH", format!("armv8.2-a+{}", features.join("+")));
        }
        "x86_64" => {
            // On, those the processor must have; off, every other one ggml knows, whatever its default.
            for feature in features {
                if let Some(option) = x86_option(feature) {
                    cmake.define(option, "ON");
                }
            }
            for option in [
                "GGML_AVX_VNNI",
                "GGML_AVX512",
                "GGML_AVX512_VBMI",
                "GGML_AVX512_VNNI",
                "GGML_AVX512_BF16",
                "GGML_AMX_TILE",
                "GGML_AMX_INT8",
                "GGML_AMX_BF16",
            ] {
                cmake.define(option, "OFF");
            }
        }
        _ => {}
    }
    if os == "android" {
        let ndk = env::var("ANDROID_NDK_HOME")
            .or_else(|_| env::var("ANDROID_NDK_ROOT"))
            .expect("ANDROID_NDK_HOME names the NDK: cargo ndk and Gradle set it");
        let abi = match arch.as_str() {
            "aarch64" => "arm64-v8a",
            "x86_64" => "x86_64",
            other => panic!("no Android ABI for {other}"),
        };
        // The one generator the NDK supports on every machine: Gradle puts the SDK's Ninja on the PATH.
        cmake
            .generator("Ninja")
            .define("CMAKE_TOOLCHAIN_FILE", Path::new(&ndk).join("build/cmake/android.toolchain.cmake"))
            .define("ANDROID_ABI", abi)
            .define("ANDROID_PLATFORM", format!("android-{}", android_api()))
            .define("ANDROID_STL", "c++_static");
    }
    if target("ENV") == "msvc" {
        // The C runtime of Rust: two in one program would each keep their own heap. Linked in, as the app of the
        // computer asks (desktop/.cargo/config.toml), a Windows that never installed Visual C++ runs it all the same.
        let linked_in = target("FEATURE").split(',').any(|feature| feature == "crt-static");
        cmake.define("CMAKE_MSVC_RUNTIME_LIBRARY", if linked_in { "MultiThreaded" } else { "MultiThreadedDLL" });
        // Visual Studio reads the flags of the configuration alone, where the cmake crate writes those of a build with no
        // optimisation, whatever the profile: ggml computed ten times slower. CMake's own flags of a release instead.
        for language in ["C", "CXX"] {
            cmake.define(format!("CMAKE_{language}_FLAGS_RELEASE"), "/O2 /Ob2 /DNDEBUG");
        }
    }
    let jobs = env::var("NUM_JOBS").ok().and_then(|jobs| jobs.parse::<usize>().ok()).unwrap_or(JOBS).min(JOBS);
    // SAFETY: a build script runs on one thread, and nothing reads the environment while it changes. The cmake crate
    // reads NUM_JOBS to pass --parallel, and would hand make cargo's jobserver instead while CARGO_MAKEFLAGS is set.
    #[expect(unsafe_code, reason = "the cmake crate takes its parallelism from the environment alone")]
    unsafe {
        env::set_var("NUM_JOBS", jobs.to_string());
        env::remove_var("CARGO_MAKEFLAGS");
    }
    let built = cmake.build();

    println!("cargo:rustc-link-search=native={}", built.join("lib").display());
    // In the order the linker resolves them: each after what uses it.
    let libraries = ["notitia_shim", "llama", "whisper", "ggml", "ggml-cpu", "ggml-base"];
    for library in libraries.into_iter().filter(|library| llama || *library != "llama") {
        println!("cargo:rustc-link-lib=static={library}");
    }
    for library in system_libraries(&os, &target("ENV")) {
        println!("cargo:rustc-link-lib={library}");
    }
}

// What the static libraries above call of the system and of C++: a static library carries none of its own, and CMake
// tells cargo nothing. Rust's own standard library brings the C library, threads and maths everywhere.
fn system_libraries(os: &str, env: &str) -> &'static [&'static str] {
    match (os, env) {
        // ggml-cpu reads the name of the processor in the registry. MSVC brings its C++ runtime itself.
        ("windows", "msvc") => &["advapi32"],
        ("windows", _) => &["advapi32", "stdc++"],
        ("android", _) => &["c++_static", "c++abi"],
        ("macos" | "ios", _) => &["c++"],
        _ => &["stdc++"],
    }
}

// The option of ggml for an instruction. BMI1 and LZCNT have none: MSVC may emit them with AVX2, so they are asked of the
// processor all the same.
fn x86_option(feature: &str) -> Option<&'static str> {
    match feature {
        "sse4.2" => Some("GGML_SSE42"),
        "avx" => Some("GGML_AVX"),
        "avx2" => Some("GGML_AVX2"),
        "fma" => Some("GGML_FMA"),
        "f16c" => Some("GGML_F16C"),
        "bmi2" => Some("GGML_BMI2"),
        _ => None,
    }
}

// The oldest Android the app runs on, as cargo ndk builds for it (-P, from minSdk in mobile/gradle/libs.versions.toml):
// ggml must not call what came after it, and the level is written in one place.
fn android_api() -> String {
    println!("cargo:rerun-if-env-changed=ANDROID_PLATFORM");
    let level = env::var("ANDROID_PLATFORM").ok().filter(|level| level.parse::<u32>().is_ok());
    level.expect("cargo ndk -P names the API level the app runs on, in ANDROID_PLATFORM")
}

fn target(what: &str) -> String {
    env::var(format!("CARGO_CFG_TARGET_{what}")).unwrap_or_default()
}
