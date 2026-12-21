//! The offline switch and the badge's view of in-flight requests.
//!
//! Loopback to llama.cpp, a link the person opens, and an MCP server they
//! enable are not these requests. Phase 2 persists the switch; later phases
//! call `hold` while a request of their own is in flight.

use std::collections::HashMap;
use std::sync::Mutex;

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

pub struct NetworkGate {
    state: Mutex<GateState>,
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
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let count = state.counts.entry(reason).or_insert(0);
        *count += 1;
        if *count == 1 {
            state.order.push(reason);
        }
    }

    fn remove(&self, reason: NetReason) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let count = state.counts.get(&reason).copied().unwrap_or(0);
        if count <= 1 {
            state.counts.remove(&reason);
            state.order.retain(|item| *item != reason);
        } else {
            state.counts.insert(reason, count - 1);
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
