// `#[tauri::command]` expands to `unreachable!` in its argument parsing: the code of this crate never calls it.
#![allow(clippy::unreachable)]

use std::sync::{Arc, Mutex, MutexGuard};

use notitia_desktop_host::Desktop;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};
use tauri_plugin_single_instance as single_instance;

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
async fn core_open(app: AppHandle) -> Result<String, String> {
    let root = app.path().app_local_data_dir().map_err(|_| "unreadable".to_owned())?;
    // Where the installer put the model (src-tauri/tauri.models.conf.json). A build without it, `tauri dev` say, has none.
    let bundled = app.path().resource_dir().ok().map(|resources| resources.join("models"));
    let emitter = app.clone();
    let emit = Arc::new(move |event: String| {
        let _ = emitter.emit("core", event);
    });
    // A window that reloads opens again: the one before is closed first, or the folder would be held twice. Seconds at
    // most, off the threads that serve the window.
    let opening = tauri::async_runtime::spawn_blocking(move || {
        let core = app.state::<Core>();
        let mut held = locked(&core.0);
        if let Some(before) = held.take() {
            Desktop::close(before);
        }
        let opened = Desktop::open(&root, bundled, emit).map_err(|refusal| refusal.code().to_owned())?;
        let info = opened.info().json();
        *held = Some(Arc::new(opened));
        Ok(info)
    });
    opening.await.map_err(|_| "failed".to_owned())?
}

#[tauri::command]
async fn core_apply(core: State<'_, Core>, request: String) -> Result<(), String> {
    desktop(&core)?.apply(&request).map_err(|refusal| refusal.code().to_owned())
}

// What the app keeps about the meetings and the core does not: folders, tags, pins, the trash, retyped text.
#[tauri::command]
async fn org_apply(core: State<'_, Core>, change: String) -> Result<(), String> {
    desktop(&core)?.organise(&change).map_err(|refusal| refusal.code().to_owned())
}

// At launch and every hour: the trash after thirty days, and the audio the core keeps no longer (product rule 5).
#[tauri::command]
async fn org_maintain(core: State<'_, Core>) -> Result<(), String> {
    desktop(&core)?.maintain();
    Ok(())
}

#[tauri::command]
async fn core_meeting(core: State<'_, Core>, id: String) -> Result<String, String> {
    desktop(&core)?.meeting(&id).map_err(|refusal| refusal.code().to_owned())
}

// The sound of a meeting: 16-bit little-endian, 16 kHz, one channel, a minute at most.
#[tauri::command]
async fn core_sound(core: State<'_, Core>, id: String, from_ms: u64, length_ms: u64) -> Result<Response, String> {
    let sound = desktop(&core)?.sound(&id, from_ms, length_ms).map_err(|refusal| refusal.code().to_owned())?;
    Ok(Response::new(sound))
}

#[tauri::command]
async fn recording_start(core: State<'_, Core>, offset_minutes: i16, device: Option<String>) -> Result<(), String> {
    desktop(&core)?.start(offset_minutes, device);
    Ok(())
}

#[tauri::command]
async fn recording_command(core: State<'_, Core>, command: String) -> Result<(), String> {
    desktop(&core)?.recording(&command).map_err(|refusal| refusal.code().to_owned())
}

#[tauri::command]
async fn microphones(core: State<'_, Core>) -> Result<Vec<String>, String> {
    Ok(desktop(&core)?.microphones())
}

// Once the model is put in place by hand, or memory freed: the core looks at the models again.
#[tauri::command]
async fn model_retry(core: State<'_, Core>) -> Result<(), String> {
    desktop(&core)?.retry();
    Ok(())
}

pub fn run() {
    // First, so that a second launch ends before it opens anything.
    let built = tauri::Builder::default()
        .plugin(single_instance::init(|app, _, _| bring_to_front(app)))
        .manage(Core::default())
        .invoke_handler(tauri::generate_handler![
            core_open,
            core_apply,
            org_apply,
            org_maintain,
            core_meeting,
            core_sound,
            recording_start,
            recording_command,
            microphones,
            model_retry
        ]);
    let Ok(app) = built.build(tauri::generate_context!()) else {
        // The window cannot open: there is nothing left to show the reason in.
        return;
    };
    #[cfg(unix)]
    close_when_the_system_asks(app.handle());
    app.run(|app, event| {
        // The recorder writes what it heard when it is dropped: closing the app is not left to the process.
        if let RunEvent::Exit = event
            && let Some(core) = app.try_state::<Core>()
            && let Some(opened) = locked(&core.0).take()
        {
            Desktop::close(opened);
        }
    });
}

// A logout or a shutdown ends the app with SIGTERM or SIGHUP, a terminal with SIGINT: the app then closes as its window
// does, and the core stops its model rather than leave a call its guard would count as a crash at the next launch.
// Windows says it with WM_ENDSESSION, which Tauri turns into RunEvent::Exit itself.
#[cfg(unix)]
fn close_when_the_system_asks(app: &AppHandle) {
    use tokio::signal::unix::{SignalKind, signal};
    for kind in [SignalKind::terminate(), SignalKind::hangup(), SignalKind::interrupt()] {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Ok(mut asked) = signal(kind)
                && asked.recv().await.is_some()
            {
                app.exit(0);
            }
        });
    }
}

fn bring_to_front(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
