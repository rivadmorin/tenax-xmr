//! Setup wizard form logic, Win32-free so it tests in any CI.
//! Responsibility: form defaults, merge entries into Config, warning text.
//! Not: drawing the window (window) or saving files (config::save).
//! Dependencies: `config`, `lock` (form password hash).
//! Extension point: new form field = struct + from_config/apply + test.

use crate::config::{Config, Mode, Profile, DEFAULT_POOL};
use crate::lock;

/// Public-wallet-only warning, shown in the wizard.
pub const WALLET_HINT: &str =
    "Public XMR address only. Never enter a seed or private key.";
/// HashVault payout threshold warning.
pub const PAYOUT_WARNING: &str = "HashVault: default payout 0.11 XMR. Lower the threshold in the HashVault dashboard (minimum 0.001 XMR) if hashrate is low.";
/// Note on the built-in 1% XMRig donation.
pub const DONATE_NOTE: &str = "XMRig 1% donation is on by default.";
/// Password lock warning: forgetting it means deleting config.toml.
pub const LOCK_HINT: &str = "Lock prevents casual Pause/Exit. Forgotten password = delete config.toml.";

#[derive(Clone, Debug, Eq, PartialEq)]
/// Wizard form entries; separate from Config so cancel is clean.
pub struct WizardForm {
    pub wallet: String,
    pub pool: String,
    pub profile: Profile,
    pub mode: Mode,
    pub autostart: bool,
    // Plaintext password only in the form; apply stores it as a hash.
    pub password: String,
}

impl Default for WizardForm {
    fn default() -> Self {
        // Safe initial form: empty wallet must be filled, pool/balanced/idle preset.
        Self {
            wallet: String::new(),
            pool: DEFAULT_POOL.to_owned(),
            profile: Profile::Balanced,
            mode: Mode::Idle,
            // Persistent default: initially checked, user can turn it off.
            autostart: true,
            // Empty: must be filled on first setup (apply rejects it).
            password: String::new(),
        }
    }
}

impl WizardForm {
    /// Initial form from the existing/default config.
    pub fn from_config(config: &Config) -> Self {
        // Only form fields are copied; the rest of config does not change on cancel.
        Self {
            wallet: config.wallet.clone(),
            pool: config.pool.clone(),
            profile: config.profile,
            mode: config.mode,
            autostart: config.autostart,
            // Old hash cannot be shown; empty = keep the existing lock.
            password: String::new(),
        }
    }

    /// Merge wizard entries into the base config, other fields untouched.
    /// Merge form into base then validate; other fields untouched.
    /// Random salt from the caller (OS RNG); wizard does not import runner.
    pub fn apply(&self, base: &Config, salt_hex: &str) -> Result<Config, String> {
        // Clone base: fields outside the wizard (worker, backup, idle) are preserved.
        let mut config = base.clone();
        // Trim pasted input: edge spaces in wallet/pool are not part of the value.
        config.wallet = self.wallet.trim().to_owned();
        config.pool = self.pool.trim().to_owned();
        config.profile = self.profile;
        config.mode = self.mode;
        config.autostart = self.autostart;
        // Lock: first setup requires a password of min 6; editing may leave it empty
        // to keep the old hash; filled means change the lock.
        if self.password.is_empty() {
            if base.lock.is_empty() {
                return Err("lock password is required (min 6 characters)".to_owned());
            }
        } else if self.password.chars().count() < 6 {
            return Err("lock password min 6 characters".to_owned());
        } else {
            // Only salt:hash goes into config; plaintext is discarded.
            config.lock = lock::hash_password(&self.password, salt_hex);
        }
        // Full validation gate before saving; error becomes display-ready text.
        config.validate().map_err(|e| e.to_string())?;
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_form() -> WizardForm {
        // Minimal valid form: just replace the wallet from the default.
        WizardForm {
            wallet: "4".repeat(95),
            password: "secret-123".to_owned(),
            ..WizardForm::default()
        }
    }

    #[test]
    fn defaults_match_design() {
        // Pin form defaults to the design so they do not shift silently.
        let form = WizardForm::default();
        assert_eq!(form.pool, DEFAULT_POOL);
        assert_eq!(form.profile, Profile::Balanced);
        assert_eq!(form.mode, Mode::Idle);
        assert!(form.autostart);
        assert!(form.wallet.is_empty());
    }

    #[test]
    fn apply_keeps_other_config_fields() {
        // Apply must not clobber config fields that are not in the form.
        let base = Config::default();
        let config = valid_form()
            .apply(&base, "0123456789abcdef0123456789abcdef")
            .unwrap();
        assert_eq!(config.worker, base.worker);
        assert_eq!(config.pool_backup, base.pool_backup);
        assert_eq!(config.idle_seconds, base.idle_seconds);
        assert!(config.pause_on_battery);
    }

    #[test]
    fn apply_trims_and_rejects_bad_wallet() {
        // Pasted spaces accepted after trim; a seed phrase must be rejected.
        let mut form = valid_form();
        form.wallet = format!("  {}  ", form.wallet);
        assert!(form
            .apply(&Config::default(), "0123456789abcdef0123456789abcdef")
            .is_ok());
        form.wallet = "seed phrase not a wallet".to_owned();
        let err = form
            .apply(&Config::default(), "0123456789abcdef0123456789abcdef")
            .unwrap_err();
        assert!(err.contains("wallet"), "{err}");
    }
}
