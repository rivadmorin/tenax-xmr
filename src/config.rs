//! Tenax configuration: types, defaults, `config.toml` parser, validation.
//! Responsibility: single source of truth for user settings + HashVault
//! pool allowlist + TLS fingerprint. Parser for a `key = value` TOML subset only.
//! Not: running the engine, UI, or writing the XMRig config (engine).
//! Dependencies: std + `lock` (key format validation; lock is a leaf module).
//! Extension point: a new field = add the field + parser key + `to_toml`
//! + validation + example in `config.example.toml` + round-trip test.

use crate::lock;
use std::fmt;
use std::path::Path;

/// Locked primary HashVault pool (TLS 443).
pub const DEFAULT_POOL: &str = "pool.hashvault.pro:443";
/// Locked backup HashVault pool (official .sh failover).
pub const DEFAULT_POOL_BACKUP: &str = "pool.hashvault.sh:443";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// CPU profile: Eco/Balanced/Max thread target.
pub enum Profile {
    Eco,
    Balanced,
    Max,
    Auto,
}

impl Profile {
    /// Thread percentage hint for XMRig (25/50/100), not a CPU promise.
    pub fn max_threads_hint(self) -> u8 {
        // Rough thread percentage per profile; XMRig decides the actual count.
        match self {
            Self::Eco => 25,
            Self::Balanced => 50,
            Self::Max => 100,
            // Auto ceiling until activity/hardware logic lands: balanced.
            Self::Auto => 50,
        }
    }

