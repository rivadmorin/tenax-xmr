//! Konfigurasi Tenax: tipe, default, parser `config.toml`, validasi.
//! Tanggung jawab: satu sumber kebenaran setting user + allowlist pool
//! HashVault + fingerprint TLS. Parser subset TOML `kunci = nilai` saja.
//! Bukan: menjalankan engine, UI, atau menulis config XMRig (engine).
//! Dependensi: std + `lock` (validasi format kunci; lock modul daun).
//! Titik ekstensi: field baru = tambah field + kunci parser + `to_toml`
//! + validasi + contoh di `config.example.toml` + test round-trip.

use crate::lock;
use std::fmt;
use std::path::Path;

/// Pool HashVault utama terkunci (TLS 443).
pub const DEFAULT_POOL: &str = "pool.hashvault.pro:443";
/// Pool HashVault cadangan terkunci (failover resmi .sh).
pub const DEFAULT_POOL_BACKUP: &str = "pool.hashvault.sh:443";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Profil CPU: target thread Hemat/Seimbang/Maksimal.
pub enum Profile {
    Eco,
    Balanced,
    Max,
}

impl Profile {
    /// Hint persen thread untuk XMRig (25/50/100), bukan janji CPU.
    pub fn max_threads_hint(self) -> u8 {
        // Persen thread kasar per profil; XMRig yang putuskan jumlah nyata.
        match self {
            Self::Eco => 25,
            Self::Balanced => 50,
            Self::Max => 100,
        }
    }

