//! Low-level keyboard and mouse hook data to the core's user events, pure.
//! The real monitor (`win::monitor`) installs WH_KEYBOARD_LL and WH_MOUSE_LL
//! on a thread of its own, never swallows an event (always CallNextHookEx),
//! and feeds these to the session: Esc twice stops everything, other user
//! input while the agent works takes over.
//!
//! The agent's own SendInput records carry `EVENT_TAG` in dwExtraInfo, so the
//! arbiter ignores them. Input injected by any other program has another tag
//! and counts as the user's, which is the safe side. Background mode posts
//! window messages that never pass through these hooks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use freefall_client_core::safety::{UserEvent, UserEventKind};

pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MBUTTONUP: u32 = 0x0208;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_XBUTTONDOWN: u32 = 0x020B;
pub const WM_XBUTTONUP: u32 = 0x020C;
pub const WM_MOUSEHWHEEL: u32 = 0x020E;
pub const VK_ESCAPE: u32 = 0x1B;

/// What a GetMessageW return value means for a message loop: a message to
/// dispatch (non-zero), WM_QUIT (0), or an error (-1). Treating -1 as a
/// message, as `BOOL::as_bool` does, spins the loop forever.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pumped {
    Message,
    Quit,
    Failed,
}

pub fn pumped(get_message: i32) -> Pumped {
    match get_message {
        0 => Pumped::Quit,
        -1 => Pumped::Failed,
        _ => Pumped::Message,
    }
}

/// Whether a message-loop exit lost the hooks unexpectedly: `GetMessageW`
/// failed (-1), or `WM_QUIT` arrived when shutdown was not requested.
pub fn loop_lost(pumped: Pumped, stopping: bool) -> bool {
    match pumped {
        Pumped::Message => false,
        Pumped::Quit => !stopping,
        Pumped::Failed => true,
    }
}

