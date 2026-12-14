// `#[tauri::command]` expands to `unreachable!` in its argument parsing: the code of this crate never calls it.
#![allow(clippy::unreachable)]

use std::sync::{Arc, Mutex, MutexGuard};

use notitia_desktop_host::{Desktop, Floating};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, RunEvent, State, WebviewWindow, WindowEvent};
use tauri_plugin_single_instance as single_instance;

// The core, once the window has asked for it: the window listens first, then opens, so it misses no event.
#[derive(Default)]
struct Core(Mutex<Option<Arc<Desktop>>>);

const MAIN: &str = "main";
// The small window of a recording (tauri.conf.json), shown while the main one is behind a call.
const FLOATING: &str = "floating";

// When the small window shows, and where the user left it: it comes back there for the next recording.
#[derive(Default)]
struct Small {
    floating: Mutex<Floating>,
    placed: Mutex<Option<PhysicalPosition<i32>>>,
}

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
        let shown = locked(&emitter.state::<Small>().floating).heard(&event);
        let _ = emitter.emit("core", event);
        // After the event, so that the small window shows the recording it was told of.
        if let Some(shown) = shown {
            float(&emitter, shown);
        }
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

// How the user files the meetings, which the core keeps and syncs: folders, tags, pins and the trash.
#[tauri::command]
async fn org_apply(core: State<'_, Core>, change: String) -> Result<(), String> {
    desktop(&core)?.organise(&change).map_err(|refusal| refusal.code().to_owned())
}

// At launch and every hour: the trash of this computer after thirty days, and the audio the core keeps no longer
// (product rule 5).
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

// The QR a phone scans to link to this computer, which listens for it while it lives, and as long as a device is linked
// (host/src/link.rs). `fallback` names the computer, in the language of the window, when its system gives no name.
// Refused as `offline` with no local network, or `locked` when the core cannot link now.
#[tauri::command]
async fn link_invite(core: State<'_, Core>, fallback: String) -> Result<String, String> {
    desktop(&core)?.invite(&fallback).map_err(|refusal| refusal.code().to_owned())
}

// The QR is no longer shown: the computer listens only for the devices linked, and a connection under way goes on.
#[tauri::command]
async fn link_stop(core: State<'_, Core>) -> Result<(), String> {
    desktop(&core)?.stop_inviting();
    Ok(())
}

// The small window has no frame: it is moved by its body. On the main thread, where the press of the mouse is.
#[tauri::command]
fn floating_drag(window: WebviewWindow) {
    let _ = window.start_dragging();
}

#[tauri::command]
fn main_front(app: AppHandle) {
    bring_to_front(&app);
}

// Once the model is put in place by hand, or memory freed: the core looks at the models again.
#[tauri::command]
async fn model_retry(core: State<'_, Core>) -> Result<(), String> {
    desktop(&core)?.retry();
    Ok(())
}

pub fn run() {
    #[cfg(target_os = "linux")]
    drawn_through_x11();
    // First, so that a second launch ends before it opens anything.
    let built = tauri::Builder::default()
        .plugin(single_instance::init(|app, _, _| bring_to_front(app)))
        .manage(Core::default())
        .manage(Small::default())
        .on_window_event(|window, event| {
            if window.label() != MAIN {
                return;
            }
            match event {
                WindowEvent::Focused(in_front) => {
                    let shown = locked(&window.state::<Small>().floating).focused(*in_front);
                    if let Some(shown) = shown {
                        float(window.app_handle(), shown);
                    }
                }
                // The small window, hidden, would keep the app open with no window to close it from, and the core
                // would not be closed.
                WindowEvent::Destroyed => {
                    if let Some(small) = window.app_handle().get_webview_window(FLOATING) {
                        let _ = small.destroy();
                    }
                }
                _ => {}
            }
        })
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
            model_retry,
            link_invite,
            link_stop,
            floating_drag,
            main_front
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
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn float(app: &AppHandle, shown: bool) {
    let Some(small) = app.get_webview_window(FLOATING) else { return };
    let placed = &app.state::<Small>().placed;
    if shown {
        let at = *locked(placed);
        if let Some(at) = at.or_else(|| corner(app, &small)) {
            let _ = small.set_position(at);
        }
        let _ = small.show();
        // Some window managers forget it once the window is hidden.
        let _ = small.set_always_on_top(true);
    } else {
        if let Ok(at) = small.outer_position() {
            *locked(placed) = Some(at);
        }
        let _ = small.hide();
    }
}

// The bottom right corner of the screen the main window is on, where a call shows the fewest of its buttons.
fn corner(app: &AppHandle, small: &WebviewWindow) -> Option<PhysicalPosition<i32>> {
    let monitor = app.get_webview_window(MAIN)?.current_monitor().ok()??;
    let area = monitor.work_area();
    let size = small.outer_size().ok()?;
    let margin = (24.0 * monitor.scale_factor()).round() as i32;
    Some(PhysicalPosition::new(
        area.position.x + area.size.width as i32 - size.width as i32 - margin,
        area.position.y + area.size.height as i32 - size.height as i32 - margin,
    ))
}

// GNOME under Wayland lets no window keep itself above the others, and the small window of a recording must stay above
// the call: the app is drawn through XWayland instead, unless the user chose a backend of their own.
#[cfg(target_os = "linux")]
fn drawn_through_x11() {
    use std::env::var_os;
    if var_os("GDK_BACKEND").is_none() && var_os("WAYLAND_DISPLAY").is_some() && var_os("DISPLAY").is_some() {
        // SAFETY: first thing the app does, while no other thread runs to read the environment.
        unsafe { std::env::set_var("GDK_BACKEND", "x11") };
    }
}
