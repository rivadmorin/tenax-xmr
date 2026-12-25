//! Basic diagnostic report (`tenax doctor`): config, engine, platform.
//! Responsibility: read-only report text for humans.
//! Not: security checks (doctor_security) or fixing anything.
//! Dependencies: `config`, `engine`, `release`, `state` (no secrets).
//! Extension point: new check lines in `report`, still without wallet/token.

use std::fs;
use std::path::PathBuf;

use crate::config::Config;
use crate::engine::xmrig_config_json;

/// Read-only text report; does not print the wallet/token.
pub fn report() -> String {
    // Exe folder base (portable install); detection failure falls back to cwd.
    let base = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    // Best-effort CPU info: a read failure shows unknown, not an error.
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get().to_string())
        .unwrap_or_else(|_| "unknown".to_owned());
    // Existence check only; doctor does not run/validate the binary.
    let engine = if base.join("engine/xmrig.exe").exists() {
        "present"
    } else {
        "missing"
    };

    // The three config states are normalized to the same tuple for uniform rendering.
    let (config_status, profile, mode, autostart, pool, pool_backup, engine_config, lock_status) =
        match fs::read_to_string(base.join(crate::paths::CONFIG)) {
            // An existing file is not necessarily valid: parsing decides the displayed status.
            Ok(input) => match Config::parse(&input) {
                Ok(config) => {
                    let generated = xmrig_config_json(&config, 0, "");
                    // Dummy port/token generation: proof the JSON is ready without leaking secrets.
                    let engine_config = if generated.contains(&config.pool) {
                        "ready"
                    } else {
                        "not ready"
                    };
                    (
                        "valid".to_owned(),
                        config.profile.as_str().to_owned(),
                        config.mode.as_str().to_owned(),
                        config.autostart.to_string(),
                        config.pool.clone(),
                        config.pool_backup.clone(),
                        engine_config,
                        // Lock status only; the hash is never printed.
                        if config.lock.is_empty() {
                            "NOT set (WARN: Pause/Exit not locked)".to_owned()
                        } else {
                            "set".to_owned()
                        },
                    )
                }
                // Broken config: show the cause, other fields get the '-' placeholder.
                Err(error) => (
                    format!("invalid: {error}"),
                    "-".to_owned(),
                    "-".to_owned(),
                    "-".to_owned(),
                    "-".to_owned(),
                    "-".to_owned(),
                    "not ready",
                    "-".to_owned(),
                ),
            },
            // A missing file is not broken: show the defaults that will be used.
            Err(_) => {
                let config = Config::default();
                (
                    "missing".to_owned(),
                    config.profile.as_str().to_owned(),
                    config.mode.as_str().to_owned(),
                    config.autostart.to_string(),
                    config.pool.clone(),
                    config.pool_backup.clone(),
                    "not created yet",
                    "not set".to_owned(),
                )
            }
        };

    // Final rendering deliberately has no wallet/token so it is safe to share.
    format!(
        concat!(
            "Tenax doctor\n",
            "OS: {}\n",
            "Architecture: {}\n",
            "Logical CPUs: {}\n",
            "config.toml: {}\n",
            "Profile: {}\n",
            "Mode: {}\n",
            "Autostart: {}\n",
            "engine/xmrig.exe: {}\n",
            "XMRig configuration: {}\n",
            "Pool: {}\n",
            "Backup pool: {}\n",
            "Password lock: {}\n",
            "Desired state: {}\n",
            "Autostart installed: {}\n",
            "Heartbeat: {}\n",
            "Health log: {}\n",
            "Profile file: {}\n"
        ),
        std::env::consts::OS,
        std::env::consts::ARCH,
        cpus,
        config_status,
        profile,
        mode,
        autostart,
        engine,
        engine_config,
        pool,
        pool_backup,
        lock_status,
        // Desired + actual autostart: persistence drift becomes visible.
        crate::state::load(&base).as_str(),
        crate::release::autostart_status(),
        crate::health::heartbeat_age_secs(&base)
            .map(|age| format!("{age} seconds ago"))
            .unwrap_or_else(|| "missing".to_owned()),
        if base.join("logs/health.log").exists() {
            "present"
        } else {
            "missing"
        },
        // A dropped profile beside an existing config is never applied.
        if base.join(crate::profile::PROFILE_FILE).exists() {
            "present (imports only when no config exists)"
        } else {
            "none"
        },
    )
}
