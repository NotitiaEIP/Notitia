// A meeting sent to another device as a file, and a file received (docs/adr/0020-lien-entre-appareils.md, rule 40): the
// core writes and reads it by the loop of the link, a file in place of the socket. The paths come from the dialogs of
// the system, never from the window.

use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use notitia::Session;
use serde_json::{Value, json};

use crate::desktop::Refusal;
use crate::link;

// The file of `meeting` at `path`, under a code drawn for it: how it ended (core/tests/fixtures/bridge/file.json), and
// the code to give apart once it is written. A file that did not end written is erased: it would open nothing whole.
pub(crate) fn send(session: &Arc<Session>, meeting: &str, path: &Path) -> Result<String, Refusal> {
    let code = Session::draw_code().ok_or(Refusal::Failed)?;
    let connection = session.export_file(meeting, &code).ok_or(Refusal::Invalid)?;
    let mut file = File::create(path).map_err(|_| Refusal::Unwritable)?;
    let end = link::carry(connection, &mut file);
    drop(file);
    let end: Value = serde_json::from_str(&end).map_err(|_| Refusal::Failed)?;
    if end["type"] != "written" {
        let _ = fs::remove_file(path);
        return Ok(json!({ "end": end }).to_string());
    }
    Ok(json!({ "end": end, "code": code }).to_string())
}

// The file the system opened the app with: the first of its arguments that is a file, relative to where the app was
// launched. The desktops hand a path (%F, src-tauri/linux/notitia.desktop), never a URL.
pub fn received(arguments: &[OsString], launched_in: &Path) -> Option<PathBuf> {
    arguments.iter().map(|argument| launched_in.join(argument)).find(|path| path.is_file())
}

// The file of a meeting among those dropped on the window: another file dropped by mistake asks for no code.
pub fn dropped(paths: &[PathBuf]) -> Option<PathBuf> {
    let sent = |path: &&PathBuf| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("notitia"));
    paths.iter().filter(sent).find(|path| path.is_file()).cloned()
}

// The file at `path`, opened with the code the user typed: how it ended. A text that is no code is Invalid.
pub(crate) fn open(session: &Arc<Session>, path: &Path, code: &str) -> Result<String, Refusal> {
    let connection = session.import_file(code).ok_or(Refusal::Invalid)?;
    let mut file = File::open(path).map_err(|_| Refusal::NotFound)?;
    Ok(link::carry(connection, &mut file))
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn the_file_the_app_was_opened_with_is_the_first_argument_that_is_a_file() {
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("Réunion Notitia.notitia");
        fs::write(&file, b"").unwrap();
        let elsewhere = TempDir::new().unwrap();
        let arguments = |all: &[&str]| all.iter().map(OsString::from).collect::<Vec<_>>();

        let given = arguments(&["--flag", "Réunion Notitia.notitia"]);
        assert_eq!(received(&given, folder.path()), Some(file.clone()));
        let absolute = [OsString::from("absent.notitia"), file.clone().into_os_string()];
        assert_eq!(received(&absolute, elsewhere.path()), Some(file.clone()));
        assert_eq!(received(&arguments(&[]), folder.path()), None);
        assert_eq!(received(&arguments(&["."]), folder.path()), None, "a folder is no file");
    }

    #[test]
    fn only_the_file_of_a_meeting_is_taken_from_a_drop() {
        let folder = TempDir::new().unwrap();
        let place = |name: &str| {
            let path = folder.path().join(name);
            fs::write(&path, b"").unwrap();
            path
        };
        let (pdf, sent, shouted) = (place("notes.pdf"), place("a.notitia"), place("B.NOTITIA"));
        assert_eq!(dropped(&[pdf.clone(), sent.clone()]), Some(sent));
        assert_eq!(dropped(std::slice::from_ref(&shouted)), Some(shouted));
        assert_eq!(dropped(&[pdf]), None);
        assert_eq!(dropped(&[folder.path().join("gone.notitia")]), None);
    }
}
