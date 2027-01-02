//! App update check against GitHub Releases for giobuilds/lowerbeam.
//!
//! Offline mode and a disabled updateChecks setting refuse every outbound
//! request. A development build never checks unless LOWERBEAM_UPDATE_URL
//! points at loopback, and the Microsoft Store version never does: the Store
//! updates it. A new release is announced, never downloaded: the
//! person gets it from its page, or from their package manager.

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
    pub url: Option<String>,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

/// How often a running app looks for a new release.
pub const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

fn can_check(packaged: bool) -> bool {
    crate::store::package().is_none() && (packaged || test_feed().is_some())
}

pub fn test_feed() -> Option<String> {
    test_address("LOWERBEAM_UPDATE_URL")
}

/// An address on this computer that the app's own tests put in place of GitHub's or Hugging Face's.
pub fn test_address(variable: &str) -> Option<String> {
    let raw = std::env::var(variable).ok()?;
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
        Self {
            state: Mutex::new(UpdateState {
                phase: match crate::store::package() {
                    Some(_) => "store".into(),
                    None if can_check(packaged) => "idle".into(),
                    None => "unsupported".into(),
                },
                version: None,
                url: None,
                error: None,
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

    /// Whether a check would ask: a packaged build, switched on, and online.
    pub fn may_check(&self) -> bool {
        can_check(self.packaged) && self.enabled.load(Ordering::SeqCst) && !self.offline.load(Ordering::SeqCst)
    }

    pub fn check(&self) -> UpdateState {
        if !self.may_check() {
            return self.state();
        }
        {
            // One lock for the look and the change, so two checks cannot both start.
            let mut current = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if current.phase == "checking" {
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
                    self.set(UpdateState {
                        phase: "available".into(),
                        version: Some(latest),
                        url: Some(url),
                        error: None,
                        ..self.state()
                    });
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
    fn a_check_is_only_due_when_it_could_ask() {
        let updater = |packaged, offline, enabled| Updater::with_fetch(packaged, Arc::new(AtomicBool::new(offline)), enabled, |_| Err("asked".into()));
        assert!(updater(true, false, true).may_check());
        assert!(!updater(true, true, true).may_check(), "offline");
        assert!(!updater(true, false, false).may_check(), "switched off");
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
