//! Esc twice stops everything, whatever window is in front.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use freefall_client_core::safety::{Decision, InputArbiter};
use freefall_windows::win::monitor::Monitor;

/// Listens for as long as it is kept.
pub struct StopKeys {
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl StopKeys {
    pub fn listen(on_stop: impl Fn() + Send + 'static) -> Result<StopKeys, String> {
        let monitor = Monitor::start()?;
        let done = Arc::new(AtomicBool::new(false));
        let finished = done.clone();
        let thread = std::thread::spawn(move || {
            let mut arbiter = InputArbiter::new();
            while !finished.load(Ordering::SeqCst) {
                // The keys OpenUse presses itself are marked and do not count.
                if monitor.drain().into_iter().any(|e| arbiter.observe(e, false) == Decision::KillAll) {
                    on_stop();
                    arbiter = InputArbiter::new();
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        });
        Ok(StopKeys { done, thread: Some(thread) })
    }
}

impl Drop for StopKeys {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
