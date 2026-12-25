//! Local health and recovery, Package C stage Package A.
//! Responsibility: heartbeat, pure watchdog, backup checksum,
//! rotating health log. Not: mining policy, UI, network, secrets.
//! Dependencies: `lock` for SHA-256, std for files/time.
//! Extension point: new heartbeat metrics stay free of wallet/token.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Health log limit before it rotates to `health.log.1`.
pub const MAX_LOG_BYTES: u64 = 1024 * 1024;
/// Consecutive bad status samples before the engine is considered stuck.
/// Status is sampled every 10 seconds, so 30 samples = 5 minutes.
pub const WATCHDOG_BAD_SAMPLES: u32 = 30;

/// Install a panic hook that records the panic to the health log
/// before the default hook runs, so a crash leaves evidence instead
/// of vanishing. The message is flattened by append_log; no secrets
/// are added by Tenax code paths.
pub fn install_panic_hook(base: PathBuf) {
    // Keep the previous hook so stderr behavior stays unchanged.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Best-effort: logging must never panic inside the panic hook.
        append_log(&base, &format!("panic: {info}"));
        previous(info);
    }));
}

/// Epoch time in seconds; a broken system clock reads as zero, not a panic.
pub fn epoch_secs() -> u64 {
    // A duration before the epoch only happens if the system clock is very wrong.
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// SHA-256 hex for backup/heartbeat checksums.
pub fn checksum_hex(bytes: &[u8]) -> String {
    // Fixed lowercase hex: a stable format across Tenax versions.
    crate::lock::sha256(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Write a file atomically via tmp+rename+fsync so a crash does not leave
/// a half-written file as the main file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    // Create the destination folder if needed, as with config/engine.
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Unique tmp name per process so two writers do not fight over the same file.
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    // Write fully and fsync before the rename becomes the commit point.
    let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    // Rename replaces the destination atomically on the same volume.
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn backup_path(path: &Path) -> PathBuf {
    // The .bak suffix attaches to the full name, e.g. config.toml.bak.
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    PathBuf::from(name)
}

fn checksum_path(path: &Path) -> PathBuf {
    // Separate backup checksum so a corrupt backup is detected.
    let mut name = backup_path(path).into_os_string();
    name.push(".sha256");
    PathBuf::from(name)
}

/// Back up a currently valid file together with its checksum.
pub fn backup_file(path: &Path) -> Result<(), String> {
    // Read the main file as-is; content validation is the caller's job.
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    // Write the checksum after the backup so it does not point at an old file.
    write_atomic(&backup_path(path), &bytes)?;
    write_atomic(&checksum_path(path), checksum_hex(&bytes).as_bytes())
}

/// Restore a file from backup only if the main file is missing/invalid
/// and the backup passes its checksum + caller validation.
pub fn restore_if_corrupt<F>(path: &Path, validate: F) -> Result<bool, String>
where
    F: Fn(&[u8]) -> bool,
{
    // A valid main file is never overwritten by an old backup.
    if let Ok(bytes) = fs::read(path) {
        if validate(&bytes) {
            return Ok(false);
        }
    }
    // A backup without a matching checksum is rejected fail-closed.
    let backup = fs::read(backup_path(path)).map_err(|e| e.to_string())?;
    let expected = fs::read_to_string(checksum_path(path)).map_err(|e| e.to_string())?;
    if checksum_hex(&backup) != expected.trim() || !validate(&backup) {
        return Err("invalid backup".to_owned());
    }
    // Atomic restore: a crash during restore does not corrupt the main file again.
    write_atomic(path, &backup)?;
    Ok(true)
}

/// Append one health log event; the log rotates at 1 MB.
/// Callers must not include wallet/token/password/key hash.
pub fn append_log(base: &Path, event: &str) {
    // Create the logs folder best-effort; a log failure must not bring down the tray.
    let dir = base.join("logs");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("health.log");
    // Rotate only one generation: enough for diagnosis, disk does not bloat.
    if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) >= MAX_LOG_BYTES {
        let _ = fs::rename(&path, dir.join("health.log.1"));
    }
    // One line, one event; newlines from errors are flattened.
    let clean = event.replace(['\r', '\n'], " ");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{} {clean}", epoch_secs());
    }
}

/// Write an atomic heartbeat without secrets for guardian/doctor.
pub fn write_heartbeat(
    base: &Path,
    desired: &str,
    state: &str,
    hashrate_hs: Option<f64>,
    restarts: u32,
) {
    // Missing hashrate is written as -1 so the parser stays simple and stable.
    let hashrate = hashrate_hs.unwrap_or(-1.0);
    let text = format!(
        "epoch={}\nversion={}\ndesired={desired}\nstate={state}\nhashrate_hs={hashrate:.2}\nrestarts={restarts}\n",
        epoch_secs(),
        env!("CARGO_PKG_VERSION")
    );
    // Heartbeat failure is recorded by the caller via status; the tray keeps running.
    let _ = write_atomic(&base.join(crate::paths::HEARTBEAT), text.as_bytes());
}

/// Heartbeat age in seconds; None if missing/corrupt/clock jumped backwards.
pub fn heartbeat_age_secs(base: &Path) -> Option<u64> {
    // Read only small text; the key=value format is order-tolerant.
    let text = fs::read_to_string(base.join(crate::paths::HEARTBEAT)).ok()?;
    let epoch = text.lines().find_map(|line| {
        line.strip_prefix("epoch=")
            .and_then(|v| v.trim().parse::<u64>().ok())
    })?;
    // A backwards clock yields None, not a fake huge age.
    epoch_secs().checked_sub(epoch)
}

/// Pure watchdog: counts consecutive bad status samples.
#[derive(Clone, Copy, Debug, Default)]
pub struct Watchdog {
    /// Current number of consecutive bad samples.
    pub bad_samples: u32,
}

impl Watchdog {
    /// Observe one sample; true means the engine is worth restarting.
    pub fn observe(&mut self, should_mine: bool, hashrate_hs: Option<f64>) -> bool {
        // Should not be mining: not stuck, reset the count.
        if !should_mine {
            self.bad_samples = 0;
            return false;
        }
        // Positive hashrate proves the engine is alive and working.
        if hashrate_hs.is_some_and(|h| h > 0.0) {
            self.bad_samples = 0;
            return false;
        }
        // Empty API/zero hashrate in a row is counted up to the threshold.
        self.bad_samples = self.bad_samples.saturating_add(1);
        if self.bad_samples >= WATCHDOG_BAD_SAMPLES {
            // Reset after triggering so the next restart needs fresh evidence.
            self.bad_samples = 0;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(name: &str) -> PathBuf {
        // Unique folder per test so parallel tests do not overwrite each other.
        let base = std::env::temp_dir().join(format!(
            "tenax-health-{name}-{}-{}",
            std::process::id(),
            epoch_secs()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn backup_restores_only_corrupt_file() {
        // A valid backup restores a corrupt file, not overwrite a valid file.
        let base = temp_base("backup");
        let path = base.join("config.toml");
        fs::write(&path, b"valid").unwrap();
        backup_file(&path).unwrap();
        fs::write(&path, b"newer-valid").unwrap();
        assert!(!restore_if_corrupt(&path, |b| b != b"corrupt").unwrap());
        assert_eq!(fs::read(&path).unwrap(), b"newer-valid");
        fs::write(&path, b"corrupt").unwrap();
        assert!(restore_if_corrupt(&path, |b| b != b"corrupt").unwrap());
        assert_eq!(fs::read(&path).unwrap(), b"valid");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn watchdog_needs_sustained_bad_samples() {
        // One bad sample is not a restart yet; the full threshold is.
        let mut watchdog = Watchdog::default();
        for _ in 1..WATCHDOG_BAD_SAMPLES {
            assert!(!watchdog.observe(true, None));
        }
        assert!(watchdog.observe(true, Some(0.0)));
        // Healthy hashrate and pause both reset the count.
        assert!(!watchdog.observe(true, Some(10.0)));
        assert_eq!(watchdog.bad_samples, 0);
        assert!(!watchdog.observe(false, None));
    }

    #[test]
    fn append_log_flattens_and_rotates() {
        // Multi-line events become one line; a full log rotates once.
        let base = temp_base("log");
        append_log(&base, "panic: line one\nline two");
        let text = fs::read_to_string(base.join("logs/health.log")).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("line one line two"));
        fs::write(
            base.join("logs/health.log"),
            vec![b'x'; MAX_LOG_BYTES as usize],
        )
        .unwrap();
        append_log(&base, "after rotate");
        assert!(base.join("logs/health.log.1").exists());
        let text = fs::read_to_string(base.join("logs/health.log")).unwrap();
        assert!(text.contains("after rotate"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn heartbeat_age_is_readable() {
        // A fresh heartbeat has a small age and contains no secrets.
        let base = temp_base("heartbeat");
        write_heartbeat(&base, "running", "Running", Some(123.0), 2);
        assert!(heartbeat_age_secs(&base).unwrap() <= 2);
        let text = fs::read_to_string(base.join(crate::paths::HEARTBEAT)).unwrap();
        assert!(!text.contains("wallet"));
        assert!(!text.contains("token"));
        let _ = fs::remove_dir_all(base);
    }
}
