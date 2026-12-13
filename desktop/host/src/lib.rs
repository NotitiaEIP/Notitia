// Everything the app does that is not a window: it opens the core, keeps its key, listens to the microphone, and
// tells the window what the core says. The window (src-tauri) only carries these calls and these events across.
#![forbid(unsafe_code)]

mod desktop;
mod durable;
mod floating;
mod keystore;
mod link;
mod mic;
mod models;
mod organisation;
mod resample;
mod seal;

pub use desktop::{Desktop, Info, Refusal};
pub use floating::Floating;
