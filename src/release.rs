//! Autostart, update check, uninstall (release commands).
//! Responsibility: logon Scheduled Task (primary) + registry Run
//! (fallback), version reporting, clean removal.
//! Not: Windows service (needs admin, Defender risk), auto-replacing the
//! binary (unsigned, updates are report-only), packaging, Defender.
//! Dependencies: std + schtasks/reg/curl built into Windows 10/11, zero crates.
//! Extension point: a new release command here + a branch in main + README.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode};

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const APP: &str = "Tenax";

// Running exe path: basis for the app folder + autostart target.
fn exe() -> io::Result<PathBuf> {
    std::env::current_exe()
}

// Run a Windows command quietly; non-zero exit code = text Err.
fn run_quiet(program: &str, args: &[&str]) -> Result<(), String> {
    // output() swallows schtasks/reg stdout/stderr so the tray stays clean.
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program} failed to run: {e}"))?;
    // Success only on exit code 0; the OS message is passed through as-is.
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

// Minimal XML escaping for the exe path in the task definition.
fn xml_escape(text: &str) -> String {
    // Ampersand first so later escapes are not re-escaped.
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

// Scheduled Task definition: logon + 30s delay (network ready),
// restart-on-failure 3x every 1 minute (a crashed tray revives; a clean
// Exit with exit 0 is not revived), battery does not stop the task,
// no run-time limit, duplicate instances are ignored.
fn task_xml(exe_path: &std::path::Path) -> String {
    // The exe folder becomes the working dir: relative config/engine are found.
    let dir = exe_path.parent().unwrap_or(exe_path);
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n",
            "<Task version=\"1.2\" ",
            "xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n",
            "<RegistrationInfo><Description>Tenax tray miner</Description>",
            "</RegistrationInfo>\n",
            "<Triggers><LogonTrigger><Enabled>true</Enabled>",
            "<Delay>PT30S</Delay></LogonTrigger>",
            "<CalendarTrigger><Repetition><Interval>PT5M</Interval>",
            "<Duration>PT24H</Duration><StopAtDurationEnd>false</StopAtDurationEnd>",
            "</Repetition><StartBoundary>2026-01-01T00:00:00</StartBoundary>",
            "<Enabled>true</Enabled><ScheduleByDay><DaysInterval>1</DaysInterval>",
            "</ScheduleByDay></CalendarTrigger></Triggers>\n",
            "<Principals><Principal id=\"Author\">",
            "<LogonType>InteractiveToken</LogonType>",
            "<RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\n",
            "<Settings>",
            "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<AllowHardTerminate>true</AllowHardTerminate>",
            "<StartWhenAvailable>true</StartWhenAvailable>",
            "<RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>",
            "<AllowStartOnDemand>true</AllowStartOnDemand>",
            "<Enabled>true</Enabled><Hidden>false</Hidden>",
            "<RunOnlyIfIdle>false</RunOnlyIfIdle>",
            "<WakeToRun>false</WakeToRun>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<Priority>7</Priority>",
            "<RestartOnFailure><Interval>PT1M</Interval><Count>3</Count>",
            "</RestartOnFailure></Settings>\n",
            "<Actions Context=\"Author\"><Exec><Command>{}</Command>",
            "<Arguments>tray {}</Arguments>",
            "<WorkingDirectory>{}</WorkingDirectory>",
            "</Exec></Actions>\n</Task>\n"
        ),
        xml_escape(&exe_path.display().to_string()),
        crate::paths::SCHEDULED_ARG,
        xml_escape(&dir.display().to_string())
    )
}

