//! Logika form wizard setup, bebas Win32 agar ter-test di CI mana pun.
//! Tanggung jawab: default form, gabung isian ke Config, teks peringatan.
//! Bukan: menggambar jendela (window) atau menyimpan file (config::save).
//! Dependensi: `config`, `lock` (hash password form).
//! Titik ekstensi: field form baru = struct + from_config/apply + test.

use crate::config::{Config, Mode, Profile, DEFAULT_POOL};
use crate::lock;

/// Peringatan wallet publik saja, tampil di wizard.
pub const WALLET_HINT: &str =
    "Alamat XMR publik saja. Jangan pernah masukkan seed atau private key.";
/// Peringatan threshold payout HashVault.
pub const PAYOUT_WARNING: &str = "HashVault: payout default 0,11 XMR. Turunkan threshold di dashboard HashVault (minimum 0,001 XMR) bila hashrate kecil.";
/// Catatan donasi XMRig 1% bawaan.
pub const DONATE_NOTE: &str = "Donasi XMRig 1% aktif secara bawaan.";
/// Peringatan kunci password: lupa berarti hapus config.toml.
pub const LOCK_HINT: &str = "Kunci cegah Pause/Exit sembarang. Lupa password = hapus config.toml.";

#[derive(Clone, Debug, Eq, PartialEq)]
/// Isian form wizard; terpisah dari Config agar bisa batal bersih.
pub struct WizardForm {
    pub wallet: String,
    pub pool: String,
    pub profile: Profile,
    pub mode: Mode,
    pub autostart: bool,
    // Password plaintext hanya di form; apply menyimpannya sebagai hash.
    pub password: String,
}

impl Default for WizardForm {
    fn default() -> Self {
        // Form awal aman: wallet kosong wajib isi, pool/balanced/idle terkunci.
        Self {
            wallet: String::new(),
            pool: DEFAULT_POOL.to_owned(),
            profile: Profile::Balanced,
            mode: Mode::Idle,
            // Default persisten: centang awal nyala, user bisa matikan.
            autostart: true,
            // Kosong: wajib diisi saat setup pertama (apply menolak).
            password: String::new(),
        }
    }
}

impl WizardForm {
    /// Form awal dari config yang ada/default.
    pub fn from_config(config: &Config) -> Self {
        // Hanya field form disalin; sisa config tak ikut berubah saat batal.
        Self {
            wallet: config.wallet.clone(),
            pool: config.pool.clone(),
            profile: config.profile,
            mode: config.mode,
            autostart: config.autostart,
            // Hash lama tak bisa ditampilkan; kosong = pertahankan kunci.
            password: String::new(),
        }
    }

    /// Gabungkan isian wizard ke config dasar, field lain tidak disentuh.
    /// Gabung form ke base lalu validasi; field lain tak disentuh.
    /// Salt acak dari pemanggil (RNG OS); wizard tak mengimpor runner.
    pub fn apply(&self, base: &Config, salt_hex: &str) -> Result<Config, String> {
        // Clone base: field di luar wizard (worker, backup, idle) dipertahankan.
        let mut config = base.clone();
        // Trim hasil paste: spasi tepi wallet/pool bukan bagian nilai.
        config.wallet = self.wallet.trim().to_owned();
        config.pool = self.pool.trim().to_owned();
        config.profile = self.profile;
        config.mode = self.mode;
        config.autostart = self.autostart;
        // Kunci: setup pertama wajib password min 6; edit boleh kosong
        // untuk mempertahankan hash lama, terisi berarti ganti kunci.
        if self.password.is_empty() {
            if base.lock.is_empty() {
                return Err("password kunci wajib diisi (min 6 karakter)".to_owned());
            }
        } else if self.password.chars().count() < 6 {
            return Err("password kunci min 6 karakter".to_owned());
        } else {
            // Hanya salt:hash yang masuk config, plaintext dibuang.
            config.lock = lock::hash_password(&self.password, salt_hex);
        }
        // Gerbang validasi penuh sebelum simpan; error jadi teks siap tampil.
        config.validate().map_err(|e| e.to_string())?;
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_form() -> WizardForm {
        // Form valid minimal: cukup ganti wallet dari default.
        WizardForm {
            wallet: "4".repeat(95),
            password: "rahasia-123".to_owned(),
            ..WizardForm::default()
        }
    }

    #[test]
    fn defaults_match_design() {
        // Kunci default form sesuai desain agar tak bergeser diam-diam.
        let form = WizardForm::default();
        assert_eq!(form.pool, DEFAULT_POOL);
        assert_eq!(form.profile, Profile::Balanced);
        assert_eq!(form.mode, Mode::Idle);
        assert!(form.autostart);
        assert!(form.wallet.is_empty());
    }

    #[test]
    fn apply_keeps_other_config_fields() {
        // Apply tak boleh menginjak field config yang tak ada di form.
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
        // Spasi paste diterima setelah trim; seed phrase wajib ditolak.
        let mut form = valid_form();
        form.wallet = format!("  {}  ", form.wallet);
        assert!(form
            .apply(&Config::default(), "0123456789abcdef0123456789abcdef")
            .is_ok());
        form.wallet = "seed phrase bukan wallet".to_owned();
        let err = form
            .apply(&Config::default(), "0123456789abcdef0123456789abcdef")
            .unwrap_err();
        assert!(err.contains("wallet"), "{err}");
    }
}
