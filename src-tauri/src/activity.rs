//! Activity log shown in the app (newest last, capped).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static LOG: Mutex<VecDeque<(u64, String)>> = Mutex::new(VecDeque::new());

pub fn push(msg: impl Into<String>) {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let msg = msg.into();
    eprintln!("[alien-panel] {msg}");
    if let Ok(mut l) = LOG.lock() {
        l.push_back((ms, msg));
        while l.len() > 60 {
            l.pop_front();
        }
    }
}

/// (unix millis, message), oldest first.
pub fn recent(n: usize) -> Vec<(u64, String)> {
    LOG.lock().map(|l| l.iter().rev().take(n).rev().cloned().collect()).unwrap_or_default()
}