    /// Nama stabil untuk config.toml/UI; jangan ubah tanpa migrasi.
    pub fn as_str(self) -> &'static str {
        // Nama config stabil; ubah di sini berarti migrasi file user lama.
        match self {
            Self::Eco => "eco",
            Self::Balanced => "balanced",
            Self::Max => "max",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Mode mining: selalu, atau hanya saat user idle.
pub enum Mode {
    Always,
    Idle,
}

impl Mode {
    /// Nama stabil untuk config.toml/UI; jangan ubah tanpa migrasi.
    pub fn as_str(self) -> &'static str {
        // Nama config stabil; ubah di sini berarti migrasi file user lama.
        match self {
            Self::Always => "always",
            Self::Idle => "idle",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Seluruh setting user. Default aman: idle, pause baterai,
/// autostart nyala (persisten), pool HashVault. Wallet publik saja.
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
    // Kunci password format salt:hash; kosong = belum dipasang.
    pub lock: String,
}

impl Default for Config {
    fn default() -> Self {
        // Wallet kosong sengaja: wizard wajib isi, default lain aman (idle+baterai).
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
            // Default persisten: jalan lagi setelah login; wizard bisa matikan.
            autostart: true,
            donate_level: 1,
            // Kosong sampai wizard pasang password; config lama tetap jalan.
            lock: String::new(),
        }
    }
}

#[derive(Debug)]
/// Error parse/validasi/simpan config; pesan siap tampil ke user.
pub struct ConfigError(String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Parse subset TOML lalu validasi. Kunci tak dikenal ditolak.
    pub fn parse(input: &str) -> Result<Self, ConfigError> {
        // Mulai dari default: kunci yang tak ditulis user tetap nilai aman.
        let mut config = Self::default();

        // Per baris agar error bisa tunjuk nomor baris persis.
        for (index, raw_line) in input.lines().enumerate() {
            let line = strip_comment(raw_line).trim();
            // Baris kosong/komentar murni dilewati, bukan error.
            if line.is_empty() {
                continue;
            }
            // Subset TOML: hanya bentuk kunci = nilai, tanpa tabel/array.
            let (key, value) = line.split_once('=').ok_or_else(|| {
                ConfigError(format!("baris {}: format harus kunci = nilai", index + 1))
            })?;
            let key = key.trim();
            let value = value.trim();

            // Dispatch per kunci ke parser bertipe; tipe salah gagal di baris itu.
            match key {
                "wallet" => config.wallet = parse_string(value, index)?,
                "worker" => config.worker = parse_string(value, index)?,
                "pool" => config.pool = parse_string(value, index)?,
                "pool_backup" => config.pool_backup = parse_string(value, index)?,
                "tls" => config.tls = parse_bool(value, index)?,
                "tls_fingerprint" => config.tls_fingerprint = parse_string(value, index)?,
                "profile" => {
                    // Profil tak dikenal ditolak, jangan diam-diam jadi balanced.
                    config.profile = match parse_string(value, index)?.as_str() {
                        "eco" => Profile::Eco,
                        "balanced" => Profile::Balanced,
                        "max" => Profile::Max,
                        other => {
                            return Err(ConfigError(format!(
                                "baris {}: profile tidak dikenal: {other}",
                                index + 1
                            )))
                        }
                    }
                }
                "mode" => {
                    // Mode tak dikenal ditolak, jangan diam-diam jadi idle.
                    config.mode = match parse_string(value, index)?.as_str() {
                        "always" => Mode::Always,
                        "idle" => Mode::Idle,
                        other => {
                            return Err(ConfigError(format!(
                                "baris {}: mode tidak dikenal: {other}",
                                index + 1
                            )))
                        }
                    }
                }
                "idle_seconds" => config.idle_seconds = parse_number(value, index)?,
                "pause_on_battery" => config.pause_on_battery = parse_bool(value, index)?,
                "autostart" => config.autostart = parse_bool(value, index)?,
                "donate_level" => config.donate_level = parse_number(value, index)?,
                // Hanya hash salt:hash; plaintext tak pernah masuk config.
                "lock" => config.lock = parse_string(value, index)?,
                // Fail-closed: kunci asing = typo/versi lain, tolak agar tak terabaikan.
                other => {
                    return Err(ConfigError(format!(
                        "baris {}: kunci tidak dikenal: {other}",
                        index + 1
                    )))
                }
            }
        }

        // Parse sintaks saja belum cukup; cek semantik penuh sebelum dipakai.
        config.validate()?;
        Ok(config)
    }

    /// Validasi penuh: wallet, worker, pool allowlist, TLS, fingerprint.
    pub fn validate(&self) -> Result<(), ConfigError> {
        // Wallet dicek pertama: salah wallet = hasil mining ke orang lain.
        if !valid_wallet(&self.wallet) {
            return Err(ConfigError(
                "wallet harus alamat XMR publik 95 atau 106 karakter".to_owned(),
            ));
        }
        // Worker jadi label di pool; batasi agar tak kosong/berlebihan.
        if self.worker.trim().is_empty() || self.worker.len() > 64 {
            return Err(ConfigError("worker harus 1-64 karakter".to_owned()));
        }
        // Pool kosong dicek cepat; allowlist persisnya di validate_pools.
        if self.pool.trim().is_empty() {
            return Err(ConfigError("pool tidak boleh kosong".to_owned()));
        }
        // Nol detik bikin pause-on-active tak bermakna; wajib positif.
        if self.idle_seconds == 0 {
            return Err(ConfigError("idle_seconds harus lebih dari 0".to_owned()));
        }
        // Donate persen: di atas 100 tak masuk akal bagi XMRig.
        if self.donate_level > 100 {
            return Err(ConfigError("donate_level harus 0-100".to_owned()));
        }
        // Cek keamanan (fingerprint+pool) didelegasikan, error dibungkus satu tipe.
        validate_fingerprint(&self.tls_fingerprint).map_err(ConfigError)?;
        validate_pools(self).map_err(ConfigError)?;
        // Lock kosong sah (config lama); terisi wajib format salt:hash.
        if !self.lock.is_empty() && !lock::valid_format(&self.lock) {
            return Err(ConfigError(
                "lock harus format salt:hash dari wizard".to_owned(),
            ));
        }
        Ok(())
    }

    /// Serialisasi balik ke format yang `parse` terima (round-trip).
    pub fn to_toml(&self) -> String {
        // Urutan field tetap: diff config enak dibaca, string di-escape.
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

    /// Validasi lalu simpan atomik (.tmp + rename). Efek: tulis file.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        // Validasi dulu: config rusak jangan pernah sampai tertulis.
        self.validate()?;
        // Tulis .tmp lalu rename: crash di tengah tak merusak config lama.
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, self.to_toml())
            .map_err(|e| ConfigError(format!("gagal menulis {}: {e}", tmp.display())))?;
        std::fs::rename(&tmp, path)
            .map_err(|e| ConfigError(format!("gagal menyimpan {}: {e}", path.display())))
    }

    /// Isi `config.example.toml` ter-embed untuk `config-example`.
    pub fn example() -> &'static str {
        // Embed saat compile: contoh selalu tersedia walau file terpisah hilang.
        include_str!("../config.example.toml")
    }
}

