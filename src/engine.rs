//! XMRig configuration JSON generator from the Tenax `Config`.
//! Responsibility: pure config -> JSON translation (pool, TLS, profile,
//! battery/idle pause, HTTP API on 127.0.0.1 + token).
//! Not: writing files/running processes (runner), validation (config).
//! Dependencies: `config` only. No I/O, easy to test.
//! Extension point: a new XMRig option = a config field first, then map it here
//! + a JSON test. Do not accept raw JSON strings from the user.

use crate::config::{Config, Mode};

/// Complete XMRig JSON. `api_token` is a local secret per start;
/// the result is only for runtime.json, do not log/print it.
pub fn xmrig_config_json(config: &Config, api_port: u16, api_token: &str) -> String {
    // XMRig semantics: false=always run, a number=idle seconds before starting.
    let pause_on_active = match config.mode {
        Mode::Always => "false".to_owned(),
        Mode::Idle => config.idle_seconds.to_string(),
    };

    // Locked template: GPU off, API only on 127.0.0.1+token+restricted.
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
    // Algo/coin stay rx/0-monero; worker becomes the pass+rig-id HashVault label.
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
    // Already validated as 64 hex (or empty) in Config::validate.
    let value = config.tls_fingerprint.trim().to_ascii_lowercase();
    // Without pinning send null; with a fingerprint send the lowercase string.
    if value.is_empty() {
        "null".to_owned()
    } else {
        format!("\"{}\"", escape_json(&value))
    }
}

fn escape_json(value: &str) -> String {
    // Manual escaping: wallet/worker/token must not break the JSON structure.
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        // Quotes/backslashes/control characters must be escaped; other characters pass through as-is.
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
        // Eco profile so hint 25 proves the profile mapping really works.
        let mut config = Config {
            wallet: "4".repeat(95),
            ..Config::default()
        };
        config.profile = Profile::Eco;

        // Assert the core promise: two pools, hint, idle pause, localhost API.
        let json = xmrig_config_json(&config, 18080, "token-test");
        assert!(json.contains("pool.hashvault.pro:443"));
        assert!(json.contains("pool.hashvault.sh:443"));
        assert!(json.contains("\"max-threads-hint\": 25"));
        assert!(json.contains("\"pause-on-active\": 300"));
        assert!(json.contains("\"host\": \"127.0.0.1\""));
    }
}
