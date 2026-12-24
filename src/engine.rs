//! Generator JSON konfigurasi XMRig dari `Config` Tenax.
//! Tanggung jawab: terjemahan murni config -> JSON (pool, TLS, profil,
//! pause baterai/idle, HTTP API 127.0.0.1 + token).
//! Bukan: menulis file/menjalankan proses (runner), validasi (config).
//! Dependensi: `config` saja. Tanpa I/O, mudah di-test.
//! Titik ekstensi: opsi XMRig baru = field config dulu, lalu map di sini
//! + test JSON. Jangan terima string JSON mentah dari user.

use crate::config::{Config, Mode};

/// JSON XMRig lengkap. `api_token` rahasia lokal per start;
/// hasil hanya untuk runtime.json, jangan log/cetak.
pub fn xmrig_config_json(config: &Config, api_port: u16, api_token: &str) -> String {
    // Semantik XMRig: false=selalu jalan, angka=detik idle sebelum mulai.
    let pause_on_active = match config.mode {
        Mode::Always => "false".to_owned(),
        Mode::Idle => config.idle_seconds.to_string(),
    };

    // Template terkunci: GPU mati, API hanya 127.0.0.1+token+restricted.
    format!(
        concat!(
            "{{\n",
            "  \"autosave\": false,\n",
            "  \"cpu\": {{\n",
            "    \"enabled\": true,\n",
            "    \"huge-pages\": true,\n",
            "    \"hw-aes\": null,\n",
            "    \"priority\": null,\n",
            "    \"max-threads-hint\": {},\n",
            "    \"asm\": true\n",
            "  }},\n",
            "  \"opencl\": false,\n",
            "  \"cuda\": false,\n",
            "  \"donate-level\": {},\n",
            "  \"pause-on-battery\": {},\n",
            "  \"pause-on-active\": {},\n",
            "  \"http\": {{\n",
            "    \"enabled\": true,\n",
            "    \"host\": \"127.0.0.1\",\n",
            "    \"port\": {},\n",
            "    \"access-token\": \"{}\",\n",
            "    \"restricted\": true\n",
            "  }},\n",
            "  \"pools\": [\n",
            "    {},\n",
            "    {}\n",
            "  ]\n",
            "}}\n"
        ),
        config.profile.max_threads_hint(),
        config.donate_level,
        config.pause_on_battery,
        pause_on_active,
        api_port,
        escape_json(api_token),
        pool_json(config, &config.pool),
        pool_json(config, &config.pool_backup),
    )
}

fn pool_json(config: &Config, url: &str) -> String {
    // Algo/coin tetap rx/0-monero; worker jadi pass+rig-id label HashVault.
    format!(
        concat!(
            "{{\"algo\": \"rx/0\", \"coin\": \"monero\", ",
            "\"url\": \"{}\", \"user\": \"{}\", ",
            "\"pass\": \"{}\", \"rig-id\": \"{}\", ",
            "\"keepalive\": true, \"tls\": {}, ",
            "\"tls-fingerprint\": {}, \"enabled\": true}}"
        ),
        escape_json(url),
        escape_json(&config.wallet),
        escape_json(&config.worker),
        escape_json(&config.worker),
        config.tls,
        fingerprint_json(config),
    )
}

fn fingerprint_json(config: &Config) -> String {
    // Sudah tervalidasi 64 hex (atau kosong) di Config::validate.
    let value = config.tls_fingerprint.trim().to_ascii_lowercase();
    // Tanpa pinning kirim null; ada fingerprint kirim string lowercase.
    if value.is_empty() {
        "null".to_owned()
    } else {
        format!("\"{}\"", escape_json(&value))
    }
}

fn escape_json(value: &str) -> String {
    // Escape manual: wallet/worker/token tak boleh merusak struktur JSON.
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        // Kutip/backslash/kontrol wajib escape; karakter lain lolos apa adanya.
        match ch {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            ch if ch.is_control() => escaped.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => escaped.push(ch),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Profile;

    #[test]
    fn generates_hashvault_xmrig_config() {
        // Profil eco agar hint 25 membuktikan pemetaan profil benar-benar jalan.
        let mut config = Config {
            wallet: "4".repeat(95),
            ..Config::default()
        };
        config.profile = Profile::Eco;

        // Assert janji inti: dua pool, hint, pause idle, API localhost.
        let json = xmrig_config_json(&config, 18080, "token-test");
        assert!(json.contains("pool.hashvault.pro:443"));
        assert!(json.contains("pool.hashvault.sh:443"));
        assert!(json.contains("\"max-threads-hint\": 25"));
        assert!(json.contains("\"pause-on-active\": 300"));
        assert!(json.contains("\"host\": \"127.0.0.1\""));
    }
}
