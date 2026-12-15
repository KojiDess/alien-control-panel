//! Activity log shown in the app (newest last, capped), also appended to
//! %APPDATA%\Alien Control Panel\activity.log so problems can be traced after the fact.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static LOG: Mutex<VecDeque<(u64, String)>> = Mutex::new(VecDeque::new());

pub fn push(msg: impl Into<String>) {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let msg = msg.into();
    eprintln!("[alien-panel] {msg}");
    if !cfg!(test) {
        to_file(ms, &msg); // test runs must not write into the user's real log
    }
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

const MAX_FILE: u64 = 512 * 1024;

fn to_file(ms: u64, msg: &str) {
    use std::io::Write;
    let path = crate::settings::data_dir().join("activity.log");
    // Start over once it gets big; the last half megabyte is plenty to trace a problem.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_FILE) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let secs = ms / 1000;
        let (h, m, s) = ((secs / 3600 + 24) % 24, secs / 60 % 60, secs % 60); // UTC
        let _ = writeln!(f, "{} {h:02}:{m:02}:{s:02}Z {msg}", secs / 86400);
    }
}