    /// Stable name for config.toml/UI; do not change without a migration.
    pub fn as_str(self) -> &'static str {
        // Stable config name; changing it here means migrating old user files.
        match self {
            Self::Eco => "eco",
            Self::Balanced => "balanced",
            Self::Max => "max",
            Self::Auto => "auto",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Mining mode: always, or only while the user is idle.
pub enum Mode {
    Always,
    Idle,
}

impl Mode {
    /// Stable name for config.toml/UI; do not change without a migration.
    pub fn as_str(self) -> &'static str {
        // Stable config name; changing it here means migrating old user files.
        match self {
            Self::Always => "always",
            Self::Idle => "idle",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// All user settings. Safe defaults: idle, pause on battery,
/// autostart on (persistent), HashVault pool. Public wallet only.
pub struct Config {
    pub wallet: String,
    pub worker: String,
    pub pool: String,
    pub pool_backup: String,
    pub tls: bool,
    pub tls_fingerprint: String,
    pub profile: Profile,
    pub mode: Mode,
    pub idle_seconds: u32,
    pub pause_on_battery: bool,
    pub autostart: bool,
    pub donate_level: u8,
    // Password key in salt:hash format; empty = not set yet.
    pub lock: String,
}

impl Default for Config {
    fn default() -> Self {
        // Empty wallet on purpose: the wizard must fill it, other defaults are safe (idle+battery).
        Self {
            wallet: String::new(),
            worker: "tenax-1".to_owned(),
            pool: DEFAULT_POOL.to_owned(),
            pool_backup: DEFAULT_POOL_BACKUP.to_owned(),
            tls: true,
            tls_fingerprint: String::new(),
            profile: Profile::Balanced,
            mode: Mode::Idle,
            idle_seconds: 300,
            pause_on_battery: true,
            // Persistent by default: runs again after login; the wizard can turn it off.
            autostart: true,
            donate_level: 1,
            // Empty until the wizard sets a password; old configs keep working.
            lock: String::new(),
        }
    }
}

#[derive(Debug)]
/// Config parse/validation/save error; message ready to show the user.
pub struct ConfigError(String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Parse the TOML subset, then validate. Unknown keys are rejected.
    pub fn parse(input: &str) -> Result<Self, ConfigError> {
        // Start from defaults: keys the user did not write keep safe values.
        let mut config = Self::default();

        // Line by line so errors can point at the exact line number.
        for (index, raw_line) in input.lines().enumerate() {
            let line = strip_comment(raw_line).trim();
            // Empty/comment-only lines are skipped, not an error.
            if line.is_empty() {
                continue;
            }
            // TOML subset: only the key = value form, no tables/arrays.
            let (key, value) = line.split_once('=').ok_or_else(|| {
                ConfigError(format!("line {}: format must be key = value", index + 1))
            })?;
            let key = key.trim();
            let value = value.trim();

            // Dispatch per key to a typed parser; a wrong type fails on that line.
            match key {
                "wallet" => config.wallet = parse_string(value, index)?,
                "worker" => config.worker = parse_string(value, index)?,
                "pool" => config.pool = parse_string(value, index)?,
                "pool_backup" => config.pool_backup = parse_string(value, index)?,
                "tls" => config.tls = parse_bool(value, index)?,
                "tls_fingerprint" => config.tls_fingerprint = parse_string(value, index)?,
                "profile" => {
                    // Unknown profiles are rejected, never silently become balanced.
                    config.profile = match parse_string(value, index)?.as_str() {
                        "eco" => Profile::Eco,
                        "balanced" => Profile::Balanced,
                        "max" => Profile::Max,
                        "auto" => Profile::Auto,
                        other => {
                            return Err(ConfigError(format!(
                                "line {}: unknown profile: {other}",
                                index + 1
                            )))
                        }
                    }
                }
                "mode" => {
                    // Unknown modes are rejected, never silently become idle.
                    config.mode = match parse_string(value, index)?.as_str() {
                        "always" => Mode::Always,
                        "idle" => Mode::Idle,
                        other => {
                            return Err(ConfigError(format!(
                                "line {}: unknown mode: {other}",
                                index + 1
                            )))
                        }
                    }
                }
                "idle_seconds" => config.idle_seconds = parse_number(value, index)?,
                "pause_on_battery" => config.pause_on_battery = parse_bool(value, index)?,
                "autostart" => config.autostart = parse_bool(value, index)?,
                "donate_level" => config.donate_level = parse_number(value, index)?,
                // Only a salt:hash hash; plaintext never enters the config.
                "lock" => config.lock = parse_string(value, index)?,
                // Fail-closed: a foreign key = typo/other version, reject so it is not ignored.
                other => {
                    return Err(ConfigError(format!(
                        "line {}: unknown key: {other}",
                        index + 1
                    )))
                }
            }
        }

        // Syntax parsing alone is not enough; check full semantics before use.
        config.validate()?;
        Ok(config)
    }

    /// Full validation: wallet, worker, pool allowlist, TLS, fingerprint.
    pub fn validate(&self) -> Result<(), ConfigError> {
        // Wallet checked first: a wrong wallet = mining proceeds go to someone else.
        if !valid_wallet(&self.wallet) {
            return Err(ConfigError(
                "wallet must be a public XMR address of 95 or 106 characters".to_owned(),
            ));
        }
        // Worker becomes the pool label; bound it so it is not empty/oversized.
        if self.worker.trim().is_empty() || self.worker.len() > 64 {
            return Err(ConfigError("worker must be 1-64 characters".to_owned()));
        }
        // Empty pool checked quickly; the exact allowlist is in validate_pools.
        if self.pool.trim().is_empty() {
            return Err(ConfigError("pool must not be empty".to_owned()));
        }
        // Zero seconds makes pause-on-active meaningless; must be positive.
        if self.idle_seconds == 0 {
            return Err(ConfigError(
                "idle_seconds must be greater than 0".to_owned(),
            ));
        }
        // Donate percentage: above 100 makes no sense to XMRig.
        if self.donate_level > 100 {
            return Err(ConfigError("donate_level must be 0-100".to_owned()));
        }
        // Security checks (fingerprint+pool) are delegated, errors wrapped in one type.
        validate_fingerprint(&self.tls_fingerprint).map_err(ConfigError)?;
        validate_pools(self).map_err(ConfigError)?;
        // Empty lock is valid (old config); if set, salt:hash format is required.
        if !self.lock.is_empty() && !lock::valid_format(&self.lock) {
            return Err(ConfigError(
                "lock must be in salt:hash format from the wizard".to_owned(),
            ));
        }
        Ok(())
    }

    /// Serialize back to the format `parse` accepts (round-trip).
    pub fn to_toml(&self) -> String {
        // Fixed field order: config diffs stay readable, strings are escaped.
        format!(
            "wallet = {}\nworker = {}\npool = {}\npool_backup = {}\ntls = {}\ntls_fingerprint = {}\nprofile = \"{}\"\nmode = \"{}\"\nidle_seconds = {}\npause_on_battery = {}\nautostart = {}\ndonate_level = {}\nlock = {}\n",
            toml_string(&self.wallet),
            toml_string(&self.worker),
            toml_string(&self.pool),
            toml_string(&self.pool_backup),
            self.tls,
            toml_string(&self.tls_fingerprint),
            self.profile.as_str(),
            self.mode.as_str(),
            self.idle_seconds,
            self.pause_on_battery,
            self.autostart,
            self.donate_level,
            toml_string(&self.lock),
        )
    }

    /// Validate, then save atomically (.tmp + rename). Effect: writes a file.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        // Validate first: a broken config must never get written.
        self.validate()?;
        // Write .tmp then rename: a crash midway does not corrupt the old config.
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, self.to_toml())
            .map_err(|e| ConfigError(format!("failed to write {}: {e}", tmp.display())))?;
        std::fs::rename(&tmp, path)
            .map_err(|e| ConfigError(format!("failed to save {}: {e}", path.display())))
    }

    /// Embedded contents of `config.example.toml` for `config-example`.
    pub fn example() -> &'static str {
        // Embedded at compile time: the example is always available even if the separate file is gone.
        include_str!("../config.example.toml")
    }
}

/// Pool is only the two locked HashVault endpoints. A hand-edited config
/// pointing at another pool is rejected before the engine runs.
pub fn validate_pools(config: &Config) -> Result<(), String> {
    // Primary+backup are both locked; failover is not a foreign-pool loophole.
    for pool in [&config.pool, &config.pool_backup] {
        if pool != DEFAULT_POOL && pool != DEFAULT_POOL_BACKUP {
            return Err(format!("pool not allowed: {pool}"));
        }
    }
    // HashVault requires TLS; plaintext is rejected even with the right endpoint.
    if !config.tls {
        return Err("tls must be true for the HashVault pool".to_owned());
    }
    Ok(())
}

/// Optional TLS fingerprint: exactly 64 hex (SHA-256). Empty = no pinning.
pub fn validate_fingerprint(value: &str) -> Result<Option<String>, String> {
    let value = value.trim();
    // Empty is valid: pinning is optional, built-in certificate validation still runs.
    if value.is_empty() {
        return Ok(None);
    }
    // Exactly SHA-256 hex; normalized to lowercase for consistent comparison.
    if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(Some(value.to_ascii_lowercase()))
    } else {
        Err("tls_fingerprint must be 64 hex SHA-256 characters".to_owned())
    }
}

