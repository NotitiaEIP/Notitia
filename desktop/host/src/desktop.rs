use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use notitia::{Event, LibraryError, Listener, MeetingId, Request, Session};
use serde_json::json;

// What the window gets from the core, one line of JSON at a time, as the phones get it (docs/adr/0004-pont-json.md).
pub type Emit = Arc<dyn Fn(String) + Send + Sync>;

// Why a call is refused. Only a code leaves: nothing a meeting holds ever rides on an error (product rule 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    // Not a request the core knows, or one that is not for this call: a fault of the window.
    Invalid,
    NotFound,
    Unreadable,
    Failed,
}

impl Refusal {
    pub fn code(self) -> &'static str {
        match self {
            Refusal::Invalid => "invalid",
            Refusal::NotFound => "not_found",
            Refusal::Unreadable => "unreadable",
            Refusal::Failed => "failed",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl From<LibraryError> for Refusal {
    fn from(error: LibraryError) -> Self {
        match error {
            LibraryError::NotFound => Refusal::NotFound,
            LibraryError::Unreadable => Refusal::Unreadable,
        }
    }
}

// What the settings show of the installation.
pub struct Info {
    pub version: &'static str,
    pub directory: String,
}

impl Info {
    pub fn json(&self) -> String {
        json!({"version": self.version, "directory": self.directory}).to_string()
    }
}

struct Relay {
    emit: Emit,
}

impl Listener for Relay {
    fn on_event(&self, event: &Event) {
        if let Some(json) = event.json() {
            (self.emit)(json);
        }
    }
}

pub struct Desktop {
    session: Session,
    directory: PathBuf,
}

impl Desktop {
    // `root` holds everything the app keeps: the meetings of the core in `meetings/`.
    pub fn open(root: &Path, emit: Emit) -> Result<Self, Refusal> {
        let directory = root.join("meetings");
        fs::create_dir_all(&directory).map_err(|_| Refusal::Unreadable)?;
        // Without a key the core lists, reads and edits the meetings; it only refuses to record.
        let session = Session::open(&directory, None, Arc::new(Relay { emit })).map_err(Refusal::from)?;
        Ok(Self { session, directory: root.to_path_buf() })
    }

    pub fn info(&self) -> Info {
        Info { version: env!("CARGO_PKG_VERSION"), directory: self.directory.display().to_string() }
    }

    // A change to the meetings: a title, an action, a deletion. Nothing that would start the recorder.
    pub fn apply(&self, request: &str) -> Result<(), Refusal> {
        match Request::read(request) {
            Some(request @ Request::Meetings(_)) => {
                self.session.apply(request);
                Ok(())
            }
            _ => Err(Refusal::Invalid),
        }
    }

    pub fn meeting(&self, id: &str) -> Result<String, Refusal> {
        let id = MeetingId::new(id).map_err(|_| Refusal::Invalid)?;
        self.session.meeting(&id)?.json().ok_or(Refusal::Failed)
    }

    #[cfg(test)]
    fn settled(&self) {
        self.session.settled();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::Value;
    use tempfile::TempDir;

    use super::*;

    // A meeting written by the phone, as the core keeps it: the same file the core's own tests read.
    const WRITTEN: &str = include_str!("../../../core/tests/fixtures/meeting-v2.notitia");
    const ID: &str = "recorded-1";

    struct Opened {
        // Held for the files.
        _folder: TempDir,
        desktop: Desktop,
        told: Arc<Mutex<Vec<Value>>>,
    }

    fn opened_with(meetings: &[(&str, &str)]) -> Opened {
        let folder = TempDir::new().unwrap();
        fs::create_dir_all(folder.path().join("meetings")).unwrap();
        for (id, file) in meetings {
            fs::write(folder.path().join("meetings").join(format!("{id}.notitia")), file).unwrap();
        }
        let told: Arc<Mutex<Vec<Value>>> = Arc::default();
        let into = told.clone();
        let emit: Emit = Arc::new(move |event| into.lock().unwrap().push(serde_json::from_str(&event).unwrap()));
        let desktop = Desktop::open(folder.path(), emit).unwrap();
        Opened { _folder: folder, desktop, told }
    }

    fn opened() -> Opened {
        opened_with(&[(ID, WRITTEN)])
    }

    impl Opened {
        // As the window keeps them: the list, then each change in its place.
        fn meetings(&self) -> Vec<Value> {
            self.desktop.settled();
            let mut meetings: Vec<Value> = Vec::new();
            for event in self.told.lock().unwrap().iter() {
                match event["type"].as_str() {
                    Some("listed") => meetings = event["meetings"].as_array().cloned().unwrap_or_default(),
                    Some("changed") => {
                        meetings.retain(|known| known["id"] != event["meeting"]["id"]);
                        meetings.push(event["meeting"].clone());
                    }
                    Some("removed") => meetings
                        .retain(|known| !event["meetings"].as_array().is_some_and(|gone| gone.contains(&known["id"]))),
                    _ => {}
                }
            }
            meetings
        }
    }

    #[test]
    fn opening_lists_the_meetings_and_names_the_engines() {
        let app = opened();
        let types: Vec<String> =
            app.told.lock().unwrap().iter().map(|event| event["type"].as_str().unwrap_or("").to_owned()).collect();
        assert!(types.contains(&"listed".to_owned()), "{types:?}");
        assert!(types.contains(&"engines".to_owned()), "{types:?}");
        assert_eq!(app.meetings().len(), 1);
    }

    #[test]
    fn an_empty_folder_opens_on_an_empty_list() {
        let app = opened_with(&[]);
        assert!(app.meetings().is_empty());
        assert_eq!(app.desktop.info().directory, app._folder.path().display().to_string());
    }

    #[test]
    fn a_meeting_is_read_whole_with_its_minutes_and_its_lines() {
        let app = opened();
        let meeting: Value = serde_json::from_str(&app.desktop.meeting(ID).unwrap()).unwrap();
        assert_eq!(meeting["title"], "Revue de sprint");
        assert_eq!(meeting["minutes"]["type"], "written");
        assert!(meeting["transcript"].as_array().is_some_and(|lines| !lines.is_empty()));
    }

    #[test]
    fn a_meeting_is_renamed_its_action_done_and_deleted() {
        let app = opened();
        app.desktop
            .apply(&json!({"type":"edit","meeting":ID,"edit":{"type":"rename","title":"Point produit"}}).to_string())
            .unwrap();
        app.desktop
            .apply(&json!({"type":"edit","meeting":ID,"edit":{"type":"setDone","action":"1","done":true}}).to_string())
            .unwrap();
        let meeting: Value = serde_json::from_str(&app.desktop.meeting(ID).unwrap()).unwrap();
        assert_eq!(meeting["title"], "Point produit");
        assert_eq!(meeting["minutes"]["minutes"]["actions"][1]["done"], true);

        app.desktop.apply(&json!({"type":"delete","meetings":[ID]}).to_string()).unwrap();
        app.desktop.settled();
        assert_eq!(app.desktop.meeting(ID), Err(Refusal::NotFound));
        assert!(app.meetings().is_empty());
    }

    #[test]
    fn the_window_cannot_start_the_recorder_through_the_meetings() {
        let app = opened();
        assert_eq!(app.desktop.apply(r#"{"type":"start","tracks":1,"offsetMinutes":0}"#), Err(Refusal::Invalid));
        assert_eq!(app.desktop.apply("not json"), Err(Refusal::Invalid));
        assert_eq!(app.desktop.meeting("../etc/passwd"), Err(Refusal::Invalid));
        assert_eq!(app.desktop.meeting("nobody"), Err(Refusal::NotFound));
    }
}