// Install the Scheduled Task via a temporary XML file (the schtasks CLI has
// no restart-on-failure option; XML is the only way without a crate).
fn install_task() -> Result<(), String> {
    let exe_path = exe().map_err(|e| e.to_string())?;
    // XML in the user temp folder; deleted again whatever the outcome.
    let xml_path = std::env::temp_dir().join("tenax-task.xml");
    // schtasks expects UTF-16LE + BOM for /XML.
    let mut bytes = vec![0xFF, 0xFE];
    for unit in task_xml(&exe_path).encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&xml_path, bytes).map_err(|e| format!("write task XML: {e}"))?;
    // /F overwrites the old task: reinstalling = self-healing a stale definition.
    let result = run_quiet(
        "schtasks",
        &[
            "/Create",
            "/TN",
            APP,
            "/XML",
            &xml_path.display().to_string(),
            "/F",
        ],
    );
    // The temporary file must not be left behind containing the install path.
    let _ = std::fs::remove_file(&xml_path);
    result
}

// HKCU registry Run: fallback if the Scheduled Task is rejected by policy.
fn install_registry() -> Result<(), String> {
    let exe_path = exe().map_err(|e| e.to_string())?;
    // Registry value: quoted exe path + tray argument.
    run_quiet(
        "reg",
        &[
            "add",
            RUN_KEY,
            "/v",
            APP,
            "/t",
            "REG_SZ",
            "/d",
            &format!(
                "\"{}\" tray {}",
                exe_path.display(),
                crate::paths::SCHEDULED_ARG
            ),
            "/f",
        ],
    )
}

/// Install/remove autostart, silently (for the tray). On: Scheduled Task
/// logon with 30s delay + restart-on-failure; failure -> registry Run.
/// Off: remove both. Effect: user task/registry, without admin.
pub fn set_autostart(enable: bool) -> Result<(), String> {
    if enable {
        // Primary task; registry only if the task fails entirely.
        // Task success removes any stale registry fallback so the
        // two mechanisms never launch the tray together.
        match install_task() {
            Ok(()) => {
                let _ = run_quiet("reg", &["delete", RUN_KEY, "/v", APP, "/f"]);
                Ok(())
            }
            Err(_) => install_registry(),
        }
    } else {
        // Remove both; one that simply does not exist is not a failure.
        let _ = run_quiet("schtasks", &["/Delete", "/TN", APP, "/F"]);
        let _ = run_quiet("reg", &["delete", RUN_KEY, "/v", APP, "/f"]);
        Ok(())
    }
}

/// Actual autostart status for doctor: task and/or registry.
pub fn autostart_status() -> String {
    // Read-only query; a failed query = that mechanism is treated as absent.
    let task = run_quiet("schtasks", &["/Query", "/TN", APP]).is_ok();
    let registry = run_quiet("reg", &["query", RUN_KEY, "/v", APP]).is_ok();
    // Name both so config-vs-OS drift is visible in doctor.
    match (task, registry) {
        (true, true) => "Scheduled Task + registry Run".to_owned(),
        (true, false) => "Scheduled Task logon + every 5 minutes".to_owned(),
        (false, true) => "registry Run (fallback)".to_owned(),
        (false, false) => "not installed".to_owned(),
    }
}

