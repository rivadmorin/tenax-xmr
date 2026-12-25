//! Security doctor: evaluates install file contents, without running the engine.
//! Responsibility: check pool/TLS/fingerprint, local runtime.json, leftover
//! forbidden files. Pure evaluation logic so it is testable on any platform.
//! Not: modifying files, Defender, or running XMRig.
//! Dependencies: `config` only. The caller reads paths from the exe folder.
//! Extension point: a new check = a pure evaluation function + test, level Ok/Warn/Fail.

use crate::config::{validate_fingerprint, validate_pools, Config};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Level {
    Ok,
    Warn,
    Fail,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Check {
    level: Level,
    message: String,
}

fn check(level: Level, message: impl Into<String>) -> Check {
    // Compact constructor so each check reads as level+message only.
    Check {
        level,
        message: message.into(),
    }
}

/// Everything doctor needs to know, already read by the caller.
#[derive(Default)]
struct Inputs<'a> {
    /// Contents of config.toml, None if the file does not exist.
    config_toml: Option<&'a str>,
    engine_exists: bool,
    /// Contents of engine/runtime.json, None if it has never started.
    runtime_json: Option<&'a str>,
    /// Contents of tenax.lock, None if there is no lock.
    lock_contents: Option<&'a str>,
}

fn evaluate(inputs: &Inputs<'_>) -> Vec<Check> {
    // Collect all checks, do not early-return: the user sees every problem.
    let mut out = Vec::new();

    // --- config + wallet + pool + fingerprint ---
    let config = match inputs.config_toml {
        // Without a config there is nothing further to evaluate; this is Fail, not Warn.
        None => {
            out.push(check(
                Level::Fail,
                "config.toml missing; run the wizard/config-example then fill in the wallet",
            ));
            None
        }
        // Re-parse from text: doctor does not trust a config that is not yet valid.
        Some(text) => match Config::parse(text) {
            // A valid config unlocks the derived pool/fingerprint checks below.
            Ok(config) => {
                out.push(check(Level::Ok, "config.toml valid, wallet format correct"));
                Some(config)
            }
            // The parse cause is shown as-is so the user can fix the file.
            Err(e) => {
                out.push(check(Level::Fail, format!("config.toml invalid: {e}")));
                None
            }
        },
    };

    // Derived checks only if a config exists; avoid misleading double Fails.
    if let Some(config) = &config {
        // Allowlist+TLS are re-evaluated here even though parsing already validated them.
        match validate_pools(config) {
            Ok(()) => out.push(check(Level::Ok, "HashVault pool allowlist, TLS active")),
            Err(e) => out.push(check(Level::Fail, e)),
        }
        // Active pinning is Ok, empty is Warn (not Fail), broken format is Fail.
        match validate_fingerprint(&config.tls_fingerprint) {
            Ok(Some(_)) => out.push(check(
                Level::Ok,
                "tls_fingerprint set to 64 hex (pinning active)",
            )),
            Ok(None) => out.push(check(
                Level::Warn,
                "tls_fingerprint empty: XMRig built-in certificate validation only, pinning not active yet",
            )),
            Err(e) => out.push(check(Level::Fail, e)),
        }
    }

    // --- engine ---
    // A missing engine = cannot mine at all, so Fail.
    out.push(if inputs.engine_exists {
        check(Level::Ok, "engine/xmrig.exe present")
    } else {
        check(Level::Fail, "engine/xmrig.exe missing")
    });

    // --- runtime.json: stale / deviating from config ---
    match inputs.runtime_json {
        // Never having started is normal: Warn, not Fail.
        None => out.push(check(
            Level::Warn,
            "engine/runtime.json missing (never started)",
        )),
        // Substring checks without a JSON parser: enough to detect a stale/deviating runtime.
        Some(json) => {
            // An API open to the network is the main risk; it must be exactly localhost.
            if json.contains("\"host\": \"127.0.0.1\"") {
                out.push(check(Level::Ok, "Engine API only on 127.0.0.1"));
            } else {
                out.push(check(
                    Level::Fail,
                    "Engine API in runtime.json is not 127.0.0.1",
                ));
            }
            // Both endpoints must be present; only one means the runtime deviates.
            if json.contains("pool.hashvault.pro:443") && json.contains("pool.hashvault.sh:443") {
                out.push(check(Level::Ok, "runtime.json HashVault pool"));
            } else {
                out.push(check(
                    Level::Fail,
                    "runtime.json pool deviates from the HashVault allowlist",
                ));
            }
            // TLS off in the runtime overrides a good config; check the actual file.
            if json.contains("\"tls\": true") {
                out.push(check(Level::Ok, "runtime.json TLS active"));
            } else {
                out.push(check(Level::Fail, "runtime.json TLS not active"));
            }
            // A runtime wallet differing from config = stale file; Warn to restart.
            if let Some(config) = &config {
                if json.contains(&config.wallet) {
                    out.push(check(Level::Ok, "runtime.json wallet matches config.toml"));
                } else {
                    out.push(check(
                        Level::Warn,
                        "runtime.json wallet differs from config.toml (stale, restart the tray)",
                    ));
                }
            }
            // An old token in a stale file is useless after the tray dies,
            // but the file itself still must not be shared.
            if json.contains("\"access-token\": \"\"") {
                out.push(check(Level::Fail, "runtime.json access-token empty"));
            }
        }
    }

    // --- lock ---
    match inputs.lock_contents {
        // Without a lock the tray is not running; a clean state, not a problem.
        None => out.push(check(
            Level::Ok,
            "no tenax.lock file (not proof the tray is stopped)",
        )),
        // An existing lock is ambiguous: tray running or crash leftover; do not auto-delete.
        Some(contents) => {
            let pid = contents.trim();
            // A numeric PID vs foreign contents are distinguished so the deletion advice is right.
            if !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) {
                out.push(check(
                    Level::Warn,
                    format!("tenax.lock diagnostic PID {pid}; file presence is not proof the tray is alive, the Windows named mutex is the real lock"),
                ));
            } else {
                out.push(check(
                    Level::Warn,
                    "tenax.lock diagnostic contents unknown; Windows named mutex lock",
                ));
            }
        }
    }

    out
}

