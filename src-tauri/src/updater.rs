//! App update check against GitHub Releases for giobuilds/lowerbeam.
//!
//! Offline mode and a disabled updateChecks setting refuse every outbound
//! request. A development build never checks unless LOWERBEAM_UPDATE_URL
//! points at loopback. An AppImage can replace itself; other packages are
//! only told that a release exists.

use serde::Serialize;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const RELEASES: &str = "https://github.com/giobuilds/lowerbeam/releases";
const LATEST_API: &str = "https://api.github.com/repos/giobuilds/lowerbeam/releases/latest";

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateState {
    pub phase: String,
    pub version: Option<String>,
    pub percent: Option<u32>,
    pub url: Option<String>,
    pub error: Option<String>,
    pub self_updating: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

pub fn update_mode(packaged: bool) -> &'static str {
    if !packaged && test_feed().is_none() {
        return "off";
    }
    if std::env::var_os("APPIMAGE").is_some() {
        "self"
    } else {
        "notify"
    }
}

pub fn test_feed() -> Option<String> {
    let raw = std::env::var("LOWERBEAM_UPDATE_URL").ok()?;
    let url = url::Url::parse(&raw).ok()?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return None;
    }
    match url.host_str() {
        Some("127.0.0.1" | "localhost" | "[::1]") => Some(raw),
        _ => None,
    }
}

pub fn compare_versions(current: &str, latest: &str) -> i32 {
    let parse = |text: &str| {
        text.trim()
            .trim_start_matches('v')
            .split(|c| c == '.' || c == '-' || c == '+')
            .take(3)
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    let a = parse(current);
    let b = parse(latest);
    for i in 0..3 {
        let left = *a.get(i).unwrap_or(&0);
        let right = *b.get(i).unwrap_or(&0);
        if left < right {
            return -1;
        }
        if left > right {
            return 1;
        }
    }
    0
}

pub struct Updater {
    state: Mutex<UpdateState>,
    enabled: AtomicBool,
    offline: Arc<AtomicBool>,
    packaged: bool,
    current_version: String,
    fetch: Box<dyn Fn(&str) -> Result<Value, String> + Send + Sync>,
}

impl Updater {
    pub fn new(enabled: bool, offline: Arc<AtomicBool>, packaged: bool) -> Self {
        let mode = update_mode(packaged);
        Self {
            state: Mutex::new(UpdateState {
                phase: if mode == "off" { "unsupported".into() } else { "idle".into() },
                version: None,
                percent: None,
                url: None,
                error: None,
                self_updating: mode == "self",
                enabled: Some(enabled),
            }),
            enabled: AtomicBool::new(enabled),
            offline,
            packaged,
            current_version: env!("CARGO_PKG_VERSION").into(),
            fetch: Box::new(fetch_latest),
        }
    }

    #[cfg(test)]
    pub fn with_fetch(
        enabled: bool,
        offline: Arc<AtomicBool>,
        packaged: bool,
        fetch: impl Fn(&str) -> Result<Value, String> + Send + Sync + 'static,
    ) -> Self {
        let mut updater = Self::new(enabled, offline, packaged);
        updater.fetch = Box::new(fetch);
        updater
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::SeqCst);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.enabled = Some(on);
    }

    pub fn set_offline(&self, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
    }

    pub fn state(&self) -> UpdateState {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        state.enabled = Some(self.enabled.load(Ordering::SeqCst));
        state
    }

    pub fn check(&self) -> UpdateState {
        let mode = update_mode(self.packaged || test_feed().is_some());
        if mode == "off" || !self.enabled.load(Ordering::SeqCst) {
            return self.state();
        }
        if self.offline.load(Ordering::SeqCst) {
            return self.state();
        }
        {
            // One lock for the look and the change, so two checks cannot both start.
            let mut current = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(current.phase.as_str(), "checking" | "downloading" | "ready") {
                return current.clone();
            }
            current.phase = "checking".into();
            current.error = None;
        }
        let _checking = Checking(self);
        let endpoint = test_feed().unwrap_or_else(|| LATEST_API.to_string());
        match (self.fetch)(&endpoint) {
            Ok(body) => {
                let latest = body
                    .get("tag_name")
                    .or_else(|| body.get("version"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim_start_matches('v')
                    .to_string();
                if latest.is_empty() || compare_versions(&self.current_version, &latest) >= 0 {
                    self.set(UpdateState {
                        phase: "idle".into(),
                        version: None,
                        url: None,
                        error: None,
                        ..self.state()
                    });
                } else {
                    let url = format!("{RELEASES}/tag/v{latest}");
                    if mode == "self" {
                        self.set(UpdateState {
                            phase: "available".into(),
                            version: Some(latest),
                            url: Some(url),
                            percent: None,
                            error: None,
                            ..self.state()
                        });
                    } else {
                        self.set(UpdateState {
                            phase: "available".into(),
                            version: Some(latest),
                            url: Some(url),
                            error: None,
                            ..self.state()
                        });
                    }
                }
            }
            Err(err) => {
                self.set(UpdateState {
                    phase: "error".into(),
                    error: Some(err.lines().next().unwrap_or("update check failed").to_string()),
                    ..self.state()
                });
            }
        }
        self.state()
    }

    pub fn restart(&self) -> Result<(), String> {
        if self.state().phase != "ready" {
            return Err("No update has been downloaded.".into());
        }
        Ok(())
    }

    fn set(&self, next: UpdateState) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = next;
    }
}

/// A check that ends without an answer says so, rather than "checking" for good.
struct Checking<'a>(&'a Updater);

impl Drop for Checking<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.phase == "checking" {
            state.phase = "error".into();
            state.error = Some("The update check stopped before it finished.".into());
        }
    }
}

pub(crate) fn fetch_latest(url: &str) -> Result<Value, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(format!("Lowerbeam/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client.get(url).send().map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("GitHub returned HTTP {}", response.status().as_u16()));
    }
    response.json().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn version_comparison_orders_releases() {
        assert_eq!(compare_versions("0.19.0", "0.19.1"), -1);
        assert_eq!(compare_versions("v0.20.0", "0.19.9"), 1);
        assert_eq!(compare_versions("0.19.0", "0.19.0"), 0);
    }

    #[test]
    fn offline_mode_makes_no_request() {
        let hits = Arc::new(AtomicBool::new(false));
        let flag = hits.clone();
        let updater = Updater::with_fetch(true, Arc::new(AtomicBool::new(true)), true, move |_| {
            flag.store(true, Ordering::SeqCst);
            Ok(json!({ "tag_name": "v9.9.9" }))
        });
        let state = updater.check();
        assert!(!hits.load(Ordering::SeqCst), "offline check reached the network");
        assert_eq!(state.phase, "idle");
    }

    #[test]
    fn a_check_that_unwinds_is_an_error_and_can_be_tried_again() {
        let first = AtomicBool::new(true);
        let updater = Updater::with_fetch(true, Arc::new(AtomicBool::new(false)), true, move |_| {
            if first.swap(false, Ordering::SeqCst) {
                panic!("mid-check");
            }
            Ok(json!({ "tag_name": "v9.9.9" }))
        });
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| updater.check())).is_err());
        assert_eq!(updater.state().phase, "error");
        assert_eq!(updater.check().phase, "available");
    }

    #[test]
    fn newer_release_is_reported() {
        let updater = Updater::with_fetch(true, Arc::new(AtomicBool::new(false)), true, |_| {
            Ok(json!({ "tag_name": "v9.9.9" }))
        });
        let state = updater.check();
        assert_eq!(state.phase, "available");
        assert_eq!(state.version.as_deref(), Some("9.9.9"));
    }
}
