//! Turns Alienware Command Center off completely while Alien Panel runs.
//!
//! AWCC is hosted by a Windows service (newer versions: "DellTechHub"; older: "AWCCService")
//! that spawns agents such as AWPerformance.UCSubAgent, which writes fan settings. We stop the
//! service, set it to Disabled so it cannot come back, and kill its agents whenever they
//! reappear. The original start type is journaled before anything changes, so it is restored
//! on switch-off, on exit, or on the next launch after a crash.

use super::{read_journal, remove_journal, run, write_journal};
use crate::activity;
use serde_json::json;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

const SERVICES: &[&str] = &["DellTechHub", "AWCCService"];
const JOURNAL: &str = "killswitch_restore.json";

pub fn is_awcc_process(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let n = n.trim_end_matches(".exe");
    n.starts_with("awcc")
        || n.starts_with("awperformance")
        || n.starts_with("alienfxsubagent")
        || n == "gameeyeapp"
        || n.starts_with("alienware command center")
        || n.starts_with("alienwarecommandcenter")
}

pub fn running_agents(sys: &System) -> Vec<String> {
    let mut v: Vec<String> = sys
        .processes()
        .values()
        .map(|p| p.name().to_string_lossy().to_string())
        .filter(|n| is_awcc_process(n))
        .collect();
    v.sort();
    v.dedup();
    v
}

fn service_key(svc: &str) -> Option<RegKey> {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(format!(r"SYSTEM\CurrentControlSet\Services\{svc}"))
        .ok()
}

fn service_running(svc: &str) -> bool {
    run("sc", &["query", svc])
        .map(|o| {
            // "STATE              : 4  RUNNING" — match the numeric state, which is not localized
            String::from_utf8_lossy(&o.stdout).lines().any(|l| {
                let l = l.trim();
                l.starts_with("STATE") && l.split(':').nth(1).is_some_and(|r| r.trim_start().starts_with('4'))
            })
        })
        .unwrap_or(false)
}

fn start_type_name(start: u32, delayed: u32) -> &'static str {
    match (start, delayed) {
        (2, 1) => "delayed-auto",
        (2, _) => "auto",
        (4, _) => "disabled",
        _ => "demand",
    }
}

pub struct KillSwitch {
    pub active: bool,
    pub kills: u32,
    simulated: bool,
}

impl KillSwitch {
    pub fn new(simulated: bool) -> Self {
        let ks = Self { active: false, kills: 0, simulated };
        if !simulated && read_journal(JOURNAL).is_some() {
            activity::push("Previous session didn't clean up: restoring Alienware Command Center");
            restore();
        }
        ks
    }

    pub fn installed_services() -> Vec<&'static str> {
        SERVICES.iter().copied().filter(|s| service_key(s).is_some()).collect()
    }

    pub fn enable(&mut self, sys: &mut System) {
        if self.active {
            return;
        }
        if !self.simulated {
            let mut saved = serde_json::Map::new();
            for svc in Self::installed_services() {
                let key = service_key(svc).unwrap();
                let start: u32 = key.get_value("Start").unwrap_or(3);
                let delayed: u32 = key.get_value("DelayedAutostart").unwrap_or(0);
                saved.insert(svc.into(), json!({ "start": start, "delayed": delayed, "running": service_running(svc) }));
            }
            if write_journal(JOURNAL, &serde_json::Value::Object(saved.clone())).is_err() {
                activity::push("Kill switch: couldn't save AWCC's settings, so nothing was changed");
                return;
            }
            for svc in saved.keys() {
                let _ = run("sc", &["config", svc, "start=", "disabled"]);
                let _ = run("sc", &["stop", svc]);
            }
            self.kill_agents(sys);
        }
        self.active = true;
        activity::push("Kill switch on: Alienware Command Center stopped and blocked");
    }

    pub fn disable(&mut self) {
        if !self.active && (self.simulated || read_journal(JOURNAL).is_none()) {
            return;
        }
        self.active = false;
        if !self.simulated {
            restore();
        }
        activity::push("Kill switch off: Alienware Command Center restored");
    }

    fn kill_agents(&mut self, sys: &mut System) -> Vec<String> {
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        let mut killed = Vec::new();
        for p in sys.processes().values() {
            let name = p.name().to_string_lossy().to_string();
            if is_awcc_process(&name) && p.kill() {
                killed.push(name);
            }
        }
        self.kills += killed.len() as u32;
        killed
    }

    /// Every few seconds: stop anything AWCC that came back.
    pub fn tick(&mut self, sys: &mut System) {
        if !self.active || self.simulated {
            return;
        }
        for svc in Self::installed_services() {
            if service_running(svc) {
                let _ = run("sc", &["config", svc, "start=", "disabled"]);
                let _ = run("sc", &["stop", svc]);
                activity::push(format!("{svc} restarted itself, stopped it again"));
            }
        }
        let killed = self.kill_agents(sys);
        if !killed.is_empty() {
            activity::push(format!("Closed AWCC agent(s): {}", killed.join(", ")));
        }
    }
}

fn restore() {
    if let Some(serde_json::Value::Object(saved)) = read_journal(JOURNAL) {
        for (svc, s) in saved {
            let start = s["start"].as_u64().unwrap_or(3) as u32;
            let delayed = s["delayed"].as_u64().unwrap_or(0) as u32;
            let _ = run("sc", &["config", &svc, "start=", start_type_name(start, delayed)]);
            if s["running"].as_bool().unwrap_or(false) {
                let _ = run("sc", &["start", &svc]);
            }
        }
    }
    remove_journal(JOURNAL);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_awcc_agents_only() {
        for n in ["AWCC.SCSubAgent.exe", "AWPerformance.UCSubAgent.exe", "AlienFXSubAgent.exe", "GameEyeApp.exe", "AWCC.exe"] {
            assert!(is_awcc_process(n), "{n}");
        }
        for n in ["alien-control-panel.exe", "explorer.exe", "AlienwareUpdate.exe", "awesome.exe"] {
            assert!(!is_awcc_process(n), "{n}");
        }
    }

    #[test]
    fn start_types_map_to_sc_names() {
        assert_eq!(start_type_name(2, 0), "auto");
        assert_eq!(start_type_name(2, 1), "delayed-auto");
        assert_eq!(start_type_name(3, 0), "demand");
        assert_eq!(start_type_name(4, 0), "disabled");
    }
}
