//! Titik masuk CLI Tenax: routing perintah saja.
//! Tanggung jawab: daftar modul, folder dasar (folder exe), dispatch
//! `tray`/`doctor`/`config-example`/`autostart-*`/`update`/`uninstall`.
//! Bukan: logika mining/UI; semua di modul masing-masing.
//! Dependensi: semua modul (satu-satunya yang boleh tahu semuanya).
//! Titik ekstensi: perintah baru = cabang match + fungsi di modul pemilik
//! + baris help + README. Modul baru = `mod` di sini + header `//!`.

mod config;
mod doctor;
mod doctor_security;
mod engine;
mod health;
mod lock;
mod platform;
mod release;
mod runner;
mod state;
mod tray_glue;
// winutil hanya FFI Windows; modul lain portabel untuk test/CI.
mod window;
#[cfg(windows)]
mod winutil;
mod wizard;

use std::path::PathBuf;
use std::process::ExitCode;

// Folder exe = folder config/engine; fallback folder kerja.
fn base_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Peluncuran terjadwal tidak boleh melawan Exit sah/autostart mati.
/// Manual selalu boleh membuka tray untuk Start lagi. Murni, ter-test.
fn scheduled_should_exit(scheduled: bool, autostart: bool, desired: state::Desired) -> bool {
    // Hanya mode terjadwal yang dibatasi; klik manual adalah niat user.
    scheduled && (!autostart || desired == state::Desired::Stopped)
}

// Jalur tray: setup pertama bila perlu, lalu tray.
fn run_tray(scheduled: bool) -> Result<(), String> {
    let base = base_dir();
    let config_path = base.join("config.toml");
    // Task berkala sebelum setup pertama tidak boleh memunculkan wizard.
    if scheduled && !config_path.exists() {
        return Ok(());
    }
    // Belum ada config: wizard dulu sebelum tray jalan.
    if !config_path.exists() {
        // Setup pertama: wizard native, simpan config, baru tray.
        let Some(config) = window::run_wizard(&config::Config::default())? else {
            return Ok(()); // dibatalkan user
        };
        // Simpan hasil wizard; gagal simpan = gagal jalan.
        config.save(&config_path).map_err(|e| e.to_string())?;
        // Autostart pilihan wizard dipasang sekali di setup pertama.
        if config.autostart {
            let _ = release::set_autostart(true);
        }
    }
    // Exit sah/autostart mati: trigger berkala keluar seketika,
    // tidak menghidupkan proses tray melawan keputusan user.
    if scheduled {
        // Config rusak: tray tetap dibuka agar restore backup di
        // App::new bisa jalan; hanya config terbaca yang boleh
        // memerintahkan trigger terjadwal keluar.
        if let Ok(text) = std::fs::read_to_string(&config_path) {
            if let Ok(config) = config::Config::parse(&text) {
                if scheduled_should_exit(true, config.autostart, state::load(&base)) {
                    return Ok(());
                }
            }
        }
    }
    // Config siap: serahkan ke tray.
    tray_glue::run()
}

// Gerbang kunci CLI untuk autostart-off/uninstall. Lock kosong atau
// config belum ada = izinkan; terisi wajib password stdin benar.
// Batas: echo stdin terlihat di terminal (ponytail, catat di README).
fn require_lock() -> bool {
    // Baca config; gagal parse/belum ada bukan urusan gerbang ini.
    let Ok(text) = std::fs::read_to_string(base_dir().join("config.toml")) else {
        return true;
    };
    let Ok(config) = config::Config::parse(&text) else {
        return true;
    };
    // Belum pasang kunci: izinkan, doctor yang memberi WARN.
    if config.lock.is_empty() {
        return true;
    }
    // Prompt satu baris; password tak dicetak ulang oleh Tenax.
    eprint!("Password kunci Tenax: ");
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    // Buang newline saja; spasi password user dipertahankan.
    let password = line.trim_end_matches(['\r', '\n']);
    if lock::verify(&config.lock, password) {
        true
    } else {
        eprintln!("password salah, aksi ditolak");
        false
    }
}

fn main() -> ExitCode {
    // Argumen pertama perintah; --scheduled hanya penanda task Tenax.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scheduled = args.iter().any(|arg| arg == "--scheduled");
    let command = args.into_iter().find(|arg| arg != "--scheduled");
    // Routing perintah saja; logika ada di modul pemilik masing-masing.
    match command.as_deref() {
        // Tanpa argumen = tray: klik ganda exe langsung jalan.
        None | Some("tray") => match run_tray(scheduled) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        // Doctor: laporan umum lalu laporan keamanan, satu keluaran.
        Some("doctor") => {
            print!("{}", doctor::report());
            print!("{}", doctor_security::report(&base_dir()));
            ExitCode::SUCCESS
        }
        // Contoh config ke stdout agar bisa di-pipe ke file.
        Some("config-example") => {
            print!("{}", config::Config::example());
            ExitCode::SUCCESS
        }
        // Perintah rilis diteruskan apa adanya ke release.
        Some("autostart-on") => release::autostart(true),
        // Matikan autostart/uninstall wajib kunci bila terpasang.
        Some("autostart-off") => {
            if require_lock() {
                release::autostart(false)
            } else {
                ExitCode::FAILURE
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
        // Help ringkas: daftar perintah saja.
        Some("help" | "--help" | "-h") => {
            println!(
                "Tenax — miner XMR Windows tray\n\nPerintah:\n  tenax tray\n  tenax doctor\n  tenax config-example\n  tenax autostart-on\n  tenax autostart-off\n  tenax update\n  tenax uninstall"
            );
            ExitCode::SUCCESS
        }
        // Perintah tak dikenal: error + exit gagal, bukan diam.
        Some(other) => {
            eprintln!("perintah tidak dikenal: {other}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // Terjadwal hormati Exit/autostart mati; manual selalu boleh.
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
