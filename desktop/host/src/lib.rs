// Everything the app does that is not a window: it opens the core, keeps its key, listens to the microphone and to what
// the computer plays, and tells the window what the core says. The window (src-tauri) only carries these calls and
// these events across.
#![forbid(unsafe_code)]

mod computer;
mod desktop;
mod durable;
mod file;
mod floating;
mod import;
mod keystore;
mod link;
mod mic;
mod models;
mod resample;
mod seal;

pub use desktop::{Desktop, Info, Refusal};
pub use file::{dropped, received};
pub use floating::Floating;
