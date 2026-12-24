//! Kesehatan dan pemulihan lokal Paket C tahap Paket A.
//! Tanggung jawab: heartbeat, watchdog murni, backup checksum,
//! health log berputar. Bukan: policy mining, UI, jaringan, rahasia.
//! Dependensi: `lock` untuk SHA-256, std untuk file/waktu.
//! Titik ekstensi: metrik heartbeat baru tetap tanpa wallet/token.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Batas health log sebelum diputar ke `health.log.1`.
pub const MAX_LOG_BYTES: u64 = 1024 * 1024;
/// Sampel status buruk beruntun sebelum engine dianggap macet.
/// Status diambil tiap 10 detik, jadi 30 sampel = 5 menit.
pub const WATCHDOG_BAD_SAMPLES: u32 = 30;

/// Waktu epoch detik; jam sistem rusak dibaca nol, bukan panik.
pub fn epoch_secs() -> u64 {
    // Durasi sebelum epoch hanya terjadi bila jam sistem sangat salah.
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// SHA-256 hex untuk checksum backup/heartbeat.
pub fn checksum_hex(bytes: &[u8]) -> String {
    // Hex kecil tetap: format stabil antar versi Tenax.
    crate::lock::sha256(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Tulis file atomik tmp+rename+fsync agar crash tak meninggalkan
/// file setengah tertulis sebagai file utama.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    // Folder tujuan dibuat bila perlu, sama seperti config/engine.
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Nama tmp unik per proses agar dua penulis tak berebut file sama.
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    // Tulis penuh dan fsync sebelum rename menjadi titik commit.
    let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
    file.write_all(bytes).map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    drop(file);
    // Rename menimpa tujuan sekaligus di volume yang sama.
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn backup_path(path: &Path) -> PathBuf {
    // Akhiran .bak menempel pada nama penuh, mis. config.toml.bak.
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    PathBuf::from(name)
}

fn checksum_path(path: &Path) -> PathBuf {
    // Checksum backup terpisah agar backup rusak terdeteksi.
    let mut name = backup_path(path).into_os_string();
    name.push(".sha256");
    PathBuf::from(name)
}

/// Cadangkan file yang saat ini valid beserta checksum-nya.
pub fn backup_file(path: &Path) -> Result<(), String> {
    // Baca file utama apa adanya; validasi isi urusan pemanggil.
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    // Checksum ditulis sesudah backup agar tak menunjuk file lama.
    write_atomic(&backup_path(path), &bytes)?;
    write_atomic(&checksum_path(path), checksum_hex(&bytes).as_bytes())
}

/// Pulihkan file dari backup hanya bila file utama hilang/tidak valid
/// dan backup lolos checksum + validasi pemanggil.
pub fn restore_if_corrupt<F>(path: &Path, validate: F) -> Result<bool, String>
where
    F: Fn(&[u8]) -> bool,
{
    // File utama valid tidak pernah ditimpa backup lama.
    if let Ok(bytes) = fs::read(path) {
        if validate(&bytes) {
            return Ok(false);
        }
    }
    // Backup tanpa checksum cocok ditolak fail-closed.
    let backup = fs::read(backup_path(path)).map_err(|e| e.to_string())?;
    let expected = fs::read_to_string(checksum_path(path)).map_err(|e| e.to_string())?;
    if checksum_hex(&backup) != expected.trim() || !validate(&backup) {
        return Err("backup tidak valid".to_owned());
    }
    // Restore atomik: crash saat restore tak merusak file utama lagi.
    write_atomic(path, &backup)?;
    Ok(true)
}

/// Tambah satu kejadian health log; log diputar pada 1 MB.
/// Pemanggil wajib tidak memasukkan wallet/token/password/hash kunci.
pub fn append_log(base: &Path, event: &str) {
    // Folder logs dibuat best-effort; gagal log tak boleh menjatuhkan tray.
    let dir = base.join("logs");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("health.log");
    // Putar satu generasi saja: cukup diagnosis, disk tak bengkak.
    if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) >= MAX_LOG_BYTES {
        let _ = fs::rename(&path, dir.join("health.log.1"));
    }
    // Satu baris satu kejadian; newline dari error diratakan.
    let clean = event.replace(['\r', '\n'], " ");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{} {clean}", epoch_secs());
    }
}

/// Tulis heartbeat atomik tanpa rahasia untuk guardian/doctor.
pub fn write_heartbeat(
    base: &Path,
    desired: &str,
    state: &str,
    hashrate_hs: Option<f64>,
    restarts: u32,
) {
    // Hashrate kosong ditulis -1 agar parser sederhana dan stabil.
    let hashrate = hashrate_hs.unwrap_or(-1.0);
    let text = format!(
        "epoch={}\nversion={}\ndesired={desired}\nstate={state}\nhashrate_hs={hashrate:.2}\nrestarts={restarts}\n",
        epoch_secs(),
        env!("CARGO_PKG_VERSION")
    );
    // Gagal heartbeat dicatat caller lewat status; tray tetap jalan.
    let _ = write_atomic(&base.join("tenax.heartbeat"), text.as_bytes());
}

/// Umur heartbeat detik; None bila belum ada/rusak/jam melompat mundur.
pub fn heartbeat_age_secs(base: &Path) -> Option<u64> {
    // Baca teks kecil saja; format key=value toleran urutan.
    let text = fs::read_to_string(base.join("tenax.heartbeat")).ok()?;
    let epoch = text.lines().find_map(|line| {
        line.strip_prefix("epoch=")
            .and_then(|v| v.trim().parse::<u64>().ok())
    })?;
    // Jam mundur menghasilkan None, bukan umur raksasa palsu.
    epoch_secs().checked_sub(epoch)
}

/// Watchdog murni: hitung sampel status buruk beruntun.
#[derive(Clone, Copy, Debug, Default)]
pub struct Watchdog {
    /// Jumlah sampel buruk beruntun saat ini.
    pub bad_samples: u32,
}

impl Watchdog {
    /// Amati satu sampel; true berarti engine layak direstart.
    pub fn observe(&mut self, should_mine: bool, hashrate_hs: Option<f64>) -> bool {
        // Tidak seharusnya mining: bukan macet, reset hitungan.
        if !should_mine {
            self.bad_samples = 0;
            return false;
        }
        // Hashrate positif membuktikan engine hidup dan bekerja.
        if hashrate_hs.is_some_and(|h| h > 0.0) {
            self.bad_samples = 0;
            return false;
        }
        // API kosong/hashrate nol beruntun dihitung sampai ambang.
        self.bad_samples = self.bad_samples.saturating_add(1);
        if self.bad_samples >= WATCHDOG_BAD_SAMPLES {
            // Reset sesudah memicu agar restart berikut butuh bukti baru.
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
        // Folder unik per tes agar paralel tidak saling menimpa.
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
        // Backup valid memulihkan file rusak, bukan menimpa file valid.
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
        // Satu sampel buruk belum restart; ambang penuh baru restart.
        let mut watchdog = Watchdog::default();
        for _ in 1..WATCHDOG_BAD_SAMPLES {
            assert!(!watchdog.observe(true, None));
        }
        assert!(watchdog.observe(true, Some(0.0)));
        // Hashrate sehat dan pause sama-sama mereset hitungan.
        assert!(!watchdog.observe(true, Some(10.0)));
        assert_eq!(watchdog.bad_samples, 0);
        assert!(!watchdog.observe(false, None));
    }

    #[test]
    fn heartbeat_age_is_readable() {
        // Heartbeat baru berumur kecil dan tidak memuat rahasia.
        let base = temp_base("heartbeat");
        write_heartbeat(&base, "running", "Running", Some(123.0), 2);
        assert!(heartbeat_age_secs(&base).unwrap() <= 2);
        let text = fs::read_to_string(base.join("tenax.heartbeat")).unwrap();
        assert!(!text.contains("wallet"));
        assert!(!text.contains("token"));
        let _ = fs::remove_dir_all(base);
    }
}
