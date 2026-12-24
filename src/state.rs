//! State persisten keinginan user (desired state) antar restart.
//! Tanggung jawab: nilai running/paused/stopped, parse/serialize
//! murni, baca/tulis atomik file `tenax.state` samping config.
//! Bukan: policy mining (runner) atau autostart OS (release).
//! Dependensi: std saja (modul daun).
//! Titik ekstensi: nilai baru = varian + parse/as_str + test di sini,
//! lalu transisi pemicunya di tray_glue.

use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Keinginan user terakhir; inilah yang dipulihkan setelah reboot,
/// crash, atau shutdown Windows tanpa Exit sengaja.
pub enum Desired {
    /// Mining jalan (tunduk idle/baterai): shutdown/crash = lanjut.
    Running,
    /// Pause manual: tetap jeda setelah reboot sampai Resume/Start.
    Paused,
    /// Exit sengaja (lewat kunci): tetap berhenti sampai Start manual.
    Stopped,
}

impl Desired {
    /// Nama stabil di file state; jangan ganti tanpa migrasi parse.
    pub fn as_str(self) -> &'static str {
        // Satu baris `desired=<nama>`; manusia bisa membaca/memperbaiki.
        match self {
            Desired::Running => "running",
            Desired::Paused => "paused",
            Desired::Stopped => "stopped",
        }
    }

    /// Parse isi file state. Rusak/tak dikenal = Running: persisten
    /// adalah default produk, file rusak tak boleh mematikan mining.
    pub fn parse(text: &str) -> Self {
        // Cari baris desired=; baris lain diabaikan (toleran versi depan).
        for line in text.lines() {
            if let Some(value) = line.trim().strip_prefix("desired=") {
                return match value.trim() {
                    "paused" => Desired::Paused,
                    "stopped" => Desired::Stopped,
                    // running dan nilai asing sama-sama kembali mining.
                    _ => Desired::Running,
                };
            }
        }
        // File kosong/tanpa kunci: anggap instalasi baru, mining jalan.
        Desired::Running
    }

    /// Awal jalan: hanya Running yang boleh mining sendiri.
    pub fn user_paused(self) -> bool {
        // Paused/Stopped sama-sama menahan tick sampai Start/Resume.
        self != Desired::Running
    }
}

/// Baca desired dari folder aplikasi; file belum ada = Running.
pub fn load(base: &Path) -> Desired {
    // Gagal baca bukan error fatal: default persisten Running.
    std::fs::read_to_string(base.join("tenax.state"))
        .map(|text| Desired::parse(&text))
        .unwrap_or(Desired::Running)
}

/// Tulis desired atomik (tmp + rename): mati listrik di tengah tulis
/// tak meninggalkan file setengah yang salah dibaca sebagai Stopped.
pub fn save(base: &Path, desired: Desired) -> Result<(), String> {
    // Tulis ke file sementara di folder yang sama agar rename atomik.
    let tmp = base.join("tenax.state.tmp");
    std::fs::write(&tmp, format!("desired={}\n", desired.as_str()))
        .map_err(|e| format!("gagal menulis state: {e}"))?;
    // Rename menimpa file lama sekaligus; tak ada jendela file kosong.
    std::fs::rename(&tmp, base.join("tenax.state"))
        .map_err(|e| format!("gagal menyimpan state: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // Round-trip tiga nilai + toleransi file rusak/kosong/asing.
    fn parse_round_trip_and_tolerant() {
        for desired in [Desired::Running, Desired::Paused, Desired::Stopped] {
            let text = format!("desired={}\n", desired.as_str());
            assert_eq!(Desired::parse(&text), desired);
        }
        assert_eq!(Desired::parse(""), Desired::Running);
        assert_eq!(Desired::parse("desired=aneh\n"), Desired::Running);
        assert_eq!(Desired::parse("komentar\n"), Desired::Running);
    }

    #[test]
    // Hanya Running mining sendiri setelah reboot.
    fn only_running_resumes_mining() {
        assert!(!Desired::Running.user_paused());
        assert!(Desired::Paused.user_paused());
        assert!(Desired::Stopped.user_paused());
    }
}
