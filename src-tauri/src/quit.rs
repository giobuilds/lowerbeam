//! Clean exit, mirroring Electron's `before-quit`.
//!
//! Later phases register a hook for each child they spawn: llama-server, a
//! download, an MCP server, a coding run. On the way out every hook runs once,
//! whether or not a server is among them, so a detached child is not left
//! behind. A hook that has to wait for a child does so before the process
//! exits.

use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type Hook = Box<dyn FnOnce() + Send>;

pub struct QuitHooks {
    hooks: Mutex<Vec<Hook>>,
    ran: AtomicBool,
}

impl QuitHooks {
    pub fn new() -> Self {
        Self {
            hooks: Mutex::new(Vec::new()),
            ran: AtomicBool::new(false),
        }
    }

    /// Register cleanup to run on the way out. If quit has already started,
    /// the hook runs immediately so a late registration is not skipped.
    pub fn register(&self, hook: impl FnOnce() + Send + 'static) {
        if self.ran.load(Ordering::SeqCst) {
            hook();
            return;
        }
        let mut hooks = self.hooks.lock().unwrap_or_else(|e| e.into_inner());
        if self.ran.load(Ordering::SeqCst) {
            drop(hooks);
            hook();
            return;
        }
        hooks.push(Box::new(hook));
    }

    /// Run every hook once. A second call is a no-op.
    pub fn run_once(&self) {
        if self.ran.swap(true, Ordering::SeqCst) {
            return;
        }
        let hooks = {
            let mut hooks = self.hooks.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *hooks)
        };
        for hook in hooks {
            hook();
        }
    }

    pub fn already_ran(&self) -> bool {
        self.ran.load(Ordering::SeqCst)
    }
}

impl Default for QuitHooks {
    fn default() -> Self {
        Self::new()
    }
}

/// A child process a later phase spawned. `shutdown` kills it and waits, so
/// quit does not return while the child is still alive.
#[allow(dead_code)]
pub struct TrackedChild {
    child: Mutex<Option<Child>>,
}

#[allow(dead_code)]
impl TrackedChild {
    pub fn new(child: Child) -> Self {
        Self {
            child: Mutex::new(Some(child)),
        }
    }

    pub fn shutdown(&self) {
        let mut slot = self.child.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut child) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn is_running(&self) -> bool {
        let mut slot = self.child.lock().unwrap_or_else(|e| e.into_inner());
        match slot.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }
}

/// Register a tracked child so quit stops it.
#[allow(dead_code)]
pub fn stop_on_quit(hooks: &QuitHooks, child: Arc<TrackedChild>) {
    hooks.register(move || child.shutdown());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn hooks_run_once_and_a_late_hook_still_runs() {
        let hooks = QuitHooks::new();
        let count = Arc::new(AtomicUsize::new(0));
        let first = count.clone();
        hooks.register(move || {
            first.fetch_add(1, Ordering::SeqCst);
        });
        hooks.run_once();
        hooks.run_once();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let late = count.clone();
        hooks.register(move || {
            late.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn quit_kills_a_tracked_child() {
        let hooks = QuitHooks::new();
        let child = Command::new("sleep").arg("30").spawn().expect("sleep");
        let tracked = Arc::new(TrackedChild::new(child));
        assert!(tracked.is_running());
        stop_on_quit(&hooks, tracked.clone());
        hooks.run_once();
        assert!(!tracked.is_running());
    }
}
