//! The optional once-a-day check for a newer official llama.cpp build.
//!
//! It runs only when the person has turned it on, and only while the selected
//! binary is the one Lowerbeam installed. A check resolves the pinned tag and
//! does not download the archive. Install and Go back are clicks, and neither
//! runs while a server is up. The previous build stays on disk until the new
//! one has passed its probe.

use crate::llama_manage::{iso_of, managed_from_settings, parse_iso};
use crate::settings::SettingsStore;
use serde_json::{json, Value};

/// How long a successful or failed check waits before asking GitHub again.
pub const CHECK_INTERVAL_MS: u64 = 24 * 60 * 60 * 1000;

/// `b11429` → 11429. Anything else is not a build number.
pub fn tag_build_number(tag: &str) -> Option<u64> {
    let digits = tag.strip_prefix('b')?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())).then(|| digits.parse().ok()).flatten()
}

/// The pinned build to offer, or None when either number is missing, or the
/// pinned one is not newer.
pub fn newer_official_build(installed: Option<u64>, pinned: Option<u64>) -> Option<u64> {
    let (installed, pinned) = (installed?, pinned?);
    (pinned > installed).then_some(pinned)
}

/// True when there has been no check, or the last one was at least a day ago.
pub fn check_due(checked_at: Option<&str>, now_ms: u64) -> bool {
    match checked_at.and_then(parse_iso) {
        Some(then) => now_ms.saturating_sub(then) >= CHECK_INTERVAL_MS,
        None => true,
    }
}

fn text<'a>(settings: &'a Value, pointer: &str) -> Option<&'a str> {
    settings.pointer(pointer).and_then(Value::as_str)
}

/// What the Server panel may show. An offer is hidden when the check is off,
/// when the selected binary is not the managed one, or when the pinned tag is
/// not newer. Going back stays available after an update even with the check
/// off, and is hidden on a binary the person chose.
pub fn view(settings: &Value, current_path: &str) -> Value {
    let enabled = settings.get("llamaUpdateCheck").and_then(Value::as_bool).unwrap_or(false);
    let managed = managed_from_settings(settings).filter(|m| m.path == current_path);
    let mut offer_tag = None;
    let mut rollback_tag = None;
    if let Some(managed) = &managed {
        if let (true, Some(tag), Some(backend)) = (enabled, text(settings, "/llamaUpdateOffer/tag"), text(settings, "/llamaUpdateOffer/backend")) {
            if backend == managed.backend && newer_official_build(tag_build_number(&managed.tag), tag_build_number(tag)).is_some() {
                offer_tag = Some(tag.to_string());
            }
        }
        if let (Some(tag), Some(path)) = (text(settings, "/llamaRollback/tag"), text(settings, "/llamaRollback/path")) {
            if path != managed.path && tag != managed.tag && tag_build_number(tag).is_some() {
                rollback_tag = Some(tag.to_string());
            }
        }
    }
    json!({ "enabled": enabled, "offerTag": offer_tag, "rollbackTag": rollback_tag })
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Skipped,
    Checked,
    Failed,
}

/// Ask which pinned tag is current; does not download. A failure still counts
/// as the day's check and leaves the previous offer in place. Going offline is
/// not a failed day: `resolve` returns None and the check stays due.
pub fn run_check(settings: &SettingsStore, current_path: &str, now_ms: u64, resolve: &dyn Fn(&str) -> Option<Result<String, String>>) -> Outcome {
    let current = settings.current();
    let enabled = current.get("llamaUpdateCheck").and_then(Value::as_bool).unwrap_or(false);
    let Some(managed) = managed_from_settings(&current).filter(|m| enabled && m.path == current_path) else {
        return Outcome::Skipped;
    };
    if !check_due(text(&current, "/llamaCheckedAt"), now_ms) {
        return Outcome::Skipped;
    }
    let Some(answer) = resolve(&managed.backend) else {
        return Outcome::Skipped;
    };
    let checked_at = iso_of(now_ms);
    match answer {
        Ok(tag) => {
            let newer = newer_official_build(tag_build_number(&managed.tag), tag_build_number(&tag));
            let offer = newer.map(|_| json!({ "tag": tag, "backend": managed.backend }));
            let _ = settings.patch(&json!({ "llamaCheckedAt": checked_at, "llamaUpdateOffer": offer }));
            Outcome::Checked
        }
        Err(_) => {
            let _ = settings.patch(&json!({ "llamaCheckedAt": checked_at }));
            Outcome::Failed
        }
    }
}

/// The settings after a newer build installed: the old one is kept to go back
/// to, and the offer is used up.
pub fn after_install(previous: &crate::types::ManagedBuild) -> Value {
    json!({ "llamaRollback": previous, "llamaUpdateOffer": null })
}

