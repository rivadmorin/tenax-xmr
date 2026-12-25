//! Tenax CLI entry point: command routing only.
//! Responsibility: module list, base folder (exe folder), dispatch of
//! `tray`/`doctor`/`config-example`/`autostart-*`/`update`/`uninstall`.
//! Not: mining/UI logic; all of that lives in its own module.
//! Dependencies: all modules (the only one allowed to know everything).
//! Extension point: new command = match arm + function in the owning module
//! + help line + README. New module = `mod` here + `//!` header.

mod config;
mod doctor;
mod doctor_security;
mod engine;
mod generator;
mod health;
mod lock;
mod paths;
mod platform;
mod profile;
mod release;
mod runner;
mod state;
mod tray_glue;
// winutil is Windows FFI only; other modules are portable for tests/CI.
mod window;
#[cfg(windows)]
mod winutil;
mod wizard;

use std::path::PathBuf;
use std::process::ExitCode;

// Exe folder = config/engine folder; fallback is the working folder.
fn base_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// A scheduled launch must not fight a legitimate Exit/autostart-off.
/// Manual launch may always open the tray to Start again. Pure, tested.
fn scheduled_should_exit(scheduled: bool, autostart: bool, desired: state::Desired) -> bool {
    // Only scheduled mode is restricted; a manual click is user intent.
    scheduled && (!autostart || desired == state::Desired::Stopped)
}

// Tray path: first-time setup if needed, then the tray.
fn run_tray(scheduled: bool) -> Result<(), String> {
    let base = base_dir();
    let config_path = base.join(paths::CONFIG);
    // Dropped worker profile imports before the wizard is considered.
    if let Err(error) = profile::import_dropped(&base, health::epoch_secs()) {
        health::append_log(&base, &format!("profile import refused: {error}"));
    }
    // A periodic task before first-time setup must not pop up the wizard.
    if scheduled && !config_path.exists() {
        return Ok(());
    }
    // No config yet: wizard first, before the tray runs.
    if !config_path.exists() {
        // First-time setup: native wizard, save config, then tray.
        let Some(config) = window::run_wizard(&config::Config::default())? else {
            return Ok(()); // cancelled by user
        };
        // Save the wizard result; save failure = run failure.
        config.save(&config_path).map_err(|e| e.to_string())?;
        // The wizard's autostart choice is installed once at first-time setup.
        if config.autostart {
            let _ = release::set_autostart(true);
        }
    }
    // Legitimate Exit/autostart-off: the periodic trigger exits at once,
    // without reviving the tray process against the user's decision.
    if scheduled {
        // Restore a corrupt config from its checksum backup first,
        // so the Exit/autostart check reads real values. Still
        // corrupt after restore: scheduled launch exits instead of
        // bypassing the user's Exit decision.
        let _ = health::restore_if_corrupt(&config_path, |bytes| {
            std::str::from_utf8(bytes)
                .map(|text| config::Config::parse(text).is_ok())
                .unwrap_or(false)
        });
        let Ok(text) = std::fs::read_to_string(&config_path) else {
            return Ok(());
        };
        let Ok(config) = config::Config::parse(&text) else {
            return Ok(());
        };
        if scheduled_should_exit(true, config.autostart, state::load(&base)) {
            return Ok(());
        }
    }
    // Config ready: hand over to the tray.
    tray_glue::run(scheduled)
}

// CLI lock gate for autostart-off/uninstall. Empty lock or
// no config yet = allow; if set, the correct stdin password is required.
// Limit: stdin echo is visible in the terminal (ponytail, noted in README).
fn require_lock() -> bool {
    // Read config; parse failure/missing is not this gate's concern.
    let Ok(text) = std::fs::read_to_string(base_dir().join(paths::CONFIG)) else {
        return true;
    };
    let Ok(config) = config::Config::parse(&text) else {
        return true;
    };
    // No lock set yet: allow; doctor is what issues the WARN.
    if config.lock.is_empty() {
        return true;
    }
    // One-line prompt; the password is not echoed back by Tenax.
    eprint!("Tenax lock password: ");
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    // Strip only the newline; spaces in the user's password are kept.
    let password = line.trim_end_matches(['\r', '\n']);
    if lock::verify(&config.lock, password) {
        true
    } else {
        eprintln!("wrong password, action rejected");
        false
    }
}

fn main() -> ExitCode {
    // Crash evidence first: panics land in logs/health.log.
    health::install_panic_hook(base_dir());
    // First argument is the command; --scheduled only marks the Tenax task.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scheduled = args.iter().any(|arg| arg == paths::SCHEDULED_ARG);
    let command = args.into_iter().find(|arg| arg != paths::SCHEDULED_ARG);
    // Command routing only; logic lives in each owning module.
    match command.as_deref() {
        // No argument = tray: double-clicking the exe runs it directly.
        None | Some("tray") => match run_tray(scheduled) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                // Record and report; scheduled launches stay silent in UI
                // but the health log keeps the reason.
                health::append_log(&base_dir(), &format!("tray error: {error}"));
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        // Doctor: general report then security report, one output.
        Some("doctor") => {
            print!("{}", doctor::report());
            print!("{}", doctor_security::report(&base_dir()));
            ExitCode::SUCCESS
        }
        // Example config to stdout so it can be piped to a file.
        Some("config-example") => {
            print!("{}", config::Config::example());
            ExitCode::SUCCESS
        }
        // Release commands are forwarded as-is to release.
        Some("autostart-on") => release::autostart(true),
        // Turning autostart off/uninstall requires the lock if set.
        Some("autostart-off") => {
            if require_lock() {
                release::autostart(false)
            } else {
                ExitCode::FAILURE
            }
        }
        Some("export-profile") => {
            let text = std::fs::read_to_string(base_dir().join(paths::CONFIG));
            match text
                .map_err(|e| e.to_string())
                .and_then(|t| config::Config::parse(&t).map_err(|e| e.to_string()))
            {
                Ok(config) => {
                    let path = base_dir().join(profile::PROFILE_FILE);
                    match std::fs::write(&path, profile::export(&config, "owner-mesh")) {
                        Ok(()) => {
                            println!("wrote {}", path.display());
                            ExitCode::SUCCESS
                        }
                        Err(e) => {
                            eprintln!("{e}");
                            ExitCode::FAILURE
                        }
                    }
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("update") => release::update_check(),
        Some("uninstall") => {
            if require_lock() {
                release::uninstall()
            } else {
                ExitCode::FAILURE
            }
        }
        // Brief help: command list only.
        Some("help" | "--help" | "-h") => {
            println!(
                "Tenax — Windows tray XMR miner\n\nCommands:\n  tenax tray\n  tenax doctor\n  tenax config-example\n  tenax autostart-on\n  tenax autostart-off\n  tenax update\n  tenax uninstall"
            );
            ExitCode::SUCCESS
        }
        // Unknown command: error + failure exit, not silence.
        Some(other) => {
            eprintln!("unknown command: {other}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // Scheduled respects Exit/autostart-off; manual is always allowed.
    fn scheduled_respects_exit_and_autostart() {
        assert!(scheduled_should_exit(true, true, state::Desired::Stopped));
        assert!(scheduled_should_exit(true, false, state::Desired::Running));
        assert!(!scheduled_should_exit(true, true, state::Desired::Paused));
        assert!(!scheduled_should_exit(
            false,
            false,
            state::Desired::Stopped
        ));
    }
}
