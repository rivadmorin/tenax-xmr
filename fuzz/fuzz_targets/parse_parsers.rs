//! Fuzz parser Tenax: config.toml, state, summary XMRig, verifikasi kunci.
//! Properti tunggal: input apa pun tidak boleh panik/hang; error boleh.
//! Modul ditarik via #[path] agar Tenax tetap binary crate tanpa lib.rs.

#![no_main]

use libfuzzer_sys::fuzz_target;

// Modul daun dulu: config bergantung lock, runner bergantung config.
#[path = "../../src/lock.rs"]
mod lock;
#[path = "../../src/config.rs"]
mod config;
#[path = "../../src/state.rs"]
mod state;
#[path = "../../src/runner.rs"]
mod runner;

fuzz_target!(|data: &[u8]| {
    // Parser menerima &str; byte non-UTF8 bukan wilayahnya.
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    // Config rusak harus Err, bukan panik; hasil valid dibuang.
    let _ = config::Config::parse(text);
    // State toleran: apa pun kembali Desired, tidak pernah panik.
    let _ = state::Desired::parse(text);
    // Summary XMRig rusak: field None, bukan panik.
    let _ = runner::parse_summary(text);
    // Kunci rusak: verify false, bukan panik. Password tetap pendek
    // agar iterasi hash tidak memperlambat fuzzer.
    let _ = lock::verify(text, "fuzz");
});
