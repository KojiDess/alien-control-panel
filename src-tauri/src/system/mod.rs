pub mod autostart;
pub mod hotkey;
pub mod killswitch;
pub mod quit_signal;
pub mod saver;
pub mod turbo;

use std::os::windows::process::CommandExt;
use std::process::{Command, Output};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Run a console tool without flashing a window.
pub fn run(program: &str, args: &[&str]) -> std::io::Result<Output> {
    Command::new(program).args(args).creation_flags(CREATE_NO_WINDOW).output()
}

/// Write `value` atomically next to the settings (used for crash-safe restore journals).
pub fn write_journal(name: &str, value: &serde_json::Value) -> std::io::Result<()> {
    let path = crate::settings::data_dir().join(name);
    std::fs::write(path, serde_json::to_vec_pretty(value)?)
}

pub fn read_journal(name: &str) -> Option<serde_json::Value> {
    let path = crate::settings::data_dir().join(name);
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

pub fn remove_journal(name: &str) {
    let _ = std::fs::remove_file(crate::settings::data_dir().join(name));
}
