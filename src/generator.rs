//! PowerShell installer generator: one-click copyable one-liner.
//! Responsibility: build the preconfigured install command from the
//! current config. Not: executing it, storing secrets. The wallet is
//! a public address; pool/profile/mode are plain settings.
//! Dependencies: `config`. Extension point: new env var = one line.

use crate::config::Config;

/// Build the one-line PowerShell install command for another computer.
/// Single quotes inside values are doubled (PowerShell escaping).
pub fn powershell_oneliner(config: &Config) -> String {
    // Escape for PowerShell single-quoted strings.
    let esc = |value: &str| value.replace('\'', "''");
    format!(
        "$env:TENAX_WALLET='{}'; $env:TENAX_POOL='{}'; \
         $env:TENAX_PROFILE='{}'; $env:TENAX_MODE='{}'; \
         irm https://raw.githubusercontent.com/rivadmorin/tenax-xmr/main/install.ps1 | iex",
        esc(&config.wallet),
        esc(&config.pool),
        config.profile.as_str(),
        config.mode.as_str(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oneliner_carries_wallet_pool_profile_mode() {
        // The generated line must set every env var the installer reads.
        let config = Config {
            wallet: "4abc".to_owned(),
            ..Config::default()
        };
        let line = powershell_oneliner(&config);
        assert!(line.contains("$env:TENAX_WALLET='4abc'"));
        assert!(line.contains("TENAX_POOL='pool.hashvault.pro:443'"));
        assert!(line.contains("TENAX_PROFILE='balanced'"));
        assert!(line.contains("TENAX_MODE='idle'"));
        assert!(line.contains("install.ps1 | iex"));
    }
}
