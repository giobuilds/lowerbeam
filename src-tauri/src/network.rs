//! The offline switch and the badge's view of in-flight requests.
//!
//! Loopback to llama.cpp, a link the person opens, and what an MCP server does
//! outside the sandbox are not these requests. A call to an MCP server on the
//! web is, and so is what one in the sandbox sends, since both go through the
//! app. Each calls `hold` while a request of its own is in flight.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::Serialize;

pub const OFFLINE_MESSAGE: &str =
    "Offline. Turn the network back on from the badge in the window.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NetReason {
    Update,
    Llama,
    Models,
    Search,
    Page,
    Profiles,
    McpPackage,
    McpUpdate,
    McpServer,
}

impl NetReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::Update => "Checking for a new version",
            Self::Llama => "Official llama.cpp build",
            Self::Models => "Hugging Face",
            Self::Search => "Web search",
            Self::Page => "Fetching a page",
            Self::Profiles => "Shared profiles",
            Self::McpPackage => "Downloading an MCP server",
            Self::McpUpdate => "Checking for a new version of an MCP server",
            Self::McpServer => "An MCP server",
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct NetworkView {
    pub offline: bool,
    pub active: Vec<String>,
}

struct GateState {
    offline: bool,
    counts: HashMap<NetReason, u32>,
    order: Vec<NetReason>,
    stops: Vec<Box<dyn Fn() + Send>>,
}

pub type ChangeHook = Arc<dyn Fn(NetworkView) + Send + Sync>;

pub struct NetworkGate {
    state: Mutex<GateState>,
    /// Told whenever what the badge shows changes: the switch moves, or a
    /// reason for reaching the internet starts or stops.
    on_change: Mutex<Option<ChangeHook>>,
}

impl NetworkGate {
    pub fn new(offline: bool) -> Self {
        Self {
            state: Mutex::new(GateState {
                offline,
                counts: HashMap::new(),
                order: Vec::new(),
                stops: Vec::new(),
            }),
            on_change: Mutex::new(None),
        }
    }

    pub fn set_listener(&self, hook: ChangeHook) {
        *self.on_change.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
    }

    /// Never called with the state locked, since `view` takes that lock.
    fn notify(&self) {
        let hook = self.on_change.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(hook) = hook {
            hook(self.view());
        }
    }

    pub fn is_offline(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).offline
    }

    pub fn view(&self) -> NetworkView {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        NetworkView {
            offline: state.offline,
            active: state.order.iter().map(|reason| reason.label().to_string()).collect(),
        }
    }

    /// Returns true when the switch actually moved, so the caller can emit.
    pub fn set_offline(&self, offline: bool) -> bool {
        let stops = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.offline == offline {
                return false;
            }
            state.offline = offline;
            if offline {
                std::mem::take(&mut state.stops)
            } else {
                Vec::new()
            }
        };
        for stop in stops {
            stop();
        }
        self.notify();
        true
    }

    /// Cancel work already past the point of asking. Called when the switch
    /// moves to off. Later phases register the download or fetch to abort.
    pub fn on_stop(&self, stop: impl Fn() + Send + 'static) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .stops
            .push(Box::new(stop));
    }

    /// Show `reason` until the returned guard is dropped.
    pub fn hold(&self, reason: NetReason) -> Result<HoldGuard<'_>, String> {
        if self.is_offline() {
            return Err(OFFLINE_MESSAGE.to_string());
        }
        self.add(reason);
        Ok(HoldGuard {
            gate: self,
            reason,
            released: false,
        })
    }

    fn add(&self, reason: NetReason) {
        let first = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let count = state.counts.entry(reason).or_insert(0);
            *count += 1;
            let first = *count == 1;
            if first {
                state.order.push(reason);
            }
            first
        };
        if first {
            self.notify();
        }
    }

    fn remove(&self, reason: NetReason) {
        let last = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let count = state.counts.get(&reason).copied().unwrap_or(0);
            if count <= 1 {
                state.counts.remove(&reason);
                state.order.retain(|item| *item != reason);
                true
            } else {
                state.counts.insert(reason, count - 1);
                false
            }
        };
        if last {
            self.notify();
        }
    }
}

pub struct HoldGuard<'a> {
    gate: &'a NetworkGate,
    reason: NetReason,
    released: bool,
}

impl Drop for HoldGuard<'_> {
    fn drop(&mut self) {
        if !self.released {
            self.released = true;
            self.gate.remove(self.reason);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_refuses_a_hold_and_the_badge_names_active_reasons() {
        let gate = NetworkGate::new(false);
        assert_eq!(
            gate.view(),
            NetworkView {
                offline: false,
                active: vec![]
            }
        );
        {
            let _hold = gate.hold(NetReason::Models).unwrap();
            assert_eq!(gate.view().active, vec!["Hugging Face"]);
        }
        assert!(gate.view().active.is_empty());
        assert!(gate.set_offline(true));
        assert!(!gate.set_offline(true));
        assert!(gate.hold(NetReason::Search).is_err());
        assert!(gate.view().offline);
    }

    fn recorded(gate: &NetworkGate) -> Arc<Mutex<Vec<NetworkView>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        gate.set_listener(Arc::new(move |view| sink.lock().unwrap().push(view)));
        seen
    }

    /// The badge only learned of a request when something else made it
    /// look, so "Fetching a page" never showed while a page was fetched.
    #[test]
    fn the_badge_is_told_when_a_request_starts_and_when_it_ends() {
        let gate = NetworkGate::new(false);
        let seen = recorded(&gate);
        let first = gate.hold(NetReason::Page).unwrap();
        let second = gate.hold(NetReason::Page).unwrap();
        let other = gate.hold(NetReason::Search).unwrap();
        drop(first);
        drop(other);
        drop(second);
        let actives: Vec<Vec<String>> = seen.lock().unwrap().iter().map(|view| view.active.clone()).collect();
        assert_eq!(
            actives,
            vec![
                vec!["Fetching a page".to_string()],
                vec!["Fetching a page".to_string(), "Web search".to_string()],
                vec!["Fetching a page".to_string()],
                vec![],
            ],
            "a second request for the same reason changes nothing the badge shows"
        );
    }

    #[test]
    fn the_badge_is_told_when_the_switch_moves_and_not_when_it_does_not() {
        let gate = NetworkGate::new(false);
        let seen = recorded(&gate);
        gate.set_offline(true);
        gate.set_offline(true);
        gate.set_offline(false);
        let flags: Vec<bool> = seen.lock().unwrap().iter().map(|view| view.offline).collect();
        assert_eq!(flags, vec![true, false]);
        // A hold that is refused shows nothing.
        gate.set_offline(true);
        let before = seen.lock().unwrap().len();
        assert!(gate.hold(NetReason::Models).is_err());
        assert_eq!(seen.lock().unwrap().len(), before);
    }

    #[test]
    fn going_offline_runs_stop_hooks() {
        let gate = NetworkGate::new(false);
        let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = stopped.clone();
        gate.on_stop(move || flag.store(true, std::sync::atomic::Ordering::SeqCst));
        gate.set_offline(true);
        assert!(stopped.load(std::sync::atomic::Ordering::SeqCst));
    }
}
