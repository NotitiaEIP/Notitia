// Each window calls the commands its capability names, and no other (capabilities/): without this list Tauri lets
// every window call every command, and the small window of a recording could open the core or read a meeting.
const COMMANDS: &[&str] = &[
    "core_open",
    "core_apply",
    "org_apply",
    "org_maintain",
    "core_meeting",
    "core_sound",
    "recording_start",
    "recording_command",
    "microphones",
    "model_retry",
    "link_invite",
    "link_stop",
    "file_send",
    "file_pick",
    "file_waiting",
    "file_open",
    "file_forget",
    "floating_drag",
    "main_front",
];

#[allow(clippy::print_stdout, reason = "a build script speaks to cargo on its output")]
fn main() {
    let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
    if let Err(error) = tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest)) {
        // A build script reports through cargo, which stops the build on this line.
        println!("cargo::error={error:#}");
    }
}