/// Request shutdown even if the queue cannot accept WM_QUIT. The worker
/// also checks `stopping` on timer ticks. Keep the wait bounded in case a
/// callback stalls, and only clear the fail-safe after the worker exits.
pub fn shutdown_monitor(
    handle: Option<JoinHandle<()>>,
    stopping: &AtomicBool,
    active_lost: &AtomicBool,
    post_quit: impl FnOnce() -> bool,
) -> bool {
    use std::time::{Duration, Instant};

    stopping.store(true, Ordering::SeqCst);
    let Some(handle) = handle else {
        return false;
    };
    if !handle.is_finished() && !post_quit() {
        active_lost.store(true, Ordering::SeqCst);
    }
    let start = Instant::now();
    while !handle.is_finished() {
        if start.elapsed() >= Duration::from_secs(1) || handle.thread().id() == std::thread::current().id() {
            active_lost.store(true, Ordering::SeqCst);
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = handle.join();
    active_lost.store(false, Ordering::SeqCst);
    true
}

/// When the hook thread dies, Esc twice can no longer be seen: the session
/// stops as if the user pressed it (fail-safe), and the run ends.
pub fn hooks_lost(t: f64) -> [UserEvent; 2] {
    let esc = |t| UserEvent {
        kind: UserEventKind::KeyDown { escape: true },
        tag: 0,
        t,
    };
    [esc(t), esc(t + 0.01)]
}

/// Input that stops a typed line in drive mode: a key or button press or a
/// scroll by the user, not the agent's own tagged input. Releases and plain
/// pointer moves do not count.
pub fn counts_as_user_input(e: &UserEvent) -> bool {
    e.tag != freefall_client_core::safety::EVENT_TAG
        && matches!(
            e.kind,
            UserEventKind::KeyDown { .. } | UserEventKind::MouseDown | UserEventKind::Scroll
        )
}

/// KBDLLHOOKSTRUCT fields to an event. `extra` is dwExtraInfo.
pub fn keyboard(wparam: u32, vk: u32, extra: usize, t: f64) -> Option<UserEvent> {
    let kind = match wparam {
        WM_KEYDOWN | WM_SYSKEYDOWN => UserEventKind::KeyDown {
            escape: vk == VK_ESCAPE,
        },
        WM_KEYUP | WM_SYSKEYUP => UserEventKind::KeyUp,
        _ => return None,
    };
    Some(UserEvent {
        kind,
        tag: extra as i64,
        t,
    })
}

/// MSLLHOOKSTRUCT fields to an event. `extra` is dwExtraInfo.
pub fn mouse(wparam: u32, extra: usize, t: f64) -> Option<UserEvent> {
    let kind = match wparam {
        WM_MOUSEMOVE => UserEventKind::MouseMove,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => UserEventKind::MouseDown,
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => UserEventKind::MouseUp,
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => UserEventKind::Scroll,
        _ => return None,
    };
    Some(UserEvent {
        kind,
        tag: extra as i64,
        t,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::EXTRA_INFO;
    use freefall_client_core::safety::{Decision, InputArbiter};

    #[test]
    fn user_escape_twice_kills_and_agent_input_is_ignored() {
        let mut a = InputArbiter::new();
        let esc = |t| keyboard(WM_KEYDOWN, VK_ESCAPE, 0, t).unwrap();
        assert_eq!(a.observe(esc(0.0), true), Decision::Interrupt);
        assert_eq!(a.observe(esc(0.4), true), Decision::KillAll);
        // The agent's own Esc (tagged) never counts toward Esc twice.
        let mut a = InputArbiter::new();
        let ours = |t| keyboard(WM_KEYDOWN, VK_ESCAPE, EXTRA_INFO, t).unwrap();
        assert_eq!(a.observe(ours(0.0), true), Decision::Ignore);
        assert_eq!(a.observe(ours(0.1), true), Decision::Ignore);
        assert!(!a.kill.stopped());
    }

    #[test]
    fn a_failed_message_loop_stops_instead_of_spinning() {
        assert_eq!(pumped(1), Pumped::Message);
        assert_eq!(pumped(0), Pumped::Quit);
        assert_eq!(pumped(-1), Pumped::Failed, "-1 is an error, not a message");
        assert!(!loop_lost(Pumped::Message, false));
        assert!(!loop_lost(Pumped::Quit, true), "requested shutdown is normal");
        assert!(loop_lost(Pumped::Quit, false), "unexpected WM_QUIT loses the hooks");
        assert!(loop_lost(Pumped::Failed, false));
        assert!(loop_lost(Pumped::Failed, true));
        let mut a = InputArbiter::new();
        let d: Vec<Decision> = hooks_lost(5.0).into_iter().map(|e| a.observe(e, false)).collect();
        assert_eq!(d.last(), Some(&Decision::KillAll), "losing the hooks stops the session");
    }

    #[test]
    fn shutdown_finishes_when_posting_quit_fails() {
        use std::sync::Arc;
        use std::sync::mpsc::channel;
        use std::time::{Duration, Instant};

        // Model the timer wake with no quit message. Cleanup must happen
        // before shutdown returns, without any help from the caller.
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_stop = stopping.clone();
        let (clean_tx, clean_rx) = channel();
        let (tick_tx, tick_rx) = channel();
        let handle = std::thread::spawn(move || {
            tick_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(worker_stop.load(Ordering::SeqCst));
            clean_tx.send(()).unwrap();
        });
        let active_lost = AtomicBool::new(false);
        assert!(shutdown_monitor(Some(handle), &stopping, &active_lost, || {
            tick_tx.send(()).unwrap();
            false
        }));
        clean_rx.try_recv().expect("worker did not clean up");
        assert!(!active_lost.load(Ordering::SeqCst));

        // Already-exited thread + failed quit post: still join and clear active_lost.
        let finished = std::thread::spawn(|| {});
        let deadline = Instant::now() + Duration::from_secs(1);
        while !finished.is_finished() {
            assert!(Instant::now() < deadline, "dummy thread did not finish");
            std::thread::sleep(Duration::from_millis(1));
        }
        let stopping = AtomicBool::new(false);
        let active_lost = AtomicBool::new(true);
        assert!(shutdown_monitor(Some(finished), &stopping, &active_lost, || false));
        assert!(stopping.load(Ordering::SeqCst));
        assert!(!active_lost.load(Ordering::SeqCst));

        // Normal shutdown: successful quit post joins and clears active_lost.
        let (quit_tx, quit_rx) = channel();
        let live = std::thread::spawn(move || {
            let _ = quit_rx.recv();
        });
        let stopping = AtomicBool::new(false);
        let active_lost = AtomicBool::new(true);
        assert!(shutdown_monitor(Some(live), &stopping, &active_lost, || {
            quit_tx.send(()).is_ok()
        }));
        assert!(stopping.load(Ordering::SeqCst));
        assert!(!active_lost.load(Ordering::SeqCst));
    }

    #[test]
    fn stalled_worker_does_not_block_shutdown_forever() {
        use std::sync::mpsc::channel;
        use std::time::Duration;

        let (release_tx, release_rx) = channel();
        let (done_tx, done_rx) = channel();
        let handle = std::thread::spawn(move || {
            let _ = release_rx.recv();
        });
        let waiter = std::thread::spawn(move || {
            let stopping = AtomicBool::new(false);
            let active_lost = AtomicBool::new(false);
            let joined = shutdown_monitor(Some(handle), &stopping, &active_lost, || false);
            done_tx.send((joined, active_lost.load(Ordering::SeqCst))).unwrap();
        });
        let result = done_rx.recv_timeout(Duration::from_secs(4));
        let _ = release_tx.send(());
        assert_eq!(result.expect("shutdown hung"), (false, true));
        waiter.join().unwrap();
    }

    #[test]
    fn user_clicks_take_over_and_unknown_messages_are_skipped() {
        let mut a = InputArbiter::new();
        assert_eq!(
            a.observe(mouse(WM_LBUTTONDOWN, 0, 1.0).unwrap(), true),
            Decision::Interrupt
        );
        assert_eq!(
            a.observe(mouse(WM_LBUTTONDOWN, EXTRA_INFO, 1.1).unwrap(), true),
            Decision::Ignore
        );
        assert_eq!(
            keyboard(WM_SYSKEYDOWN, 0x12, 0, 0.0).unwrap().kind,
            UserEventKind::KeyDown { escape: false }
        );
        assert_eq!(mouse(WM_MOUSEHWHEEL, 0, 0.0).unwrap().kind, UserEventKind::Scroll);
        assert!(mouse(0x0999, 0, 0.0).is_none());
        assert!(keyboard(0x0999, VK_ESCAPE, 0, 0.0).is_none());
    }

    #[test]
    fn only_the_users_presses_and_scrolls_stop_a_typed_line() {
        let user = |e: Option<UserEvent>| counts_as_user_input(&e.unwrap());
        assert!(user(keyboard(WM_KEYDOWN, VK_ESCAPE, 0, 0.0)));
        assert!(user(keyboard(WM_SYSKEYDOWN, 0x12, 0, 0.0)));
        assert!(user(mouse(WM_RBUTTONDOWN, 0, 0.0)));
        assert!(user(mouse(WM_MOUSEWHEEL, 0, 0.0)));
        // The agent's own typing is tagged and never stops itself.
        assert!(!user(keyboard(WM_KEYDOWN, 0x41, EXTRA_INFO, 0.0)));
        assert!(!user(mouse(WM_LBUTTONDOWN, EXTRA_INFO, 0.0)));
        // Releases and a bumped mouse do not count.
        assert!(!user(keyboard(WM_KEYUP, 0x10, 0, 0.0)));
        assert!(!user(mouse(WM_LBUTTONUP, 0, 0.0)));
        assert!(!user(mouse(WM_MOUSEMOVE, 0, 0.0)));
    }
}
