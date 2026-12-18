use serde_json::Value;

// When the small window of a recording shows: while a meeting is recorded, paused or interrupted, and the main window
// is not the one in front. A call is followed in another window, and the recording stays at hand there; the main window
// shows the same buttons itself, so the two are never on screen at once.
#[derive(Debug, Default)]
pub struct Floating {
    recording: bool,
    in_front: bool,
    shown: bool,
}

impl Floating {
    // An event of the core, as the window gets it. Answers whether the small window shows, when that changes.
    pub fn heard(&mut self, event: &str) -> Option<bool> {
        if !event.starts_with(r#"{"type":"recorder""#) {
            return None;
        }
        let state = serde_json::from_str::<Value>(event).ok()?;
        // A recording that failed is told in the main window: the small one goes with it.
        self.recording = matches!(state["state"].as_str(), Some("recording" | "paused" | "interrupted"));
        self.settle()
    }

    // The main window came to the front, or went behind another.
    pub fn focused(&mut self, in_front: bool) -> Option<bool> {
        self.in_front = in_front;
        self.settle()
    }

    fn settle(&mut self) -> Option<bool> {
        let shown = self.recording && !self.in_front;
        (shown != self.shown).then(|| {
            self.shown = shown;
            shown
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDING: &str =
        r#"{"type":"recorder","state":"recording","startedAt":"2026-12-11T10:00:00Z","recordedMs":1200,"level":0.4}"#;
    const PAUSED: &str = r#"{"type":"recorder","state":"paused","startedAt":"2026-12-11T10:00:00Z","recordedMs":1200}"#;
    const INTERRUPTED: &str =
        r#"{"type":"recorder","state":"interrupted","startedAt":"2026-12-11T10:00:00Z","recordedMs":1200}"#;
    const IDLE: &str = r#"{"type":"recorder","state":"idle"}"#;
    const FAILED: &str = r#"{"type":"recorder","state":"failed","problem":"unavailable"}"#;

    fn behind_a_call() -> Floating {
        let mut floating = Floating::default();
        floating.focused(true);
        floating.heard(RECORDING);
        floating
    }

    #[test]
    fn a_recording_shows_the_small_window_once_the_main_one_goes_behind() {
        let mut floating = behind_a_call();
        assert_eq!(floating.focused(false), Some(true));
    }

    #[test]
    fn the_main_window_back_in_front_hides_the_small_one() {
        let mut floating = behind_a_call();
        floating.focused(false);
        assert_eq!(floating.focused(true), Some(false));
    }

    #[test]
    fn a_recording_started_from_behind_shows_the_small_window_at_once() {
        let mut floating = Floating::default();
        floating.focused(false);
        assert_eq!(floating.heard(RECORDING), Some(true));
    }

    #[test]
    fn without_a_recording_the_small_window_never_shows() {
        let mut floating = Floating::default();
        assert_eq!(floating.focused(true), None);
        assert_eq!(floating.focused(false), None);
        assert_eq!(floating.heard(IDLE), None);
    }

    #[test]
    fn a_pause_or_an_interruption_keeps_the_small_window() {
        let mut floating = behind_a_call();
        floating.focused(false);
        assert_eq!(floating.heard(PAUSED), None);
        assert_eq!(floating.heard(INTERRUPTED), None);
        assert_eq!(floating.heard(RECORDING), None);
    }

    #[test]
    fn a_recording_stopped_or_failed_hides_the_small_window() {
        for end in [IDLE, FAILED] {
            let mut floating = behind_a_call();
            floating.focused(false);
            assert_eq!(floating.heard(end), Some(false), "{end}");
        }
    }

    #[test]
    fn each_tick_of_the_timer_changes_nothing() {
        let mut floating = behind_a_call();
        floating.focused(false);
        for _ in 0..3 {
            assert_eq!(floating.heard(RECORDING), None);
        }
    }

    #[test]
    fn other_events_of_the_core_are_left_alone() {
        let mut floating = behind_a_call();
        floating.focused(false);
        assert_eq!(floating.heard(r#"{"type":"listed","meetings":[]}"#), None);
        assert_eq!(floating.heard(r#"{"type":"recorder""#), None);
    }
}
