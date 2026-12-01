use std::fs::{self, DirBuilder};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use notitia::known::{Known, SPEECH};
use notitia::{Lender, Offer, Session};
use serde::Serialize;

// The models the core runs on this computer: Whisper, brought by the installer beside the program, or put by hand
// beside the meetings, in the folder of the app that no profile roams (product rules 1 and 3). The app downloads
// nothing. docs/adr/0019-whisper.md, point 12.
pub struct Models {
    // The installer's, read-only. None, or without the file, in development (`tauri dev`).
    bundled: Option<PathBuf>,
    // This account's, where a model is put by hand.
    folder: PathBuf,
    build: String,
}

// What the settings tell whoever puts the model in place by hand.
#[derive(Serialize)]
pub struct Wanted {
    folder: String,
    file: &'static str,
    bytes: u64,
}

// Every engine of an offer of this app runs in the core, which never calls this.
struct NoEngine;

impl Lender for NoEngine {
    fn run(&self, _: &str, _: &str, _: Vec<u8>) -> String {
        r#"{"type":"failed"}"#.to_owned()
    }
}

impl Models {
    pub fn new(root: &Path, bundled: Option<PathBuf>) -> Self {
        let folder = root.join("models");
        // Made at once, so that the folder the settings name is there to be opened. For its owner alone, as the
        // meetings are. Not made, the models are told missing, and the meetings open all the same.
        let mut making = DirBuilder::new();
        making.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut making, 0o700);
        let _ = making.create(&folder);
        let program = std::env::current_exe().ok();
        Self { bundled, folder, build: build(env!("CARGO_PKG_VERSION"), program.as_deref()) }
    }

    // In place of what was offered before.
    pub fn offer(&self, session: &Session) {
        let entries: Vec<String> =
            self.offered().into_iter().filter_map(|(known, path)| known.entry(&path, &self.build)).collect();
        if let Some(offer) = Offer::read(&format!("[{}]", entries.join(","))) {
            session.offer(offer, Arc::new(NoEngine));
        }
    }

    // Each model found, the preferred first, so that the core falls back on the next if it refuses one. None found,
    // the preferred all the same, where it would be put by hand: the core then tells it missing, or that this
    // processor cannot run it, and the settings say which.
    fn offered(&self) -> Vec<(&'static Known, PathBuf)> {
        let found: Vec<_> = SPEECH.iter().filter_map(|known| Some((known, self.found(known)?))).collect();
        if found.is_empty() {
            SPEECH.iter().take(1).map(|known| (known, self.folder.join(known.file))).collect()
        } else {
            found
        }
    }

    // The installer's first: the file it brought was checked against the core's fingerprint before it was packed.
    fn found(&self, known: &Known) -> Option<PathBuf> {
        self.bundled.iter().chain([&self.folder]).map(|folder| folder.join(known.file)).find(|path| path.is_file())
    }

    pub fn wanted(&self) -> Option<Wanted> {
        let preferred = SPEECH.first()?;
        let folder = self.folder.display().to_string();
        Some(Wanted { folder, file: preferred.file, bytes: preferred.bytes })
    }
}

