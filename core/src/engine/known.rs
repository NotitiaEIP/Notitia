use std::path::Path;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::Kind;

// The models of speech the core knows by their bytes: every app offers them by these names, and a file is checked
// against them before an app ships or offers it. Measured in docs/adr/0019-whisper.md, from
// huggingface.co/ggerganov/whisper.cpp. Only their fingerprints enter the repo, never the files (AGENTS.md).

pub struct Known {
    pub name: &'static str,
    pub runtime: &'static str,
    pub file: &'static str,
    pub bytes: u64,
    // As sha256sum writes it, so it reads the same here, in the ADR and in a terminal.
    pub sha256: &'static str,
}

// The one an app offers first, then the others it finds.
pub const SPEECH: &[Known] = &[
    Known {
        name: "whisper-small-q8_0",
        runtime: "whisper",
        file: "ggml-small-q8_0.bin",
        bytes: 264_464_607,
        sha256: "49c8fb02b65e6049d5fa6c04f81f53b867b5ec9540406812c643f177317f779f",
    },
    Known {
        name: "whisper-small-q5_1",
        runtime: "whisper",
        file: "ggml-small-q5_1.bin",
        bytes: 190_085_487,
        sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    },
    Known {
        name: "whisper-large-v3-turbo-q5_0",
        runtime: "whisper",
        file: "ggml-large-v3-turbo-q5_0.bin",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    },
];

// One entry of an offer, read back by Offer::read (engine/lent.rs).
#[derive(Serialize)]
struct Entry<'a> {
    kind: Kind,
    name: &'a str,
    runtime: &'static str,
    model: &'a str,
    build: &'a str,
}

impl Entry<'_> {
    fn written(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }
}

impl Known {
    // The entry an app puts in its offer for this model, found at `model`. None for a path that is not text, which
    // no offer can carry.
    pub fn entry(&self, model: &Path, build: &str) -> Option<String> {
        Entry { kind: Kind::Speech, name: self.name, runtime: self.runtime, model: model.to_str()?, build }.written()
    }

    pub fn fingerprint(&self) -> Fingerprint<'_> {
        Fingerprint { expected: self, hasher: Sha256::new(), bytes: 0 }
    }
}

// A module of the team's workshop (training/), which llama.cpp runs: known by the name of its file, which says when it
// was trained, until one is chosen and its bytes are fixed here. docs/adr/0026-llama.md, point 11.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(Debug))]
pub struct Module(String);

impl Module {
    // As CoreModels.android.kt: its name, without .gguf, is the engine's, 64 characters at most as an offer asks.
    pub fn of(file: &str) -> Option<Self> {
        let name = file.strip_suffix(".gguf")?;
        let rest = name.strip_prefix("notitia-")?;
        let plain = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-');
        ((1..=56).contains(&rest.len()) && rest.bytes().all(plain)).then(|| Self(name.to_owned()))
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    pub fn entry(&self, model: &Path, build: &str) -> Option<String> {
        Entry { kind: Kind::Text, name: &self.0, runtime: "llama", model: model.to_str()?, build }.written()
    }
}

// Read in pieces, without holding hundreds of megabytes at once.
pub struct Fingerprint<'a> {
    expected: &'a Known,
    hasher: Sha256,
    bytes: u64,
}

