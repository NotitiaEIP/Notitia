use std::fs::{self, DirBuilder};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use notitia::known::{Known, SPEECH};
use notitia::{Lender, Offer, Session};
use serde::Serialize;

// The models the core runs on this computer: Whisper, found beside the meetings, in the folder of the app that no
// profile roams (product rules 1 and 3). The app downloads nothing: the installers will bring the model (T-116), and
// until then it is put in this folder by hand. docs/adr/0019-whisper.md, point 12.
pub struct Models {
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
    pub fn new(root: &Path) -> Self {
        let folder = root.join("models");
        // Made at once, so that the folder the settings name is there to be opened. For its owner alone, as the
        // meetings are. Not made, the models are told missing, and the meetings open all the same.
        let mut making = DirBuilder::new();
        making.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut making, 0o700);
        let _ = making.create(&folder);
        let program = std::env::current_exe().ok();
        Self { folder, build: build(env!("CARGO_PKG_VERSION"), program.as_deref()) }
    }

    // In place of what was offered before: each model the folder holds, the preferred first, so that the core falls
    // back on the next if it refuses one. None there, the preferred all the same: the core then tells it missing, or
    // that this processor cannot run it, and the settings say which.
    pub fn offer(&self, session: &Session) {
        let found: Vec<&Known> = SPEECH.iter().filter(|known| self.path(known).is_file()).collect();
        let offered = if found.is_empty() { SPEECH.iter().take(1).collect() } else { found };
        let entries: Vec<String> =
            offered.into_iter().filter_map(|known| known.entry(&self.path(known), &self.build)).collect();
        if let Some(offer) = Offer::read(&format!("[{}]", entries.join(","))) {
            session.offer(offer, Arc::new(NoEngine));
        }
    }

    pub fn wanted(&self) -> Option<Wanted> {
        let preferred = SPEECH.first()?;
        let folder = self.folder.display().to_string();
        Some(Wanted { folder, file: preferred.file, bytes: preferred.bytes })
    }

    fn path(&self, known: &Known) -> PathBuf {
        self.folder.join(known.file)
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
        let models = Models::new(folder.path());
        let wanted = serde_json::to_value(models.wanted().unwrap()).unwrap();
        let expected = serde_json::json!({
            "folder": folder.path().join("models").display().to_string(),
            "file": "ggml-small-q8_0.bin",
            "bytes": 264_464_607,
        });
        assert_eq!(wanted, expected);
        assert!(folder.path().join("models").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_of_the_models_is_for_its_owner_alone() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        Models::new(folder.path());
        let mode = fs::metadata(folder.path().join("models")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }
}
