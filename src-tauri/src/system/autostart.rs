//! Start with Windows. An app that needs admin rights can't use the Run key without a UAC
//! prompt at every login, so we register a Task Scheduler logon task with highest privileges.
//! It is registered from XML because the plain schtasks switches leave Windows' defaults in:
//! don't start on battery, kill the app when the laptop is unplugged, and after 72 hours.

use super::run;
use crate::activity;
use anyhow::{bail, Result};

const TASK: &str = "Alien Control Panel";

pub fn is_enabled() -> bool {
    run("schtasks", &["/query", "/tn", TASK]).map(|o| o.status.success()).unwrap_or(false)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn task_xml(user: &str, exe: &str) -> String {
    let (user, exe) = (escape(user), escape(exe));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--minimized</Arguments></Exec></Actions>
</Task>
"#
    )
}

/// The task leaves the app alone on battery and however long it runs.
fn healthy(xml: &str) -> bool {
    ["<DisallowStartIfOnBatteries>false<", "<StopIfGoingOnBatteries>false<", "<ExecutionTimeLimit>PT0S<"].iter().all(|s| xml.contains(s))
}

/// Tasks made by 0.1.4 and older stop the app on battery: replace them.
pub fn repair() {
    let Ok(out) = run("schtasks", &["/query", "/tn", TASK, "/xml"]) else { return };
    if !out.status.success() || healthy(&String::from_utf8_lossy(&out.stdout)) {
        return;
    }
    activity::push(match set(true) {
        Ok(()) => "Start with Windows repaired: it now works on battery too".to_string(),
        Err(e) => format!("Start with Windows doesn't work on battery, and repairing it failed: {e}"),
    });
}

pub fn set(enabled: bool) -> Result<()> {
    let out = if enabled {
        let user = format!("{}\\{}", std::env::var("USERDOMAIN")?, std::env::var("USERNAME")?);
        let xml = task_xml(&user, &std::env::current_exe()?.display().to_string());
        let path = crate::settings::data_dir().join("autostart.xml");
        let utf16: Vec<u8> = std::iter::once(0xFEFF).chain(xml.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        std::fs::write(&path, utf16)?;
        let out = run("schtasks", &["/create", "/tn", TASK, "/xml", &path.to_string_lossy(), "/f"]);
        let _ = std::fs::remove_file(&path);
        out?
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_survives_battery_and_long_sessions() {
        let x = task_xml(r"PC\Tom & Co", r"C:\Apps\R&D\alien-control-panel.exe");
        assert!(healthy(&x));
        assert!(x.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(x.contains("<Arguments>--minimized</Arguments>"));
        assert!(x.contains(r"<UserId>PC\Tom &amp; Co</UserId>"), "{x}");
        assert!(x.contains(r"<Command>C:\Apps\R&amp;D\alien-control-panel.exe</Command>"));
    }

    #[test]
    fn tasks_made_before_0_1_5_need_repair() {
        let old = "<Settings><DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>true</StopIfGoingOnBatteries></Settings>";
        assert!(!healthy(old));
        assert!(!healthy("<Settings></Settings>"), "left out means Windows' defaults, which stop on battery");
        assert!(!healthy(&task_xml("u", "e").replace("PT0S", "PT72H")));
    }
}