impl Fingerprint<'_> {
    pub fn update(&mut self, piece: &[u8]) {
        self.hasher.update(piece);
        self.bytes += piece.len() as u64;
    }

    pub fn matches(self) -> bool {
        let digest: String = self.hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        self.bytes == self.expected.bytes && digest == self.expected.sha256
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::io::Read;
    use std::sync::Arc;

    use super::*;
    use crate::engine::compiled::testing::{Fake, model_file};
    use crate::engine::compiled::{Compiled, Runtimes};
    use crate::engine::lent::{Lender, Offer, testing::App};

    // FIPS 180-2, appendix B.1.
    const ABC: Known = Known {
        name: "abc",
        runtime: "whisper",
        file: "abc.bin",
        bytes: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    fn read_in(pieces: &[&[u8]]) -> bool {
        let mut fingerprint = ABC.fingerprint();
        for piece in pieces {
            fingerprint.update(piece);
        }
        fingerprint.matches()
    }

    #[test]
    fn a_file_matches_whatever_pieces_it_is_read_in() {
        let abc = b"abc";
        for first in 0..=abc.len() {
            for second in first..=abc.len() {
                assert!(read_in(&[&abc[..first], &abc[first..second], &abc[second..]]), "{first} {second}");
            }
        }
        assert!(read_in(&[b"a", b"b", b"c"]));
    }

    #[test]
    fn a_byte_changed_added_or_missing_is_refused() {
        assert!(!read_in(&[b"abd"]));
        assert!(!read_in(&[b"abc", b"\0"]));
        assert!(!read_in(&[b"ab"]));
        assert!(!read_in(&[]));
        // The same digest with another size: only the count tells them apart.
        let longer = Known { bytes: 4, ..ABC };
        let mut fingerprint = longer.fingerprint();
        fingerprint.update(b"abc");
        assert!(!fingerprint.matches());
    }

    #[test]
    fn every_model_has_its_own_name_and_a_file_name_that_stays_in_its_folder() {
        let (mut names, mut files) = (HashSet::new(), HashSet::new());
        for known in SPEECH {
            assert!(names.insert(known.name) && files.insert(known.file), "{}", known.name);
            assert!(!known.name.is_empty() && known.name.chars().count() <= 64, "{}", known.name);
            let strays = ["/", "\\", "..", "\0"];
            assert!(!known.file.is_empty() && !strays.iter().any(|stray| known.file.contains(stray)), "{}", known.file);
            let digits = known.sha256.bytes().all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'));
            assert!(known.sha256.len() == 64 && digits, "{}: written as sha256sum writes it", known.name);
        }
    }

    #[test]
    fn the_entry_the_core_writes_is_read_back_and_chosen() {
        let folder = tempfile::tempdir().unwrap();
        let known = &SPEECH[0];
        let model = model_file(folder.path(), known.file);
        let entry = known.entry(Path::new(&model), "42").unwrap();
        let offer = Offer::read(&format!("[{entry}]")).unwrap();
        let lender: Arc<dyn Lender> = App::answering(&[]);
        let compiled = Arc::new(Compiled::new(Runtimes::of(vec![Fake::named("whisper")])));
        let catalogue = offer.lend(&lender, &compiled);
        assert_eq!(catalogue.speech().unwrap().about().name, known.name);
    }

    #[test]
    fn a_module_is_known_by_the_name_of_its_file_alone() {
        let named = |file: &str| Module::of(file).map(|module| module.name().to_owned());
        let longest = format!("notitia-{}", "a".repeat(56));
        for name in ["notitia-proto-20261209-1830-q8_0", "notitia-v2_q8_0", "notitia-a", &longest] {
            assert_eq!(named(&format!("{name}.gguf")).as_deref(), Some(name));
        }
        let strangers = [
            "",
            ".gguf",
            "notitia-.gguf",
            "notitia.gguf",
            "notitia-proto",
            "notitia-proto.bin",
            "notitia-proto.gguf.part",
            "notitia-Proto.gguf",
            "notitia-é.gguf",
            "notitia-proto 2.gguf",
            "notitia-../proto.gguf",
            "qwen-notitia-proto.gguf",
            &format!("{longest}a.gguf"),
        ];
        for file in strangers {
            assert_eq!(named(file), None, "{file}");
        }
    }

    #[test]
    fn the_entry_of_a_module_is_read_back_as_a_model_of_text() {
        let file = "notitia-proto-20261209-1830-q8_0.gguf";
        let entry = Module::of(file).unwrap().entry(Path::new("/models").join(file).as_path(), "42").unwrap();
        let written: serde_json::Value = serde_json::from_str(&entry).unwrap();
        assert_eq!(written["runtime"], "llama");
        let offer = Offer::read(&format!("[{entry}]")).unwrap();
        let lender: Arc<dyn Lender> = App::answering(&[]);
        // A core of no runtime tells it back, with its kind and its name.
        let told = serde_json::to_value(offer.lend(&lender, &Arc::default())).unwrap();
        let refused = serde_json::json!([
            {"kind": "text", "name": "notitia-proto-20261209-1830-q8_0", "why": "unsupported"},
        ]);
        assert_eq!(told["refused"], refused);
    }

    #[cfg(unix)]
    #[test]
    fn a_path_that_is_not_text_writes_no_entry() {
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(std::ffi::OsStr::from_bytes(b"/models/\xff.bin"));
        assert_eq!(SPEECH[0].entry(path, "42"), None);
        assert_eq!(Module::of("notitia-proto.gguf").unwrap().entry(path, "42"), None);
    }

    // NOTITIA_MODELS=~/.cache/notitia-bench/models cargo test known -- --ignored: reads each file whole, ~1 GB.
    #[test]
    #[ignore = "needs the real models, outside the repo"]
    fn each_fingerprint_matches_the_real_file() {
        let folder = std::env::var_os("NOTITIA_MODELS").expect("NOTITIA_MODELS names the folder of the models");
        for known in SPEECH {
            let mut file = std::fs::File::open(Path::new(&folder).join(known.file)).unwrap();
            let mut fingerprint = known.fingerprint();
            let mut piece = vec![0; 1 << 20];
            loop {
                match file.read(&mut piece).unwrap() {
                    0 => break,
                    read => fingerprint.update(&piece[..read]),
                }
            }
            assert!(fingerprint.matches(), "{}", known.file);
        }
    }
}
