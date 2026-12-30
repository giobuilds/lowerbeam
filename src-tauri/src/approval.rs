//! A run waits here for the person, before a call that reaches outside its sandbox.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// How soon a waiting run notices Stop.
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// What each run is waiting for. A question has a number of its own in the
/// run: the ids a model gives its calls can repeat, and a second click must
/// not answer the next question.
#[derive(Default)]
pub struct Approvals {
    waiting: Mutex<HashMap<String, (u32, Option<bool>)>>,
    answered: Condvar,
}

impl Approvals {
    /// Ask, and wait as long as it takes. `announce` shows the question, once
    /// it can be answered. None when the run was stopped.
    pub fn ask(&self, run: &str, number: u32, abort: &AtomicBool, announce: &mut dyn FnMut()) -> Option<bool> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).insert(run.into(), (number, None));
        announce();
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        let answer = loop {
            // Stop wins over an Allow pressed just before it.
            if abort.load(Ordering::SeqCst) {
                break None;
            }
            if let Some((_, Some(allow))) = waiting.get(run) {
                break Some(*allow);
            }
            waiting = self.answered.wait_timeout(waiting, LOOK_AGAIN).unwrap_or_else(|e| e.into_inner()).0;
        };
        waiting.remove(run);
        answer
    }

    /// The person's answer. The first one stands.
    pub fn answer(&self, run: &str, number: u32, allow: bool) -> Result<(), String> {
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        match waiting.get_mut(run) {
            Some((asked, answer @ None)) if *asked == number => *answer = Some(allow),
            _ => return Err("The task is no longer waiting for this answer.".into()),
        }
        self.answered.notify_all();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_takes_one_answer_and_only_its_own() {
        let approvals = Approvals::default();
        let go = AtomicBool::new(false);
        assert!(approvals.answer("a", 1, true).is_err(), "nothing was asked");
        let said = approvals.ask("a", 1, &go, &mut || {
            assert!(approvals.answer("b", 1, true).is_err(), "another run");
            assert!(approvals.answer("a", 2, true).is_err(), "another question");
            approvals.answer("a", 1, false).unwrap();
            assert!(approvals.answer("a", 1, true).is_err(), "it was answered");
        });
        assert_eq!(said, Some(false));
        assert!(approvals.answer("a", 1, true).is_err(), "it is over");
    }

    #[test]
    fn stop_ends_the_wait_and_wins_over_an_allow() {
        let approvals = Approvals::default();
        let stop = AtomicBool::new(false);
        let said = approvals.ask("a", 1, &stop, &mut || {
            approvals.answer("a", 1, true).unwrap();
            stop.store(true, Ordering::SeqCst);
        });
        assert_eq!(said, None);
        let later = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(50));
                later.store(true, Ordering::SeqCst);
            });
            assert_eq!(approvals.ask("a", 2, &later, &mut || {}), None);
        });
    }
}
