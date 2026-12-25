//! Profile drop: master exports, worker imports one file.
//! Responsibility: profile format, checksum, export/import rules.
//! Not: mesh transport, pairing ticket exchange (Phase 2 fields
//! exist but stay empty until Iroh lands), UI confirmation.
//! Dependencies: `config`, `health` checksum, `paths`.
//! Extension point: new field = parse key + serialize + test.

use crate::config::Config;
use std::path::Path;

/// Profile file name dropped beside the exe.
pub const PROFILE_FILE: &str = "tenax-profile.toml";

/// Parsed profile: public settings plus future mesh fields.
#[derive(Debug, Eq, PartialEq)]
pub struct Profile {
    pub config: Config,
    pub mesh_name: String,
    pub pairing_ticket: String,
    pub pairing_expires: u64,
}

/// Serialize a worker profile from the master's config.
/// Lock hash never leaves the master.
pub fn export(config: &Config, mesh_name: &str) -> String {
    let body = format!(
        "version = 1\nrole = \"worker\"\nwallet = \"{}\"\nworker = \"auto\"\n\
         pool = \"{}\"\npool_backup = \"{}\"\nprofile = \"{}\"\nmode = \"{}\"\n\
         mesh_name = \"{}\"\npairing_ticket = \"\"\npairing_expires = 0\n",
        config.wallet,
        config.pool,
        config.pool_backup,
        config.profile.as_str(),
        config.mode.as_str(),
        mesh_name,
    );
    format!(
        "{body}checksum = \"{}\"\n",
        crate::health::checksum_hex(body.as_bytes())
    )
}

/// Parse and validate a profile. Fail closed on any problem:
/// bad checksum, unknown key, non-allowlist pool, expired ticket.
pub fn parse(text: &str, now_unix: u64) -> Result<Profile, String> {
    let (body, checksum) = text
        .rsplit_once("checksum = \"")
        .ok_or("profile_invalid: missing checksum")?;
    let checksum = checksum.trim().trim_end_matches('"');
    if crate::health::checksum_hex(body.as_bytes()) != checksum {
        return Err("profile_invalid: checksum mismatch".to_owned());
    }
    let mut config = Config::default();
    let mut mesh_name = String::new();
    let mut ticket = String::new();
    let mut expires: u64 = 0;
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("profile_invalid: bad line: {line}"))?;
        let value = value.trim().trim_matches('"');
        match key.trim() {
            "version" if value == "1" => {}
            "version" => return Err("version_mismatch: profile version".to_owned()),
            "role" if value == "worker" => {}
            "role" => return Err("profile_invalid: role must be worker".to_owned()),
            "wallet" => config.wallet = value.to_owned(),
            "worker" => config.worker = value.to_owned(),
            "pool" => config.pool = value.to_owned(),
            "pool_backup" => config.pool_backup = value.to_owned(),
            "profile" => {
                config.profile = match value {
                    "eco" => crate::config::Profile::Eco,
                    "balanced" => crate::config::Profile::Balanced,
                    "max" => crate::config::Profile::Max,
                    "auto" => crate::config::Profile::Auto,
                    other => return Err(format!("profile_invalid: profile {other}")),
                }
            }
            "mode" => {
                config.mode = match value {
                    "always" => crate::config::Mode::Always,
                    "idle" => crate::config::Mode::Idle,
                    other => return Err(format!("profile_invalid: mode {other}")),
                }
            }
            "mesh_name" => mesh_name = value.to_owned(),
            "pairing_ticket" => ticket = value.to_owned(),
            "pairing_expires" => {
                expires = value
                    .parse()
                    .map_err(|_| "profile_invalid: pairing_expires".to_owned())?
            }
            other => return Err(format!("profile_invalid: unknown key {other}")),
        }
    }
    if !ticket.is_empty() && expires <= now_unix {
        return Err("ticket_expired: pairing ticket expired".to_owned());
    }
    config
        .validate()
        .map_err(|e| format!("profile_invalid: {e}"))?;
    Ok(Profile {
        config,
        mesh_name,
        pairing_ticket: ticket,
        pairing_expires: expires,
    })
}

/// Import a dropped profile: only when no config exists yet.
/// On success writes config.toml and deletes the profile file.
/// Returns Ok(true) when imported, Ok(false) when nothing to do.
pub fn import_dropped(base: &Path, now_unix: u64) -> Result<bool, String> {
    let profile_path = base.join(PROFILE_FILE);
    if !profile_path.exists() || base.join(crate::paths::CONFIG).exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&profile_path).map_err(|e| e.to_string())?;
    let profile = parse(&text, now_unix)?;
    let mut config = profile.config;
    if config.worker == "auto" {
        config.worker = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "tenax-worker".into());
    }
    config
        .save(&base.join(crate::paths::CONFIG))
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&profile_path);
    crate::health::append_log(base, "profile imported");
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn master() -> Config {
        Config {
            wallet: format!("4{}", "1".repeat(94)),
            ..Config::default()
        }
    }

    #[test]
    fn export_import_round_trip() {
        let text = export(&master(), "owner-mesh");
        let profile = parse(&text, 0).unwrap();
        assert_eq!(profile.config.wallet, master().wallet);
        assert_eq!(profile.mesh_name, "owner-mesh");
        assert!(profile.config.lock.is_empty());
    }

    #[test]
    fn tampered_profile_rejected() {
        let text = export(&master(), "m").replace("balanced", "max");
        assert!(parse(&text, 0).unwrap_err().contains("checksum"));
    }

    #[test]
    fn bad_pool_rejected() {
        let config = Config {
            pool: "pool.evil.example:443".into(),
            ..master()
        };
        let text = export(&config, "m");
        assert!(parse(&text, 0).unwrap_err().contains("profile_invalid"));
    }
}
