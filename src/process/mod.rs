//! Time limits for the external programs that zsuggestion runs.
//!
//! These programs may start others, so each one is spawned as the leader of its
//! own process group, and limits apply to the whole group.

use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Waits until `child` exits, and kills its process group after `timeout`.
pub(crate) fn wait_or_kill(child: &mut Child, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL_INTERVAL),
            Ok(None) | Err(_) => {
                kill_group(child);
                let _ = child.kill();
                break;
            }
        }
    }
    let _ = child.wait();
}

/// Kills whatever is left of the process group that `child` was started in.
pub(crate) fn kill_group(child: &Child) {
    // SAFETY: `kill` has no memory effects. `child` leads its own group, so the
    // signal reaches nothing that it did not start.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
}
