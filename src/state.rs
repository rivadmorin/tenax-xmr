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

    /// Parse the state file contents. Corrupt/unknown = Running: persistent
    /// is the product default; a corrupt file must not stop mining.
    pub fn parse(text: &str) -> Self {
        // Find the desired= line; other lines are ignored (forward-version tolerant).
        for line in text.lines() {
            if let Some(value) = line.trim().strip_prefix("desired=") {
                return match value.trim() {
                    "paused" => Desired::Paused,
                    "stopped" => Desired::Stopped,
                    // running and foreign values both return to mining.
                    _ => Desired::Running,
                };
            }
        }
        // Empty file/no key: treat as a new install, mining runs.
        Desired::Running
    }

    /// At startup: only Running may mine on its own.
    pub fn user_paused(self) -> bool {
        // Paused/Stopped both hold the tick until Start/Resume.
        self != Desired::Running
    }
}

/// Read desired from the app folder; missing file = Running.
pub fn load(base: &Path) -> Desired {
    // A read failure is not a fatal error: persistent default is Running.
    std::fs::read_to_string(base.join("tenax.state"))
        .map(|text| Desired::parse(&text))
        .unwrap_or(Desired::Running)
}

/// Write desired atomically (tmp + rename): a power loss mid-write
/// does not leave a half-written file misread as Stopped.
pub fn save(base: &Path, desired: Desired) -> Result<(), String> {
    // Write to a temporary file in the same folder so the rename is atomic.
    let tmp = base.join("tenax.state.tmp");
    std::fs::write(&tmp, format!("desired={}\n", desired.as_str()))
        .map_err(|e| format!("failed to write state: {e}"))?;
    // The rename overwrites the old file at once; no empty-file window.
    std::fs::rename(&tmp, base.join("tenax.state"))
        .map_err(|e| format!("failed to save state: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // Round-trip of the three values + tolerance for corrupt/empty/foreign files.
    fn parse_round_trip_and_tolerant() {
        for desired in [Desired::Running, Desired::Paused, Desired::Stopped] {
            let text = format!("desired={}\n", desired.as_str());
            assert_eq!(Desired::parse(&text), desired);
        }
        assert_eq!(Desired::parse(""), Desired::Running);
        assert_eq!(Desired::parse("desired=weird\n"), Desired::Running);
        assert_eq!(Desired::parse("comment\n"), Desired::Running);
    }

    #[test]
    // Only Running mines on its own after reboot.
    fn only_running_resumes_mining() {
        assert!(!Desired::Running.user_paused());
        assert!(Desired::Paused.user_paused());
        assert!(Desired::Stopped.user_paused());
    }
}
