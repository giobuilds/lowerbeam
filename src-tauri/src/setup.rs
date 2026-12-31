//! The first-run setup: whether it is due, and what it says about the computer.
//!
//! The screens are the window's, and so is what they do: they download, choose
//! and start a model through the same commands as the rest of it. Here is only
//! what the window cannot know by itself.

use crate::settings::SettingsStore;
use serde::Serialize;
use serde_json::json;

/// In settings, once the screens were gone through or skipped.
const DONE: &str = "setupDone";

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// Nobody has gone through it or skipped it, and the app has no model to start with.
    pub due: bool,
    /// None where the system does not say.
    pub processor: Option<String>,
    pub ram_bytes: u64,
    /// What a shared launch profile calls it.
    pub system: &'static str,
}

/// `has_models` is asked only when it matters, and once: finding them reads the
/// disk, and the window waits for this.
pub fn view(settings: &SettingsStore, has_models: impl FnOnce() -> bool) -> View {
    let done = settings.current().get(DONE).and_then(|value| value.as_bool()).unwrap_or(false);
    // Someone who updates from a version without it, and has a model, needs
    // none of it. A model another program left here does not say that.
    let due = !done && (settings.is_new() || !has_models());
    if !done && !due {
        let _ = finish(settings);
    }
    View {
        due,
        processor: crate::platform::processor::name().map(|name| tidy(&name)).filter(|name| !name.is_empty()),
        ram_bytes: crate::memory::total_ram_bytes(),
        system: crate::platform::NAME,
    }
}

pub fn finish(settings: &SettingsStore) -> Result<(), String> {
    settings.patch(&json!({ DONE: true })).map(|_| ())
}

/// The name people know: "Intel(R) Core(TM) i7-4770S CPU @ 3.10GHz" is a Core i7-4770S.
fn tidy(name: &str) -> String {
    let name = name.split(" @ ").next().unwrap_or(name);
    let plain = ["(R)", "(r)", "(TM)", "(tm)", "(C)"].iter().fold(name.to_string(), |text, mark| text.replace(mark, " "));
    let words: Vec<&str> = plain
        .split_whitespace()
        .filter(|word| !matches!(*word, "CPU" | "Processor") && !word.ends_with("-Core"))
        .collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_processor_gets_the_name_people_know() {
        for (said, known) in [
            ("Intel(R) Core(TM) i7-4770S CPU @ 3.10GHz", "Intel Core i7-4770S"),
            ("AMD Ryzen 7 5700X 8-Core Processor             ", "AMD Ryzen 7 5700X"),
            ("11th Gen Intel(R) Core(TM) i5-1135G7 @ 2.40GHz", "11th Gen Intel Core i5-1135G7"),
            ("AMD Ryzen 7 7840U w/ Radeon 780M Graphics", "AMD Ryzen 7 7840U w/ Radeon 780M Graphics"),
        ] {
            assert_eq!(tidy(said), known);
        }
    }

    #[test]
    fn it_is_due_until_it_was_done_or_skipped() {
        let dir = std::env::temp_dir().join(format!("lb-setup-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let _ = fs::remove_file(&path);

        // The first start, also where another program has models.
        let first = SettingsStore::open(&path);
        assert!(view(&first, || true).due);
        // Closed halfway, with only some other setting written down.
        first.patch(&json!({ "offline": true })).unwrap();
        assert!(view(&SettingsStore::open(&path), || false).due);
        // Someone who has used the app since before there was a setup.
        assert!(!view(&SettingsStore::open(&path), || true).due);
        assert!(!view(&SettingsStore::open(&path), || panic!("the disk was read again")).due);

        fs::remove_file(&path).unwrap();
        let first = SettingsStore::open(&path);
        finish(&first).unwrap();
        assert!(!view(&first, || panic!("the disk was read")).due);
        assert!(!view(&SettingsStore::open(&path), || false).due);
        fs::remove_dir_all(&dir).unwrap();
    }
}
