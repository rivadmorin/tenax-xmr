//! Fuzz the Tenax parsers: config.toml, state, XMRig summary, lock verify.
//! Single property: no input may panic/hang; errors are fine.
//! Modules are pulled in via #[path] so Tenax stays a binary crate without lib.rs.

#![no_main]

use libfuzzer_sys::fuzz_target;

// Leaf modules first: config depends on lock, runner depends on config.
#[path = "../../src/paths.rs"]
mod paths;
#[path = "../../src/lock.rs"]
mod lock;
#[path = "../../src/config.rs"]
mod config;
#[path = "../../src/state.rs"]
mod state;
#[path = "../../src/runner.rs"]
mod runner;

fuzz_target!(|data: &[u8]| {
    // Parsers take &str; non-UTF8 bytes are not their territory.
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    // A broken config must Err, not panic; valid results are discarded.
    let _ = config::Config::parse(text);
    // Tolerant state: anything returns a Desired, never panics.
    let _ = state::Desired::parse(text);
    // Broken XMRig summary: fields are None, not a panic.
    let _ = runner::parse_summary(text);
    // Broken lock: verify returns false, not a panic. The password stays
    // short so hash iterations do not slow the fuzzer.
    let _ = lock::verify(text, "fuzz");
});
