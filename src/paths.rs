//! Single home for every file name and shared flag.
//! Responsibility: names only, no IO. Not: reading/writing files.
//! Dependencies: none. Extension point: new file = new constant
//! here, never a string literal at the call site.

/// User config beside the exe.
pub const CONFIG: &str = "config.toml";
/// Desired mining state (running/paused/stopped).
pub const STATE: &str = "tenax.state";
/// Heartbeat for guardian/doctor, no secrets.
pub const HEARTBEAT: &str = "tenax.heartbeat";
/// Diagnostic PID file; Windows named mutex is the real lock.
pub const LOCK: &str = "tenax.lock";
/// Argument marking a Scheduled Task / registry autostart launch.
/// Task XML, registry value, and CLI parsing must agree on this.
pub const SCHEDULED_ARG: &str = "--scheduled";