fn toml_string(value: &str) -> String {
    // Escape backslashes first, then quotes, or the escape output gets escaped too.
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn strip_comment(line: &str) -> &str {
    // Track string context: '#' inside quotes is not the start of a comment.
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        // An unescaped quote opens/closes a string; '#' outside a string cuts the line.
        match ch {
            '"' if !escaped => in_string = !in_string,
            '#' if !in_string => return &line[..index],
            _ => {}
        }
        // A double backslash is not an escape: the state lives for one character only.
        escaped = ch == '\\' && !escaped;
    }
    line
}

fn parse_string(value: &str, line: usize) -> Result<String, ConfigError> {
    // Double quotes required; unescape the quotes/backslashes from to_toml.
    let inner = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .ok_or_else(|| ConfigError(format!("line {}: value must be a string", line + 1)))?;
    Ok(inner.replace("\\\"", "\"").replace("\\\\", "\\"))
}

fn parse_bool(value: &str, line: usize) -> Result<bool, ConfigError> {
    // Only lowercase TOML true/false; 1/yes are rejected to avoid ambiguity.
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ConfigError(format!(
            "line {}: value must be true or false",
            line + 1
        ))),
    }
}

fn parse_number<T>(value: &str, line: usize) -> Result<T, ConfigError>
where
    T: std::str::FromStr,
{
    // Generic over FromStr: u32/u8 both get a uniform error message.
    value
        .parse()
        .map_err(|_| ConfigError(format!("line {}: value must be a number", line + 1)))
}

fn valid_wallet(wallet: &str) -> bool {
    // XMR address length + base58 alphabet (without look-alike 0/O/I/l).
    matches!(wallet.len(), 95 | 106)
        && wallet
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() && !matches!(b, b'0' | b'O' | b'I' | b'l'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wallet() -> String {
        // Shape-valid dummy wallet for tests, not a real address.
        "4".repeat(95)
    }

    #[test]
    fn defaults_are_hashvault_balanced_idle() {
        // Lock in the default promise: HashVault, balanced, idle, autostart on.
        let config = Config::default();
        assert_eq!(config.pool, DEFAULT_POOL);
        assert_eq!(config.pool_backup, DEFAULT_POOL_BACKUP);
        assert_eq!(config.profile, Profile::Balanced);
        assert_eq!(config.mode, Mode::Idle);
        assert!(config.pause_on_battery);
        assert!(config.autostart);
    }

    #[test]
    fn parses_example_shape() {
        // Real example shape: a trailing line comment must be discarded too.
        let input = format!(
            "wallet = \"{}\"\nworker = \"laptop-1\" # comment\nprofile = \"eco\"\n",
            wallet()
        );
        let config = Config::parse(&input).unwrap();
        assert_eq!(config.worker, "laptop-1");
        assert_eq!(config.profile, Profile::Eco);
    }

    #[test]
    fn toml_round_trip() {
        // A quoted worker proves to_toml<->parse escaping is symmetric.
        let config = Config {
            wallet: wallet(),
            worker: "laptop \"1\"".to_owned(),
            profile: Profile::Eco,
            mode: Mode::Always,
            autostart: true,
            ..Config::default()
        };
        assert_eq!(Config::parse(&config.to_toml()).unwrap(), config);
    }

    #[test]
    fn lock_round_trip_and_bad_format_rejected() {
        // The lock hash round-trips; a broken format is rejected by validation.
        let mut config = Config {
            wallet: wallet(),
            ..Config::default()
        };
        config.lock = crate::lock::hash_password("secret-123", "0123456789abcdef0123456789abcdef");
        assert_eq!(Config::parse(&config.to_toml()).unwrap(), config);
        config.lock = "plaintext".to_owned();
        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_unknown_keys() {
        // A foreign key must error, not be silently ignored.
        let input = format!("wallet = \"{}\"\nunknown = true\n", wallet());
        assert!(Config::parse(&input).is_err());
    }
}