// The version, and the time this program was written to the disk: an update, or the same version installed again,
// changes it, as the time of the last install does on Android. A model refused for taking the app down is then tried
// again (docs/adr/0018-modeles-du-coeur.md, point 5).
fn build(version: &str, program: Option<&Path>) -> String {
    let written = program.and_then(|program| fs::metadata(program).ok()?.modified().ok());
    let written = written.and_then(|written| written.duration_since(UNIX_EPOCH).ok());
    written.map_or_else(|| version.to_owned(), |written| format!("{version}-{}", written.as_millis()))
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_build_changes_with_the_time_the_program_was_written() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("notitia");
        fs::write(&program, b"program").unwrap();
        let file = File::options().write(true).open(&program).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_millis(1_764_460_800_123)).unwrap();
        assert_eq!(build("0.1.0", Some(&program)), "0.1.0-1764460800123");
        file.set_modified(UNIX_EPOCH + Duration::from_millis(1_764_547_200_000)).unwrap();
        assert_eq!(build("0.1.0", Some(&program)), "0.1.0-1764547200000", "installed again");
        assert_eq!(build("0.1.0", Some(&folder.path().join("gone"))), "0.1.0");
        assert_eq!(build("0.1.0", None), "0.1.0");
    }

    #[test]
    fn the_settings_name_the_preferred_model_and_where_it_goes() {
        let folder = tempfile::tempdir().unwrap();
        let models = Models::new(folder.path(), None);
        let wanted = serde_json::to_value(models.wanted().unwrap()).unwrap();
        let expected = serde_json::json!({
            "folder": folder.path().join("models").display().to_string(),
            "file": "ggml-small-q8_0.bin",
            "bytes": 264_464_607,
        });
        assert_eq!(wanted, expected);
        assert!(folder.path().join("models").is_dir());
    }

    fn put(folder: &Path, files: &[&str]) {
        fs::create_dir_all(folder).unwrap();
        for file in files {
            fs::write(folder.join(file), b"not a model").unwrap();
        }
    }

    fn offered(models: &Models) -> Vec<(&'static str, PathBuf)> {
        models.offered().into_iter().map(|(known, path)| (known.name, path)).collect()
    }

    #[test]
    fn the_model_of_the_installer_comes_before_the_same_one_put_by_hand() {
        let root = tempfile::tempdir().unwrap();
        let bundled = root.path().join("program").join("models");
        let models = Models::new(root.path(), Some(bundled.clone()));
        put(&bundled, &["ggml-small-q8_0.bin"]);
        put(&root.path().join("models"), &["ggml-small-q8_0.bin"]);
        assert_eq!(offered(&models), [("whisper-small-q8_0", bundled.join("ggml-small-q8_0.bin"))]);
    }

    #[test]
    fn each_model_is_taken_where_it_is_found_the_preferred_first() {
        let root = tempfile::tempdir().unwrap();
        let (bundled, by_hand) = (root.path().join("program").join("models"), root.path().join("models"));
        let models = Models::new(root.path(), Some(bundled.clone()));
        put(&bundled, &["ggml-small-q5_1.bin"]);
        put(&by_hand, &["ggml-large-v3-turbo-q5_0.bin", "ggml-small-q8_0.bin", "ggml-unknown.bin"]);
        let expected = [
            ("whisper-small-q8_0", by_hand.join("ggml-small-q8_0.bin")),
            ("whisper-small-q5_1", bundled.join("ggml-small-q5_1.bin")),
            ("whisper-large-v3-turbo-q5_0", by_hand.join("ggml-large-v3-turbo-q5_0.bin")),
        ];
        assert_eq!(offered(&models), expected);
    }

    #[test]
    fn without_a_model_from_the_installer_one_put_by_hand_is_offered() {
        let root = tempfile::tempdir().unwrap();
        let by_hand = root.path().join("models").join("ggml-small-q8_0.bin");
        for bundled in [None, Some(root.path().join("program").join("models"))] {
            let models = Models::new(root.path(), bundled);
            put(&root.path().join("models"), &["ggml-small-q8_0.bin"]);
            assert_eq!(offered(&models), [("whisper-small-q8_0", by_hand.clone())]);
        }
    }

    #[test]
    fn none_found_the_preferred_is_offered_where_it_would_be_put_by_hand() {
        let root = tempfile::tempdir().unwrap();
        let bundled = root.path().join("program").join("models");
        put(&bundled, &[]);
        let models = Models::new(root.path(), Some(bundled));
        assert_eq!(offered(&models), [("whisper-small-q8_0", root.path().join("models").join("ggml-small-q8_0.bin"))]);
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_of_the_models_is_for_its_owner_alone() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        Models::new(folder.path(), None);
        let mode = fs::metadata(folder.path().join("models")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }
}
