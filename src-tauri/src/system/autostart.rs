//! Start with Windows. An app that needs admin rights can't use the Run key without a UAC
//! prompt at every login, so we register a Task Scheduler logon task with highest privileges.

use super::run;
use anyhow::{bail, Result};

const TASK: &str = "Alien Control Panel";

pub fn is_enabled() -> bool {
    run("schtasks", &["/query", "/tn", TASK]).map(|o| o.status.success()).unwrap_or(false)
}

pub fn set(enabled: bool) -> Result<()> {
    let out = if enabled {
        let exe = std::env::current_exe()?;
        let tr = format!("\"{}\" --minimized", exe.display());
        run("schtasks", &["/create", "/tn", TASK, "/tr", &tr, "/sc", "onlogon", "/rl", "highest", "/f"])?
    } else {
        if !is_enabled() {
            return Ok(());
        }
        run("schtasks", &["/delete", "/tn", TASK, "/f"])?
    };
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}
