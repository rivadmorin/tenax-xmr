//! Doctor keamanan: nilai isi file instalasi, tanpa menjalankan engine.
//! Tanggung jawab: cek pool/TLS/fingerprint, runtime.json lokal, sisa
//! file terlarang. Logika nilai murni agar ter-test di platform mana pun.
//! Bukan: mengubah file, Defender, atau menjalankan XMRig.
//! Dependensi: `config` saja. Pemanggil membaca path dari folder exe.
//! Titik ekstensi: cek baru = fungsi nilai murni + test, level Ok/Warn/Fail.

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
    // Konstruktor ringkas agar tiap cek terbaca level+pesan saja.
    Check {
        level,
        message: message.into(),
    }
}

/// Semua yang doctor perlu tahu, sudah dibaca pemanggil.
#[derive(Default)]
struct Inputs<'a> {
    /// Isi config.toml, None bila file tidak ada.
    config_toml: Option<&'a str>,
    engine_exists: bool,
    /// Isi engine/runtime.json, None bila belum pernah start.
    runtime_json: Option<&'a str>,
    /// Isi tenax.lock, None bila tidak ada lock.
    lock_contents: Option<&'a str>,
}

fn evaluate(inputs: &Inputs<'_>) -> Vec<Check> {
    // Kumpulkan semua cek, jangan early-return: user lihat semua masalah.
    let mut out = Vec::new();

    // --- config + wallet + pool + fingerprint ---
    let config = match inputs.config_toml {
        // Tanpa config tak ada yang bisa dinilai lanjut; ini Fail, bukan Warn.
        None => {
            out.push(check(
                Level::Fail,
                "config.toml tidak ada; jalankan wizard/config-example lalu isi wallet",
            ));
            None
        }
        // Parse ulang dari teks: doctor tak percaya config yang belum valid.
        Some(text) => match Config::parse(text) {
            // Config valid membuka cek turunan pool/fingerprint di bawah.
            Ok(config) => {
                out.push(check(Level::Ok, "config.toml valid, format wallet benar"));
                Some(config)
            }
            // Sebab parse ditampilkan apa adanya agar user bisa perbaiki file.
            Err(e) => {
                out.push(check(Level::Fail, format!("config.toml tidak valid: {e}")));
                None
            }
        },
    };

    // Cek turunan hanya bila config ada; hindari Fail ganda menyesatkan.
    if let Some(config) = &config {
        // Allowlist+TLS dinilai ulang di sini walau parse sudah memvalidasi.
        match validate_pools(config) {
            Ok(()) => out.push(check(Level::Ok, "pool allowlist HashVault, TLS aktif")),
            Err(e) => out.push(check(Level::Fail, e)),
        }
        // Pinning aktif Ok, kosong Warn (bukan Fail), format rusak Fail.
        match validate_fingerprint(&config.tls_fingerprint) {
            Ok(Some(_)) => out.push(check(
                Level::Ok,
                "tls_fingerprint terisi 64 hex (pinning aktif)",
            )),
            Ok(None) => out.push(check(
                Level::Warn,
                "tls_fingerprint kosong: validasi sertifikat bawaan XMRig saja, pinning belum aktif",
            )),
            Err(e) => out.push(check(Level::Fail, e)),
        }
    }

    // --- engine ---
    // Engine hilang = tak bisa mining sama sekali, jadi Fail.
    out.push(if inputs.engine_exists {
        check(Level::Ok, "engine/xmrig.exe ada")
    } else {
        check(Level::Fail, "engine/xmrig.exe tidak ada")
    });

    // --- runtime.json: basi / menyimpang dari config ---
    match inputs.runtime_json {
        // Belum pernah start itu wajar: Warn, bukan Fail.
        None => out.push(check(
            Level::Warn,
            "engine/runtime.json belum ada (belum pernah start)",
        )),
        // Cek substring tanpa parser JSON: cukup deteksi runtime basi/menyimpang.
        Some(json) => {
            // API terbuka ke jaringan = risiko utama, wajib persis localhost.
            if json.contains("\"host\": \"127.0.0.1\"") {
                out.push(check(Level::Ok, "API engine hanya 127.0.0.1"));
            } else {
                out.push(check(
                    Level::Fail,
                    "API engine runtime.json bukan 127.0.0.1",
                ));
            }
            // Kedua endpoint harus ada; satu saja berarti runtime menyimpang.
            if json.contains("pool.hashvault.pro:443") && json.contains("pool.hashvault.sh:443") {
                out.push(check(Level::Ok, "runtime.json pool HashVault"));
            } else {
                out.push(check(
                    Level::Fail,
                    "runtime.json pool menyimpang dari allowlist HashVault",
                ));
            }
            // TLS mati di runtime mengalahkan config bagus; cek file nyatanya.
            if json.contains("\"tls\": true") {
                out.push(check(Level::Ok, "runtime.json TLS aktif"));
            } else {
                out.push(check(Level::Fail, "runtime.json TLS tidak aktif"));
            }
            // Wallet runtime beda config = file basi; Warn suruh start ulang.
            if let Some(config) = &config {
                if json.contains(&config.wallet) {
                    out.push(check(Level::Ok, "runtime.json wallet cocok config.toml"));
                } else {
                    out.push(check(
                        Level::Warn,
                        "runtime.json wallet beda dari config.toml (basi, start ulang tray)",
                    ));
                }
            }
            // Token lama di file basi tidak berguna setelah tray mati,
            // tapi file-nya tetap jangan dibagikan.
            if json.contains("\"access-token\": \"\"") {
                out.push(check(Level::Fail, "runtime.json access-token kosong"));
            }
        }
    }

    // --- lock ---
    match inputs.lock_contents {
        // Tanpa lock tray tak jalan; keadaan bersih, bukan masalah.
        None => out.push(check(Level::Ok, "tidak ada tenax.lock (tray tidak jalan)")),
        // Lock ada ambigu: tray jalan atau sisa crash; jangan hapus otomatis.
        Some(contents) => {
            let pid = contents.trim();
            // PID numerik vs isi asing dibedakan agar saran hapusnya tepat.
            if !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) {
                out.push(check(
                    Level::Ok,
                    format!("tenax.lock diagnostik PID {pid}; kunci Windows named mutex dilepas OS saat tray mati"),
                ));
            } else {
                out.push(check(
                    Level::Warn,
                    "tenax.lock diagnostik isi tidak dikenal; kunci Windows named mutex",
                ));
            }
        }
    }

    out
}

