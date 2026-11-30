// Everything the app does that is not a window: it opens the core and tells the window what the core says. The
// window (src-tauri) only carries these calls and these events across.
#![forbid(unsafe_code)]

mod desktop;

pub use desktop::{Desktop, Info, Refusal};