/// Pool hanya dua endpoint HashVault terkunci. Config edit tangan yang
/// menunjuk pool lain ditolak sebelum engine jalan.
pub fn validate_pools(config: &Config) -> Result<(), String> {
    // Utama+cadangan sama-sama terkunci; failover bukan celah pool asing.
    for pool in [&config.pool, &config.pool_backup] {
        if pool != DEFAULT_POOL && pool != DEFAULT_POOL_BACKUP {
            return Err(format!("pool tidak diizinkan: {pool}"));
        }
    }
    // HashVault wajib TLS; plaintext ditolak walau endpoint benar.
    if !config.tls {
        return Err("tls harus true untuk pool HashVault".to_owned());
    }
    Ok(())
}

/// Fingerprint TLS opsional: tepat 64 hex (SHA-256). Kosong = tanpa pinning.
pub fn validate_fingerprint(value: &str) -> Result<Option<String>, String> {
    let value = value.trim();
    // Kosong sah: pinning opsional, validasi sertifikat bawaan tetap jalan.
    if value.is_empty() {
        return Ok(None);
    }
    // Tepat SHA-256 hex; dinormalisasi lowercase agar banding konsisten.
    if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(Some(value.to_ascii_lowercase()))
    } else {
        Err("tls_fingerprint harus 64 karakter hex SHA-256".to_owned())
    }
}

fn toml_string(value: &str) -> String {
    // Escape backslash dulu baru kutip, kalau tidak hasil escape ikut ter-escape.
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn strip_comment(line: &str) -> &str {
    // Lacak konteks string: '#' di dalam kutip bukan awal komentar.
    let mut in_string = false;
    let mut escaped = false;
    for (index, ch) in line.char_indices() {
        // Kutip tak ter-escape buka/tutup string; '#' di luar string potong baris.
        match ch {
            '"' if !escaped => in_string = !in_string,
            '#' if !in_string => return &line[..index],
            _ => {}
        }
        // Backslash ganda bukan escape: status hanya hidup satu karakter.
        escaped = ch == '\\' && !escaped;
    }
    line
}

fn parse_string(value: &str, line: usize) -> Result<String, ConfigError> {
    // Wajib berkutip ganda; unescape kutip/backslash hasil to_toml.
    let inner = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .ok_or_else(|| ConfigError(format!("baris {}: nilai harus string", line + 1)))?;
    Ok(inner.replace("\\\"", "\"").replace("\\\\", "\\"))
}

fn parse_bool(value: &str, line: usize) -> Result<bool, ConfigError> {
    // Hanya true/false huruf kecil TOML; 1/yes ditolak agar tak ambigu.
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ConfigError(format!(
            "baris {}: nilai harus true atau false",
            line + 1
        ))),
    }
}

fn parse_number<T>(value: &str, line: usize) -> Result<T, ConfigError>
where
    T: std::str::FromStr,
{
    // Generik atas FromStr: u32/u8 sama-sama dapat pesan error seragam.
    value
        .parse()
        .map_err(|_| ConfigError(format!("baris {}: nilai harus angka", line + 1)))
}

fn valid_wallet(wallet: &str) -> bool {
    // Panjang alamat XMR + alfabet base58 (tanpa 0/O/I/l yang mirip).
    matches!(wallet.len(), 95 | 106)
        && wallet
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() && !matches!(b, b'0' | b'O' | b'I' | b'l'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wallet() -> String {
        // Wallet dummy bentuk-valid untuk test, bukan alamat sungguhan.
        "4".repeat(95)
    }

    #[test]
    fn defaults_are_hashvault_balanced_idle() {
        // Kunci janji default: HashVault, balanced, idle, autostart nyala.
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
        // Bentuk contoh nyata: komentar ekor baris harus ikut terbuang.
        let input = format!(
            "wallet = \"{}\"\nworker = \"laptop-1\" # komentar\nprofile = \"eco\"\n",
            wallet()
        );
        let config = Config::parse(&input).unwrap();
        assert_eq!(config.worker, "laptop-1");
        assert_eq!(config.profile, Profile::Eco);
    }

    #[test]
    fn toml_round_trip() {
        // Worker berkutip membuktikan escape to_toml<->parse simetris.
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
        // Lock hash ikut round-trip; format rusak ditolak validasi.
        let mut config = Config {
            wallet: wallet(),
            ..Config::default()
        };
        config.lock = crate::lock::hash_password("rahasia-123", "0123456789abcdef0123456789abcdef");
        assert_eq!(Config::parse(&config.to_toml()).unwrap(), config);
        config.lock = "plaintext".to_owned();
        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_unknown_keys() {
        // Kunci asing wajib error, bukan diabaikan diam-diam.
        let input = format!("wallet = \"{}\"\nunknown = true\n", wallet());
        assert!(Config::parse(&input).is_err());
    }
}
