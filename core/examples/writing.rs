// What a module of the workshop costs written by llama.cpp in the core (T-105). Its fiche (training/: run package
// --gguf) holds a check of each task, the reply the workshop's transformers wrote: each is asked again of the GGUF
// through the core, and compared. The replies are compared, never printed: a fiche may one day come of real meetings.
// No model is in the repo (docs/adr/0026-llama.md says where they come from). Optimised as an app is:
//     cargo run --release --features llama --example writing -- <model.gguf> <fiche.json>
#![expect(clippy::print_stdout, clippy::disallowed_methods, reason = "a measure reads the clock and prints")]

use std::error::Error;
use std::path::PathBuf;
use std::time::Instant;

use notitia::engine::Stop;
use notitia::engine::compiled::TextRuntime;
use notitia::engine::llama::Llama;
use serde_json::Value;

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = std::env::args().skip(1).map(PathBuf::from);
    let (Some(model), Some(fiche)) = (arguments.next(), arguments.next()) else {
        return Err("cargo run --release --features llama --example writing -- <model.gguf> <fiche.json>".into());
    };
    let fiche: Value = serde_json::from_slice(&std::fs::read(fiche)?)?;
    let llama = Llama::supported().ok_or("this processor lacks the instructions ggml was compiled with")?;
    let stop = Stop::default();
    let began = Instant::now();
    let mut loaded = llama.load(&model, &stop).map_err(|load| format!("not loaded: {load:?}"))?;
    println!("Loaded in {:.1} s", began.elapsed().as_secs_f64());
    for post in fiche["posts"].as_array().ok_or("a fiche lists its posts")? {
        let (Some(role), Some(system), Some(user), Some(expected)) = (
            post["role"].as_str(),
            post["system"].as_str(),
            post["check"]["user"].as_str(),
            post["check"]["reply"].as_str(),
        ) else {
            continue;
        };
        let read = loaded.tokens(system).unwrap_or_default() + loaded.tokens(user).unwrap_or_default();
        let began = Instant::now();
        let reply = loaded.complete(system, user, &stop).map_err(|error| format!("{role}: {error:?}"))?;
        let seconds = began.elapsed().as_secs_f64();
        let written = loaded.tokens(&reply).unwrap_or_default();
        let same = match reply.chars().zip(expected.trim().chars()).position(|(got, wanted)| got != wanted) {
            None if reply.chars().count() == expected.trim().chars().count() => "the same".to_owned(),
            None => format!("{} characters where the workshop wrote {}", reply.chars().count(), expected.trim().len()),
            Some(at) => format!("parts from the workshop's at character {at}"),
        };
        let markers = if markers(&reply) == markers(expected) {
            "the same markers".to_owned()
        } else {
            format!("markers {:?} where the workshop wrote {:?}", markers(&reply), markers(expected))
        };
        println!("{role}: {read} tokens read, {written} written in {seconds:.1} s, {same}, {markers}");
    }
    Ok(())
}

// What the core reads of a reply (SUMMARY:, DECISION:, ACTION:…), line by line, without what follows them.
fn markers(reply: &str) -> Vec<&str> {
    let upper = |marker: &&str| !marker.is_empty() && marker.chars().all(|c| c.is_ascii_uppercase() || c == '_');
    reply.lines().filter_map(|line| line.trim().split_once(':').map(|(marker, _)| marker)).filter(upper).collect()
}
