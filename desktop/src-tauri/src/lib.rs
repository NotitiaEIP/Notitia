// `#[tauri::command]` expands to `unreachable!` in its argument parsing: the code of this crate never calls it.
#![allow(clippy::unreachable)]

use std::sync::{Arc, Mutex, MutexGuard};

use notitia_desktop_host::Desktop;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

// The core, once the window has asked for it: the window listens first, then opens, so it misses no event.
#[derive(Default)]
struct Core(Mutex<Option<Arc<Desktop>>>);

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// A call before `core_open`, or after the app began to close.
const CLOSED: &str = "closed";

fn desktop(core: &State<'_, Core>) -> Result<Arc<Desktop>, String> {
    locked(&core.0).clone().ok_or_else(|| CLOSED.to_owned())
}

// Opens the app's data, kept on this computer alone and out of the folder a profile roams (product rules 1 and 3), and
// answers with what the settings show. Every event of the core reaches the window as the text of a JSON object, on
// the event `core`.
#[tauri::command]
async fn core_open(app: AppHandle, core: State<'_, Core>) -> Result<String, String> {
    let root = app.path().app_local_data_dir().map_err(|_| "unreadable".to_owned())?;
    let emitter = app.clone();
    let emit = Arc::new(move |event: String| {
        let _ = emitter.emit("core", event);
    });
    let mut held = locked(&core.0);
    // A window that reloads opens again: the files are not held twice.
    *held = None;
    let opened = Desktop::open(&root, emit).map_err(|refusal| refusal.code().to_owned())?;
    let info = opened.info().json();
    *held = Some(Arc::new(opened));
    Ok(info)
}

#[tauri::command]
async fn core_apply(core: State<'_, Core>, request: String) -> Result<(), String> {
    desktop(&core)?.apply(&request).map_err(|refusal| refusal.code().to_owned())
}

#[tauri::command]
async fn core_meeting(core: State<'_, Core>, id: String) -> Result<String, String> {
    desktop(&core)?.meeting(&id).map_err(|refusal| refusal.code().to_owned())
}

pub fn run() {
    let built = tauri::Builder::default().manage(Core::default()).invoke_handler(tauri::generate_handler![
        core_open,
        core_apply,
        core_meeting
    ]);
    let Ok(app) = built.build(tauri::generate_context!()) else {
        // The window cannot open: there is nothing left to show the reason in.
        return;
    };
    app.run(|app, event| {
        // The core lets go of its files when it is dropped: closing the app is not left to the process.
        if let RunEvent::Exit = event
            && let Some(core) = app.try_state::<Core>()
        {
            *locked(&core.0) = None;
        }
    });
}