/// Install/remove autostart, CLI version: same as set_autostart,
/// plus a one-line report to the terminal.
pub fn autostart(enable: bool) -> ExitCode {
    match set_autostart(enable) {
        Ok(()) => {
            println!("autostart {}", if enable { "on" } else { "off" });
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("autostart failed: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Check latest GitHub release tag. Report only; never auto-download or
/// replace the running binary (unsigned build, user verifies SHA256SUMS).
/// Check the latest version, report only; do not download/replace the exe.
pub fn update_check() -> ExitCode {
    // Built-in Windows curl: -f fails on HTTP errors, no HTTP crate.
    let out = Command::new("curl.exe")
        .args([
            "-fsSL",
            "--connect-timeout",
            "10",
            "--max-time",
            "30",
            "-H",
            "Accept: application/vnd.github+json",
            "https://api.github.com/repos/rivadmorin/tenax-xmr/releases/latest",
        ])
        .output();
    // HTTP success, a corrupt response, and network failure are distinguished here.
    match out {
        // Response received: find tag_name without a full JSON parser.
        Ok(o) if o.status.success() => {
            let body = String::from_utf8_lossy(&o.stdout);
            // Cut manually around "tag_name": enough for one field.
            match body
                .split("\"tag_name\"")
                .nth(1)
                .and_then(|s| s.split('"').nth(1))
            {
                // Tag found: report the installed vs latest version.
                Some(tag) => {
                    println!(
                        "installed v{}; latest release {tag}",
                        env!("CARGO_PKG_VERSION")
                    );
                    // Version differs: direct to a manual download + checksum verification.
                    if tag.trim_start_matches('v') != env!("CARGO_PKG_VERSION") {
                        println!(
                            "download manually from the official release, verify SHA256SUMS before replacing the file"
                        );
                    }
                    ExitCode::SUCCESS
                }
                // Tag not found: the response is not in the expected shape.
                None => {
                    eprintln!("release response unreadable");
                    ExitCode::FAILURE
                }
            }
        }
        // Offline / HTTP error / private repo: one general failure message.
        _ => {
            eprintln!("update check failed (offline or GitHub unreachable)");
            ExitCode::FAILURE
        }
    }
}

/// Remove autostart + program files. Config deleted only on explicit yes.
/// Running exe cannot delete itself: hand off to a delayed cmd delete.
/// Remove autostart + app files; ask about the config first.
pub fn uninstall() -> ExitCode {
    // Autostart is turned off first; its failure does not stop the uninstall.
    let _ = autostart(false);
    // Exe folder = the app folder to be deleted.
    let dir = match exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        Some(d) => d,
        None => return ExitCode::FAILURE,
    };
    // The config contains the wallet: deleted only on an explicit y answer.
    print!("Delete config.toml too? [y/N] ");
    // Flush so the prompt shows before waiting for input.
    let _ = io::stdout().flush();
    let mut answer = String::new();
    let _ = io::stdin().read_line(&mut answer);
    // Safe default: anything other than exactly y keeps the config.
    let keep_config = !answer.trim().eq_ignore_ascii_case("y");
    // Delete only known Tenax files; unknown files in the folder are
    // the user's and are never swept away.
    let known = [
        "config.toml.bak",
        "config.toml.bak.sha256",
        crate::paths::STATE,
        "tenax.state.bak",
        "tenax.state.bak.sha256",
        crate::paths::HEARTBEAT,
        crate::paths::LOCK,
        "README.md",
        "config.example.toml",
        "LICENSE",
        "SHA256SUMS",
    ];
    for name in known {
        let _ = std::fs::remove_file(dir.join(name));
    }
    if !keep_config {
        let _ = std::fs::remove_file(dir.join(crate::paths::CONFIG));
    }
    // Known Tenax directories only.
    for name in ["engine", "logs"] {
        let _ = std::fs::remove_dir_all(dir.join(name));
    }
    // A cmd delayed by 2 seconds deletes the exe after this process exits.
    if let Ok(p) = exe() {
        let _ = Command::new("cmd")
            .args([
                "/C",
                &format!("timeout /t 2 /nobreak >nul & del /f /q \"{}\"", p.display()),
            ])
            .spawn();
    }
    // The final report states the config's fate so the user does not guess.
    println!(
        "Tenax deleted{}",
        if keep_config {
            ", config.toml kept"
        } else {
            ""
        }
    );
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // Task XML contains the delay, restart, battery, escaped path.
    fn task_xml_has_persistence_settings() {
        let xml = task_xml(std::path::Path::new(r"C:\A & B\tenax.exe"));
        assert!(xml.contains("<Delay>PT30S</Delay>"));
        assert!(xml.contains("<Interval>PT5M</Interval>"));
        assert!(xml.contains("<RestartOnFailure>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains(r"C:\A &amp; B\tenax.exe"));
        assert!(xml.contains("<Arguments>tray --scheduled</Arguments>"));
    }
}
