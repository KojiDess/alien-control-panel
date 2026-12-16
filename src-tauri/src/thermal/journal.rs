//! Remembers the user's own preset and G-Mode on disk while G-Mode is held, so a crash can't
//! turn a held G-Mode into the state the next launch takes for the user's own.

use crate::system::{read_journal, remove_journal, write_journal};
use serde::{Deserialize, Serialize};

const JOURNAL: &str = "gmode_restore.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    pub profile: u8,
    pub gmode: bool,
}

pub trait Journal {
    fn read(&self) -> Option<Before>;
    fn write(&mut self, b: Before) -> std::io::Result<()>;
    fn remove(&mut self);
}

/// For the simulator: nothing to restore, and the real file stays untouched.
pub struct NoJournal;

impl Journal for NoJournal {
    fn read(&self) -> Option<Before> {
        None
    }
    fn write(&mut self, _: Before) -> std::io::Result<()> {
        Ok(())
    }
    fn remove(&mut self) {}
}

/// Next to the settings.
pub struct FileJournal;

impl Journal for FileJournal {
    fn read(&self) -> Option<Before> {
        read_journal(JOURNAL).and_then(|v| serde_json::from_value(v).ok())
    }
    fn write(&mut self, b: Before) -> std::io::Result<()> {
        write_journal(JOURNAL, &serde_json::to_value(b)?)
    }
    fn remove(&mut self) {
        remove_journal(JOURNAL);
    }
}
