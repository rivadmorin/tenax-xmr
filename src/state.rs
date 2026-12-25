//! Persistent user desired state across restarts.
//! Responsibility: running/paused/stopped values, pure parse/serialize,
//! atomic read/write of the `tenax.state` file next to the config.
//! Not: mining policy (runner) or OS autostart (release).
//! Dependencies: std only (leaf module).
//! Extension point: a new value = variant + parse/as_str + test here,
//! then its triggering transition in tray_glue.

use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// The user's last desired state; this is what is restored after a reboot,
/// crash, or Windows shutdown without a deliberate Exit.
pub enum Desired {
    /// Mining runs (subject to idle/battery): shutdown/crash = resume.
    Running,
    /// Manual pause: stays paused after reboot until Resume/Start.
    Paused,
    /// Deliberate Exit (past the lock): stays stopped until manual Start.
    Stopped,
}

impl Desired {
    /// Stable name in the state file; do not change without a parse migration.
    pub fn as_str(self) -> &'static str {
        // One `desired=<name>` line; a human can read/fix it.
        match self {
            Desired::Running => "running",
            Desired::Paused => "paused",
            Desired::Stopped => "stopped",
        }
    }

    /// Strict parse: only the three known values are valid.
    pub fn parse_strict(text: &str) -> Option<Self> {
        for line in text.lines() {
            if let Some(value) = line.trim().strip_prefix("desired=") {
                return match value.trim() {
                    "running" => Some(Desired::Running),
                    "paused" => Some(Desired::Paused),
                    "stopped" => Some(Desired::Stopped),
                    _ => None,
                };
            }
        }
        None
    }

    /// Parse the state file contents. Corrupt/unknown = Stopped:
    /// never invent a desire to mine from a damaged file.
    pub fn parse(text: &str) -> Self {
        Self::parse_strict(text).unwrap_or(Desired::Stopped)
    }

    /// At startup: only Running may mine on its own.
    pub fn user_paused(self) -> bool {
        // Paused/Stopped both hold the tick until Start/Resume.
        self != Desired::Running
    }
}

/// Read desired from the app folder; missing file = Running (new
/// install), corrupt file = Stopped (never invent desire to mine).
pub fn load(base: &Path) -> Desired {
    match std::fs::read_to_string(base.join(crate::paths::STATE)) {
        Ok(text) => Desired::parse(&text),
        Err(_) => Desired::Running,
    }
}

/// Write desired atomically (tmp + rename): a power loss mid-write
/// does not leave a half-written file misread as Stopped.
pub fn save(base: &Path, desired: Desired) -> Result<(), String> {
    // Write to a temporary file in the same folder so the rename is atomic.
    let tmp = base.join("tenax.state.tmp");
    std::fs::write(&tmp, format!("desired={}\n", desired.as_str()))
        .map_err(|e| format!("failed to write state: {e}"))?;
    // The rename overwrites the old file at once; no empty-file window.
    std::fs::rename(&tmp, base.join(crate::paths::STATE))
        .map_err(|e| format!("failed to save state: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // Round-trip of the three values; corrupt/empty/foreign = Stopped.
    fn parse_round_trip_and_tolerant() {
        for desired in [Desired::Running, Desired::Paused, Desired::Stopped] {
            let text = format!("desired={}\n", desired.as_str());
            assert_eq!(Desired::parse(&text), desired);
        }
        assert_eq!(Desired::parse(""), Desired::Stopped);
        assert_eq!(Desired::parse("desired=weird\n"), Desired::Stopped);
        assert_eq!(Desired::parse("comment\n"), Desired::Stopped);
    }

    #[test]
    // Only Running mines on its own after reboot.
    fn only_running_resumes_mining() {
        assert!(!Desired::Running.user_paused());
        assert!(Desired::Paused.user_paused());
        assert!(Desired::Stopped.user_paused());
    }
}