/// Going back swaps the two builds: the one left becomes the offer when it is newer.
pub fn after_restore(left: &crate::types::ManagedBuild, restored_tag: &str) -> Value {
    let offer = newer_official_build(tag_build_number(restored_tag), tag_build_number(&left.tag)).map(|_| json!({ "tag": left.tag, "backend": left.backend }));
    json!({ "llamaRollback": null, "llamaUpdateOffer": offer })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const DAY: u64 = CHECK_INTERVAL_MS;
    const NOW: u64 = 1_798_000_000_000;

    fn store(label: &str, extra: Value) -> (SettingsStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("lowerbeam-llama-update-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = SettingsStore::open(dir.join("settings.json"));
        let mut patch = json!({
            "llamaUpdateCheck": true,
            "managedBuild": { "tag": "b1200", "backend": "vulkan", "path": "/data/llama.cpp/b1200-vulkan/llama", "digest": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "installedAt": "2026-12-01T00:00:00.000Z" }
        });
        for (key, value) in extra.as_object().unwrap() {
            patch[key] = value.clone();
        }
        store.patch(&patch).unwrap();
        (store, dir)
    }

    const MANAGED: &str = "/data/llama.cpp/b1200-vulkan/llama";

    #[test]
    fn tags_and_the_day_between_checks() {
        assert_eq!(tag_build_number("b11429"), Some(11429));
        assert_eq!(tag_build_number("v1.0"), None);
        assert_eq!(tag_build_number("b"), None);
        assert_eq!(newer_official_build(Some(1200), Some(1300)), Some(1300));
        assert_eq!(newer_official_build(Some(1300), Some(1300)), None);
        assert_eq!(newer_official_build(None, Some(1300)), None);
        assert!(check_due(None, NOW));
        assert!(!check_due(Some(&iso_of(NOW - DAY + 60_000)), NOW));
        assert!(check_due(Some(&iso_of(NOW - DAY)), NOW));
        assert!(check_due(Some("not a date"), NOW));
        assert_eq!(parse_iso(&iso_of(NOW)), Some(NOW));
        assert_eq!(parse_iso("2026-12-21T10:00:00Z"), Some(1_797_847_200_000));
    }

    #[test]
    fn a_newer_pinned_tag_is_offered_only_for_the_managed_build_with_the_check_on() {
        let (store, dir) = store("offer", json!({}));
        assert_eq!(run_check(&store, MANAGED, NOW, &|backend| Some(Ok(format!("b1300{}", if backend == "vulkan" { "" } else { "x" })))), Outcome::Checked);
        assert_eq!(view(&store.current(), MANAGED), json!({ "enabled": true, "offerTag": "b1300", "rollbackTag": null }));
        assert_eq!(view(&store.current(), "/usr/bin/llama-server")["offerTag"], Value::Null, "a binary you chose gets no offer");
        assert_eq!(run_check(&store, MANAGED, NOW + 1000, &|_| panic!("asked again within the day")), Outcome::Skipped);
        store.patch(&json!({ "llamaUpdateCheck": false })).unwrap();
        assert_eq!(view(&store.current(), MANAGED)["offerTag"], Value::Null, "turning the check off hides the offer");
        assert_eq!(run_check(&store, MANAGED, NOW + 2 * DAY, &|_| panic!("asked with the check off")), Outcome::Skipped);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_check_counts_as_the_days_check_and_offline_does_not() {
        let (store, dir) = store("failed", json!({ "llamaUpdateOffer": { "tag": "b1250", "backend": "vulkan" } }));
        assert_eq!(run_check(&store, MANAGED, NOW, &|_| None), Outcome::Skipped);
        assert_eq!(store.current()["llamaCheckedAt"], Value::Null);
        assert_eq!(run_check(&store, MANAGED, NOW, &|_| Some(Err("Couldn't reach GitHub.".into()))), Outcome::Failed);
        assert!(store.current()["llamaCheckedAt"].is_string());
        assert_eq!(store.current()["llamaUpdateOffer"]["tag"], "b1250", "the previous offer stays");
        assert_eq!(run_check(&store, MANAGED, NOW + DAY, &|_| Some(Ok("b1200".into()))), Outcome::Checked);
        assert_eq!(store.current()["llamaUpdateOffer"], Value::Null, "the same tag is no offer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn going_back_is_offered_after_an_update_and_swaps_the_offer() {
        let previous = crate::types::ManagedBuild { tag: "b1100".into(), backend: "vulkan".into(), path: "/data/llama.cpp/b1100-vulkan/llama".into(), digest: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into(), installed_at: "2026-11-01T00:00:00.000Z".into() };
        let (store, dir) = store("rollback", after_install(&previous));
        let shown = view(&store.current(), MANAGED);
        assert_eq!(shown["rollbackTag"], "b1100");
        store.patch(&json!({ "llamaUpdateCheck": false })).unwrap();
        assert_eq!(view(&store.current(), MANAGED)["rollbackTag"], "b1100", "going back stays with the check off");
        let left = managed_from_settings(&store.current()).unwrap();
        assert_eq!(after_restore(&left, "b1100"), json!({ "llamaRollback": null, "llamaUpdateOffer": { "tag": "b1200", "backend": "vulkan" } }));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