fn render(checks: &[Check]) -> String {
    // Fixed-width level tags so the message column stays neatly aligned.
    let mut text = String::from("Tenax security doctor\n");
    for c in checks {
        let tag = match c.level {
            Level::Ok => "OK  ",
            Level::Warn => "WARN",
            Level::Fail => "FAIL",
        };
        text.push_str(&format!("[{tag}] {}\n", c.message));
    }
    text
}

/// Read files from the install folder, then evaluate. The only I/O here.
/// Security check report for the install folder; read-only, without the engine.
pub fn report(base: &std::path::Path) -> String {
    // Thin I/O: a missing file becomes None, evaluate decides its level.
    let config = std::fs::read_to_string(base.join(crate::paths::CONFIG)).ok();
    let runtime = std::fs::read_to_string(base.join("engine/runtime.json")).ok();
    let lock = std::fs::read_to_string(base.join(crate::paths::LOCK)).ok();
    // Pure evaluation first, rendering later: logic testable without files.
    let checks = evaluate(&Inputs {
        config_toml: config.as_deref(),
        engine_exists: base.join("engine/xmrig.exe").exists(),
        runtime_json: runtime.as_deref(),
        lock_contents: lock.as_deref(),
    });
    render(&checks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good_config() -> String {
        // Minimal valid config: the rest is HashVault defaults.
        format!("wallet = \"{}\"\n", "4".repeat(95))
    }

    fn good_runtime() -> String {
        // Example runtime that passes every substring check.
        format!(
            "{{\"http\":{{\"host\": \"127.0.0.1\",\"access-token\": \"abc\"}},\"pools\":[{{\"url\":\"pool.hashvault.pro:443\",\"user\":\"{}\",\"tls\": true}},{{\"url\":\"pool.hashvault.sh:443\",\"tls\": true}}]}}",
            "4".repeat(95)
        )
    }

    #[test]
    fn good_setup_no_fail_fingerprint_warns() {
        // Good setup: zero Fail, the only Warn is the empty fingerprint.
        let cfg = good_config();
        let runtime = good_runtime();
        let checks = evaluate(&Inputs {
            config_toml: Some(&cfg),
            engine_exists: true,
            runtime_json: Some(&runtime),
            lock_contents: None,
        });
        assert!(checks.iter().all(|c| c.level != Level::Fail), "{checks:?}");
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Warn && c.message.contains("fingerprint")));
    }

    #[test]
    fn bad_pool_and_public_api_fail() {
        // Foreign pool+public API+missing engine+empty token must Fail.
        let cfg = format!(
            "wallet = \"{}\"\npool = \"pool.other.example:443\"\n",
            "4".repeat(95)
        );
        let runtime = "{\"host\": \"0.0.0.0\",\"access-token\": \"\"}";
        let checks = evaluate(&Inputs {
            config_toml: Some(&cfg),
            engine_exists: false,
            runtime_json: Some(runtime),
            lock_contents: Some("1234\n"),
        });
        assert!(checks.iter().any(|c| c.level == Level::Fail));
        assert!(checks
            .iter()
            .any(|c| c.message.contains("pool not allowed")));
        assert!(checks.iter().any(|c| c.message.contains("not 127.0.0.1")));
        assert!(checks
            .iter()
            .any(|c| c.message.contains("xmrig.exe missing")));
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Warn && c.message.contains("PID 1234")));
    }

    #[test]
    fn missing_everything_fails_without_panic() {
        // All-empty inputs must report Fail, not panic.
        let checks = evaluate(&Inputs::default());
        assert!(checks.iter().any(|c| c.level == Level::Fail));
        assert!(render(&checks).contains("[FAIL]"));
    }

    #[test]
    fn stale_runtime_wallet_warns() {
        // A stale runtime wallet+foreign lock are Warn only, not Fail.
        let cfg = good_config();
        let runtime = good_runtime().replace(&"4".repeat(95), &"8".repeat(95));
        let checks = evaluate(&Inputs {
            config_toml: Some(&cfg),
            engine_exists: true,
            runtime_json: Some(&runtime),
            lock_contents: Some("not-a-pid"),
        });
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Warn && c.message.contains("stale")));
        assert!(checks.iter().any(|c| c.message.contains("unknown")));
    }
}
