//! Laporan diagnostik dasar (`tenax doctor`): config, engine, platform.
//! Tanggung jawab: teks laporan baca-saja untuk manusia.
//! Bukan: cek keamanan (doctor_security) atau memperbaiki apa pun.
//! Dependensi: `config`, `engine`, `release`, `state` (tanpa rahasia).
//! Titik ekstensi: baris cek baru di `report`, tetap tanpa wallet/token.

use std::fs;
use std::path::PathBuf;

use crate::config::Config;
use crate::engine::xmrig_config_json;

/// Laporan teks baca-saja; tidak mencetak wallet/token.
pub fn report() -> String {
    // Basis folder exe (instalasi portabel); gagal deteksi jatuh ke cwd.
    let base = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    // Info CPU best-effort: gagal baca tampil tak diketahui, bukan error.
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get().to_string())
        .unwrap_or_else(|_| "tidak diketahui".to_owned());
    // Cek keberadaan saja; doctor tak menjalankan/memvalidasi binary.
    let engine = if base.join("engine/xmrig.exe").exists() {
        "ada"
    } else {
        "belum ada"
    };

    // Tiga keadaan config dinormalisasi ke tuple sama agar render seragam.
    let (config_status, profile, mode, autostart, pool, pool_backup, engine_config, lock_status) =
        match fs::read_to_string(base.join("config.toml")) {
            // File ada belum tentu valid: parse menentukan status tampil.
            Ok(input) => match Config::parse(&input) {
                Ok(config) => {
                    let generated = xmrig_config_json(&config, 0, "");
                    // Generate port/token dummy: bukti JSON siap tanpa bocorkan rahasia.
                    let engine_config = if generated.contains(&config.pool) {
                        "siap"
                    } else {
                        "tidak siap"
                    };
                    (
                        "valid".to_owned(),
                        config.profile.as_str().to_owned(),
                        config.mode.as_str().to_owned(),
                        config.autostart.to_string(),
                        config.pool.clone(),
                        config.pool_backup.clone(),
                        engine_config,
                        // Status kunci saja; hash tak pernah dicetak.
                        if config.lock.is_empty() {
                            "BELUM dipasang (WARN: Pause/Exit tak terkunci)".to_owned()
                        } else {
                            "terpasang".to_owned()
                        },
                    )
                }
                // Config rusak: tampilkan sebabnya, field lain placeholder '-'.
                Err(error) => (
                    format!("tidak valid: {error}"),
                    "-".to_owned(),
                    "-".to_owned(),
                    "-".to_owned(),
                    "-".to_owned(),
                    "-".to_owned(),
                    "tidak siap",
                    "-".to_owned(),
                ),
            },
            // File belum ada bukan rusak: tampilkan default yang akan dipakai.
            Err(_) => {
                let config = Config::default();
                (
                    "belum ada".to_owned(),
                    config.profile.as_str().to_owned(),
                    config.mode.as_str().to_owned(),
                    config.autostart.to_string(),
                    config.pool.clone(),
                    config.pool_backup.clone(),
                    "belum dibuat",
                    "belum dipasang".to_owned(),
                )
            }
        };

    // Render akhir sengaja tanpa wallet/token agar aman dibagikan.
    format!(
        concat!(
            "Tenax doctor\n",
            "OS: {}\n",
            "Arsitektur: {}\n",
            "CPU logis: {}\n",
            "config.toml: {}\n",
            "Profil: {}\n",
            "Mode: {}\n",
            "Autostart: {}\n",
            "engine/xmrig.exe: {}\n",
            "Konfigurasi XMRig: {}\n",
            "Pool: {}\n",
            "Pool cadangan: {}\n",
            "Kunci password: {}\n",
            "Desired state: {}\n",
            "Autostart terpasang: {}\n",
            "Heartbeat: {}\n",
            "Health log: {}\n"
        ),
        std::env::consts::OS,
        std::env::consts::ARCH,
        cpus,
        config_status,
        profile,
        mode,
        autostart,
        engine,
        engine_config,
        pool,
        pool_backup,
        lock_status,
        // Desired + autostart nyata: drift persistence terlihat.
        crate::state::load(&base).as_str(),
        crate::release::autostart_status(),
        crate::health::heartbeat_age_secs(&base)
            .map(|age| format!("{age} detik lalu"))
            .unwrap_or_else(|| "belum ada".to_owned()),
        if base.join("logs/health.log").exists() {
            "ada"
        } else {
            "belum ada"
        },
    )
}
