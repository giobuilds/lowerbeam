//! Starting the model that was used last when the app opens.
//!
//! Loading a model can freeze a computer that is short of memory. So the
//! settings say while one loads. If they still say it the next time the app
//! starts, that load never ended, and nothing is started by itself this once.
//! Without that, the app could freeze the computer each time it is opened.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::json;

use crate::settings::SettingsStore;

/// The person's choice, in the settings.
pub const CHOICE: &str = "startLastModel";
/// Whether a model is loading, in the settings.
pub const LOADING: &str = "modelLoading";

pub struct StartLast {
    settings: Arc<SettingsStore>,
    due: AtomicBool,
    loading: AtomicBool,
}

impl StartLast {
    pub fn new(settings: Arc<SettingsStore>) -> Self {
        let now = settings.current();
        let cut_short = now[LOADING] == true;
        if cut_short {
            let _ = settings.patch(&json!({ LOADING: false }));
        }
        Self { due: AtomicBool::new(now[CHOICE] == true && !cut_short), loading: AtomicBool::new(false), settings }
    }

    /// Whether to start it now. True once: the window can load its page again.
    pub fn take(&self) -> bool {
        self.due.swap(false, Ordering::SeqCst)
    }

    /// Call with every phase the supervisor reports.
    pub fn observe(&self, phase: &str) {
        let loading = matches!(phase, "starting" | "loading");
        if self.loading.swap(loading, Ordering::SeqCst) != loading {
            let _ = self.settings.patch(&json!({ LOADING: loading }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A data folder, as the app finds it each time it starts.
    struct Home(PathBuf);

    impl Home {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("lb-start-last-{label}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn start(&self) -> StartLast {
            StartLast::new(Arc::new(SettingsStore::open(self.0.join("settings.json"))))
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn it_is_due_once_each_time_the_app_starts() {
        let home = Home::new("once");
        for _ in 0..2 {
            let app = home.start();
            assert!(app.take());
            assert!(!app.take());
        }
    }

    #[test]
    fn it_is_never_due_when_switched_off() {
        let home = Home::new("off");
        home.start().settings.patch(&json!({ CHOICE: false })).unwrap();
        assert!(!home.start().take());
    }

    #[test]
    fn a_load_that_never_ended_is_not_repeated_the_next_time() {
        let home = Home::new("cut-short");
        let app = home.start();
        app.observe("starting");
        app.observe("loading");
        // The computer went down here.
        assert!(!home.start().take());
        assert!(home.start().take(), "only the one time");
    }

    #[test]
    fn a_load_that_ended_is_repeated_however_it_ended() {
        for end in ["ready", "crashed", "stopping", "stopped"] {
            let home = Home::new(end);
            let app = home.start();
            app.observe("loading");
            app.observe(end);
            assert!(home.start().take(), "{end}");
        }
    }
}