fn render(checks: &[Check]) -> String {
    // Tag level lebar tetap agar kolom pesan rapi sejajar.
    let mut text = String::from("Tenax doctor keamanan\n");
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

/// Baca file dari folder instalasi lalu nilai. Satu-satunya I/O di sini.
/// Laporan cek keamanan folder instalasi; baca-saja, tanpa engine.
pub fn report(base: &std::path::Path) -> String {
    // I/O tipis: file hilang jadi None, evaluate yang putuskan levelnya.
    let config = std::fs::read_to_string(base.join("config.toml")).ok();
    let runtime = std::fs::read_to_string(base.join("engine/runtime.json")).ok();
    let lock = std::fs::read_to_string(base.join("tenax.lock")).ok();
    // Nilai murni dulu, render belakangan: logika ter-test tanpa file.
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
        // Config minimal valid: sisanya default HashVault.
        format!("wallet = \"{}\"\n", "4".repeat(95))
    }

    fn good_runtime() -> String {
        // Runtime contoh yang lolos semua cek substring.
        format!(
            "{{\"http\":{{\"host\": \"127.0.0.1\",\"access-token\": \"abc\"}},\"pools\":[{{\"url\":\"pool.hashvault.pro:443\",\"user\":\"{}\",\"tls\": true}},{{\"url\":\"pool.hashvault.sh:443\",\"tls\": true}}]}}",
            "4".repeat(95)
        )
    }

    #[test]
    fn good_setup_no_fail_fingerprint_warns() {
        // Setup baik: nol Fail, satu-satunya Warn fingerprint kosong.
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
        // Pool asing+API publik+engine hilang+token kosong wajib Fail.
        let cfg = format!(
            "wallet = \"{}\"\npool = \"pool.lain.example:443\"\n",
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
            .any(|c| c.message.contains("pool tidak diizinkan")));
        assert!(checks.iter().any(|c| c.message.contains("bukan 127.0.0.1")));
        assert!(checks
            .iter()
            .any(|c| c.message.contains("xmrig.exe tidak ada")));
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Warn && c.message.contains("PID 1234")));
    }

    #[test]
    fn missing_everything_fails_without_panic() {
        // Semua input kosong harus lapor Fail, bukan panic.
        let checks = evaluate(&Inputs::default());
        assert!(checks.iter().any(|c| c.level == Level::Fail));
        assert!(render(&checks).contains("[FAIL]"));
    }

    #[test]
    fn stale_runtime_wallet_warns() {
        // Wallet runtime basi+lock asing cukup Warn, bukan Fail.
        let cfg = good_config();
        let runtime = good_runtime().replace(&"4".repeat(95), &"8".repeat(95));
        let checks = evaluate(&Inputs {
            config_toml: Some(&cfg),
            engine_exists: true,
            runtime_json: Some(&runtime),
            lock_contents: Some("bukan-pid"),
        });
        assert!(checks
            .iter()
            .any(|c| c.level == Level::Warn && c.message.contains("basi")));
        assert!(checks.iter().any(|c| c.message.contains("tidak dikenal")));
    }
}
