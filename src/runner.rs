//! Engine runner: supervise the XMRig process + local HTTP API status.
//! Responsibility: pure policy (Supervisor::decide, should_mine),
//! spawn/stop, bounded restart, single-instance, API token, status parser.
//! Not: XMRig JSON contents (engine), OS signals (platform), UI (tray_glue),
//! config validation (config; re-exported for compatibility).
//! Dependencies: `config`. Pure logic separated from I/O so it is testable in CI.
//! Extension point: a new event/action = Event/Action variant + decide branch
//! + policy test. Do not spawn/kill outside an Action from decide.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
#[cfg(not(windows))]
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::config::{Config, Mode};

/// Compatibility re-export: defined in `config` (breaks the module cycle).
pub use crate::config::{validate_fingerprint, validate_pools};

/// API token from the OS RNG. Never from time/PID/weak randomness.
/// 64-hex API token from the OS RNG. Error if the RNG fails; do not
/// fall back to time/PID.
pub fn random_token() -> Result<String, String> {
    // 32 random bytes = 256 bits of entropy; the hex below is only an encoding,
    // not an additional source of randomness.
    let mut bytes = [0u8; 32];
    fill_random(&mut bytes)?;
    let mut out = String::with_capacity(64);
    // Each byte becomes exactly two hex digits: high nibble then low.
    // Unwrap invariant: a nibble is always 0..=15 so radix 16 is valid.
    for b in bytes {
        out.push(char::from_digit(u32::from(b >> 4), 16).unwrap());
        out.push(char::from_digit(u32::from(b & 0x0f), 16).unwrap());
    }
    Ok(out)
}

#[cfg(unix)]
fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    // /dev/urandom is the kernel RNG; read_exact fails if bytes are short,
    // so no token is made from a half-filled buffer.
    let mut file = std::fs::File::open("/dev/urandom").map_err(|e| e.to_string())?;
    file.read_exact(buf).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    // The FFI declaration must match the BCryptGenRandom signature exactly: buffer
    // pointer and length, flags, then the NTSTATUS status as i32.
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(
            algorithm: *mut std::ffi::c_void,
            buffer: *mut u8,
            length: u32,
            flags: u32,
        ) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    // SAFETY: buf is a valid slice; null algorithm = system-preferred RNG.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    // NTSTATUS 0 means success; anything else fails hard with no fallback
    // to a weak randomness source.
    if status == 0 {
        Ok(())
    } else {
        Err(format!("BCryptGenRandom failed: {status:#x}"))
    }
}

#[cfg(not(any(unix, windows)))]
fn fill_random(_buf: &mut [u8]) -> Result<(), String> {
    // Unknown platform: fail closed, do not invent a token.
    Err("OS RNG not available on this platform".to_owned())
}

// ---------- pure policy ----------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Engine supervisor state.
pub enum State {
    Stopped,
    Running,
    Paused,
    Backoff,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Policy input: user command, signal, process outcome.
pub enum Event {
    Start,
    Pause,
    Resume,
    Stop,
    /// Engine exited on its own after running `ran_secs` seconds.
    Exited {
        ran_secs: u64,
    },
    /// Backoff time has elapsed.
    BackoffDone,
    /// Watchdog: engine alive but API/hashrate stuck for too long.
    WatchdogRestart,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Policy output; the only permission to spawn/kill/restart.
pub enum Action {
    None,
    Spawn,
    Kill,
    /// Schedule a respawn after this delay.
    RestartAfter(Duration),
}

#[derive(Clone, Copy, Debug)]
/// Crash restart limits so it does not loop endlessly.
pub struct RestartPolicy {
    pub max_restarts: u32,
    /// Running this long counts as stable; the restart count resets.
    pub stable_secs: u64,
    pub base_backoff: Duration,
    /// Upper bound of the exponential backoff.
    pub max_backoff: Duration,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        // Conservative default: 5 restarts, considered stable after
        // 2 minutes, initial backoff 5 seconds.
        Self {
            max_restarts: 5,
            stable_secs: 1800,
            base_backoff: Duration::from_secs(5),
            max_backoff: Duration::from_secs(300),
        }
    }
}

#[derive(Clone, Copy, Debug)]
/// Restart state machine; pure, without process I/O.
pub struct Supervisor {
    pub state: State,
    pub restarts: u32,
    pub policy: RestartPolicy,
}

impl Supervisor {
    /// Create an instance; display-ready error string, no panic.
    pub fn new(policy: RestartPolicy) -> Self {
        // Start stopped; spawn only via Event::Start in decide.
        Self {
            state: State::Stopped,
            restarts: 0,
            policy,
        }
    }

    // Delay of the nth restart: base * 2^(n-1), capped at max_backoff.
    fn backoff_delay(&self) -> Duration {
        let shift = self.restarts.saturating_sub(1).min(16);
        let factor = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
        self.policy
            .base_backoff
            .saturating_mul(factor)
            .min(self.policy.max_backoff)
    }

    /// The only place state transitions are decided. Pure, tested.
    /// One policy step: Event in, Action out.
    pub fn decide(&mut self, event: Event) -> Action {
        match (self.state, event) {
            // Start is valid from stopped/failed; old crash history is discarded
            // so a new manual attempt gets a full restart allowance.
            (State::Stopped | State::Failed, Event::Start) => {
                self.state = State::Running;
                self.restarts = 0;
                Action::Spawn
            }
            // Pause kills the engine, but the state is distinct from Stop
            // so Resume is valid and the follow-up Exited from the kill is ignored.
            (State::Running | State::Backoff, Event::Pause) => {
                self.state = State::Paused;
                Action::Kill
            }
            // Resume is a clean start: the old crash count resets.
            (State::Paused, Event::Resume) => {
                self.state = State::Running;
                self.restarts = 0;
                Action::Spawn
            }
            // Stop from an active/backoff state. Kill during Backoff with no child
            // is tolerated by the caller because there is no process to kill.
            (State::Running | State::Paused | State::Backoff | State::Failed, Event::Stop) => {
                self.state = State::Stopped;
                Action::Kill
            }
            // Engine exited on its own while Running: the only crash path
            // that may trigger an automatic restart.
            (State::Running, Event::Exited { ran_secs }) => {
                // Running long enough means this crash is not a consecutive crash
                // loop, so the restart allowance is restored first.
                if ran_secs >= self.policy.stable_secs {
                    self.restarts = 0;
                }
                // The limit is checked before incrementing so the number of automatic
                // restarts never exceeds max_restarts.
                if self.restarts >= self.policy.max_restarts {
                    self.state = State::Failed;
                    return Action::None;
                }
                // Enter Backoff, do not spawn immediately: give the pool/OS a pause
                // and avoid tight restarts when the engine dies immediately.
                self.restarts += 1;
                self.state = State::Backoff;
                // Bounded exponential backoff: 5, 10, 20, ... max 5 minutes.
                Action::RestartAfter(self.backoff_delay())
            }
            // Watchdog only from Running; Pause/Stopped are not overridden.
            (State::Running, Event::WatchdogRestart) => {
                if self.restarts >= self.policy.max_restarts {
                    self.state = State::Failed;
                    return Action::None;
                }
                self.restarts += 1;
                self.state = State::Backoff;
                Action::RestartAfter(self.backoff_delay())
            }
            // Pause finished: the only way out of Backoff to spawn.
            (State::Backoff, Event::BackoffDone) => {
                self.state = State::Running;
                Action::Spawn
            }
            // Other combinations are invalid or stale (e.g. Exited after
            // Pause): ignore them, do not change state or spawn/kill.
            _ => Action::None,
        }
    }
}

/// Mining decision from OS signals. The Win32 idle/battery reader feeds
/// this function; its logic itself is pure.
/// Pure decision on whether mining is allowed from mode/idle/battery/user pause.
pub fn should_mine(
    config: &Config,
    user_paused: bool,
    idle_observed_secs: u64,
    on_battery: bool,
) -> bool {
    // Highest priority: the user's manual pause overrides every mode.
    if user_paused {
        return false;
    }
    // Next, battery, only if the user enabled its pause;
    // an unknown signal is already mapped by the caller to not-on-battery.
    if config.pause_on_battery && on_battery {
        return false;
    }
    // Last, mode: Always allows immediately, Idle waits for the threshold.
    // Threshold is inclusive: idle exactly idle_seconds may already mine.
    match config.mode {
        Mode::Always => true,
        Mode::Idle => idle_observed_secs >= u64::from(config.idle_seconds),
    }
}

// ---------- single-instance ----------

/// One instance per app folder.
/// Windows: kernel named mutex, released by the OS when the process dies/crashes,
/// so the periodic trigger can revive the tray without a stale lock.
/// Non-Windows: create_new lock file for portable test/CI.
pub struct SingleInstance {
    #[cfg(windows)]
    handle: usize,
    #[cfg(not(windows))]
    path: PathBuf,
}

impl SingleInstance {
    /// Acquire the lock; error if another instance holds it.
    pub fn acquire(path: &Path) -> Result<Self, String> {
        #[cfg(windows)]
        {
            // Mutex name from the canonical lowercase path: relative spelling,
            // upper/lower case, and a symlink to the same folder must
            // produce the same mutex. Local = this user session.
            let canonical = path
                .parent()
                .and_then(|parent| fs::canonicalize(parent).ok())
                .map(|parent| parent.join(crate::paths::LOCK))
                .unwrap_or_else(|| path.to_path_buf());
            let normalized = canonical.to_string_lossy().to_lowercase();
            let digest = crate::lock::sha256(normalized.as_bytes());
            let mut name = String::from("Local\\Tenax-");
            // The first 16 bytes suffice to distinguish folders; the name stays short.
            for byte in &digest[..16] {
                name.push_str(&format!("{byte:02x}"));
            }
            let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
            #[link(name = "kernel32")]
            extern "system" {
                fn CreateMutexW(
                    attrs: *mut std::ffi::c_void,
                    initial_owner: i32,
                    name: *const u16,
                ) -> *mut std::ffi::c_void;
                fn GetLastError() -> u32;
                fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
            }
            const ERROR_ALREADY_EXISTS: u32 = 183;
            // SAFETY: wide is NUL-terminated and lives for the call;
            // the resulting handle is only stored as usize and closed by Drop.
            let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, wide.as_ptr()) };
            if handle.is_null() {
                return Err("failed to create single-instance mutex".to_owned());
            }
            // SAFETY: GetLastError is read immediately after CreateMutexW.
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                // SAFETY: fresh handle from CreateMutexW, not yet used elsewhere.
                unsafe { CloseHandle(handle) };
                return Err("Tenax is already running".to_owned());
            }
            // The PID file is only a doctor diagnostic, not proof of ownership;
            // failing to write it does not fail the valid mutex.
            let _ = fs::write(path, format!("{}\n", std::process::id()));
            Ok(Self {
                handle: handle as usize,
            })
        }
        #[cfg(not(windows))]
        {
            // create_new is an atomic test-and-set from the OS.
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|_| "Tenax is already running (lock exists)".to_owned())?;
            writeln!(file, "{}", std::process::id()).map_err(|e| e.to_string())?;
            Ok(Self {
                path: path.to_path_buf(),
            })
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            extern "system" {
                fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
            }
            // SAFETY: the handle comes from CreateMutexW in acquire and
            // is closed only once in Drop; zero is never stored.
            unsafe { CloseHandle(self.handle as *mut std::ffi::c_void) };
        }
        #[cfg(not(windows))]
        {
            // Release the lock best-effort; Drop cannot report errors.
            let _ = fs::remove_file(&self.path);
        }
    }
}

// ---------- process I/O ----------

/// Write the runtime config atomically: temporary file then rename, so XMRig
/// never reads half-written JSON.
/// Write runtime.json (contains the token): folder created if needed.
pub fn write_runtime_config(path: &Path, json: &str) -> Result<(), String> {
    // The destination folder is created first; a path without a parent needs none.
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Temporary file in the same folder so the rename stays on one
    // filesystem and readers only see the old or new contents whole.
    let tmp = path.with_extension("json.tmp");
    // Write fully to tmp first, then rename over the destination at once.
    fs::write(&tmp, json).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Run xmrig.exe with the runtime config, logging to a file.
pub fn spawn_engine(exe: &Path, runtime_config: &Path, log: &Path) -> Result<Child, String> {
    // Early check so the error clearly names the missing engine, not a
    // vague OS spawn error.
    if !exe.exists() {
        return Err(format!("engine not found: {}", exe.display()));
    }
    // The log folder is created if needed, like the config folder.
    if let Some(parent) = log.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Rotate a grown log once (5 MB) so the folder never bloats.
    if fs::metadata(log)
        .map(|m| m.len() > 5_000_000)
        .unwrap_or(false)
    {
        let _ = fs::rename(log, log.with_extension("log.1"));
    }
    // Append, not truncate: previous crash history remains
    // for diagnosis after a restart.
    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| e.to_string())?;
    // A second handle to the same file just for stderr, so stdout
    // and stderr both go to one log without contending for one handle.
    let log_err = log_file.try_clone().map_err(|e| e.to_string())?;

    // Stdin is closed (the engine does not read the console) and both output
    // streams go to the log; no console window is waited on.
    let mut command = Command::new(exe);
    command
        .arg("--config")
        .arg(runtime_config)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));
    // Windows only: prevent the engine console window flashing on the desktop.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // The Child is returned to the caller: process ownership and the
    // stop/wait obligation live there, not hidden here.
    command.spawn().map_err(|e| e.to_string())
}

/// Stop the engine. XMRig without stdin/console has no graceful exit
/// path from Tenax, so waiting out a timeout only delays Pause/Exit
/// to no effect: kill then wait until truly dead. `timeout`
/// is kept so callers can request a grace period in the future.
pub fn stop_engine(child: &mut Child, _timeout: Duration) -> Result<(), String> {
    // Already dead on its own: try_wait also reaps the exit status,
    // so no kill is needed, which would error on a finished process.
    if child.try_wait().map_err(|e| e.to_string())?.is_some() {
        return Ok(());
    }
    // Kill then wait until truly dead and reaped, so the
    // caller does not spawn a replacement while the old process still lives.
    child.kill().map_err(|e| e.to_string())?;
    child.wait().map_err(|e| e.to_string())?;
    Ok(())
}

// ---------- local API status ----------

#[derive(Clone, Debug, PartialEq)]
/// Status summary from the local XMRig HTTP API.
pub struct EngineStatus {
    pub hashrate_hs: Option<f64>,
    pub pool: Option<String>,
    // Engine uptime in seconds from the summary; None if unreadable.
    pub uptime_secs: Option<u64>,
}

/// Fetch XMRig /2/summary from 127.0.0.1 only, with the Bearer token.
/// Fetch status from 127.0.0.1 + token; reads capped at 64 KiB.
pub fn fetch_status(port: u16, token: &str) -> Result<EngineStatus, String> {
    // Loopback only, never a network address: the engine API and
    // its token must not be exposed outside this machine.
    // Connect bound too: a squatted/stuck port must not hang the tick.
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| e.to_string())?;
    // Read bound so a stuck engine does not hang the tray tick.
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    // Connection: close makes the server close the stream after the body,
    // so read_to_end has a clear end point.
    let request = format!(
        "GET /2/summary HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    // Hard cap: the XMRig summary is small; a huge response = wrong/corrupt API,
    // do not let an unbounded read eat tray RAM.
    let mut buf = Vec::with_capacity(8192);
    stream
        .take(64 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    // Strict UTF-8: a body that is not valid text means it is not the expected
    // API; reject it rather than guessing its contents.
    let response = String::from_utf8(buf).map_err(|e| e.to_string())?;
    // Split header/body at the first empty line, per HTTP.
    let (headers, raw_body) = response
        .split_once("\r\n\r\n")
        .ok_or("invalid API response")?;
    let body_owned;
    // A chunked body is unpacked into its own String that lives
    // while the body is used; a plain body borrows directly from the response.
    let body = if contains_ascii_case_insensitive(headers, "transfer-encoding: chunked") {
        body_owned = dechunk(raw_body);
        &body_owned
    } else {
        raw_body
    };
    // Non-200 is an error; only the status line is reported,
    // the body is not included so response contents do not leak to log/UI.
    if !response.starts_with("HTTP/1.1 200") {
        return Err(format!(
            "engine API rejected: {}",
            response.lines().next().unwrap_or("")
        ));
    }
    Ok(parse_summary(body))
}

fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    // Caller invariant: the needle constant is non-empty, because
    // windows(0) panics. A shorter haystack yields false.
    // Slide a needle-sized window and compare ignoring case.
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Unpack an HTTP chunked body. Corrupt chunk = stop, not panic.
fn dechunk(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    // Each iteration processes one chunk: the hex size line, then
    // exactly that many bytes as the chunk contents.
    while let Some((size_line, after)) = rest.split_once("\r\n") {
        // Size is not valid hex: stop and use what has already
        // been collected rather than guessing the next chunk boundary.
        let Ok(size) = usize::from_str_radix(size_line.trim(), 16) else {
            break;
        };
        // Size 0 is the chunked end marker; a truncated chunk
        // also stops so as not to read past the available data.
        if size == 0 || after.len() < size {
            break;
        }
        out.push_str(&after[..size]);
        // Skip the CRLF separator between chunks; if the server omits
        // it, continue from the position as-is.
        rest = after[size..].strip_prefix("\r\n").unwrap_or(&after[size..]);
    }
    out
}

/// Minimal JSON parser for the three fields the tray displays.
/// Not a general JSON parser; a missing field = None, not a panic.
pub(crate) fn parse_summary(json: &str) -> EngineStatus {
    // Only the fields the tray displays are searched for, each
    // via its exact marker; other fields are deliberately ignored.
    EngineStatus {
        hashrate_hs: number_after(json, "\"total\":["),
        pool: string_after(json, "\"pool\":\""),
        // Uptime is an integer; the cast is safe: negatives do not come from XMRig.
        uptime_secs: number_after(json, "\"uptime\":").map(|v| v as u64),
    }
}

fn number_after(json: &str, marker: &str) -> Option<f64> {
    // Take the text after the marker's first occurrence; no
    // marker means the field is missing and the result is None.
    let rest = json.split(marker).nth(1)?.trim_start();
    // Scan while characters are still part of a JSON number, including
    // sign and exponent; the first character outside that ends it.
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .unwrap_or(rest.len());
    // null or corrupt text fails parsing into None, not a panic.
    rest[..end].parse().ok()
}

fn string_after(json: &str, marker: &str) -> Option<String> {
    // The string value ends at the next quote. Escapes are not
    // handled because pool values are host:port shaped without quotes.
    let rest = json.split(marker).nth(1)?;
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        // Valid base config; each test changes only one field.
        Config {
            wallet: "4".repeat(95),
            ..Config::default()
        }
    }

    #[test]
    fn pools_allowlist_hashvault_only() {
        // Only HashVault pools with TLS pass; other pools and
        // plain connections must be rejected.
        assert!(validate_pools(&config()).is_ok());
        let mut bad = config();
        bad.pool = "pool.other.example:443".to_owned();
        assert!(validate_pools(&bad).is_err());
        let mut plain = config();
        plain.tls = false;
        assert!(validate_pools(&plain).is_err());
    }

    #[test]
    fn fingerprint_must_be_sha256_hex() {
        // Empty means no pin; 64 hex is normalized to lowercase;
        // wrong length/characters are rejected.
        assert_eq!(validate_fingerprint("").unwrap(), None);
        assert_eq!(
            validate_fingerprint(&"A".repeat(64)).unwrap(),
            Some("a".repeat(64))
        );
        assert!(validate_fingerprint("abc").is_err());
        assert!(validate_fingerprint(&"z".repeat(64)).is_err());
    }

    #[test]
    fn token_is_64_hex_and_changes() {
        // Token is exactly 64 hex and two calls must not be equal.
        let a = random_token().unwrap();
        let b = random_token().unwrap();
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn supervisor_restart_limited_then_failed() {
        // Consecutive fast crashes: backoff rises, then Failed
        // after the restart allowance runs out, not looping forever.
        let mut sup = Supervisor::new(RestartPolicy {
            max_restarts: 2,
            stable_secs: 1800,
            base_backoff: Duration::from_secs(5),
            max_backoff: Duration::from_secs(300),
        });
        assert_eq!(sup.decide(Event::Start), Action::Spawn);
        assert_eq!(
            sup.decide(Event::Exited { ran_secs: 3 }),
            Action::RestartAfter(Duration::from_secs(5))
        );
        assert_eq!(sup.decide(Event::BackoffDone), Action::Spawn);
        assert_eq!(
            sup.decide(Event::Exited { ran_secs: 3 }),
            Action::RestartAfter(Duration::from_secs(10))
        );
        assert_eq!(sup.decide(Event::BackoffDone), Action::Spawn);
        assert_eq!(sup.decide(Event::Exited { ran_secs: 3 }), Action::None);
        assert_eq!(sup.state, State::Failed);
    }

    #[test]
    fn supervisor_stable_run_resets_restarts() {
        // A stable run restores the allowance before this crash is counted.
        let mut sup = Supervisor::new(RestartPolicy::default());
        sup.decide(Event::Start);
        sup.decide(Event::Exited { ran_secs: 1 });
        sup.decide(Event::BackoffDone);
        assert_eq!(sup.restarts, 1);
        sup.decide(Event::Exited { ran_secs: 1801 });
        assert_eq!(sup.restarts, 1); // reset then +1 for this crash
        assert_eq!(sup.state, State::Backoff);
    }

    #[test]
    fn pause_resume_stop() {
        // Pause kills without restart, its follow-up Exited is ignored,
        // Resume spawns again, Stop ends in Stopped.
        let mut sup = Supervisor::new(RestartPolicy::default());
        sup.decide(Event::Start);
        assert_eq!(sup.decide(Event::Pause), Action::Kill);
        assert_eq!(sup.decide(Event::Exited { ran_secs: 1 }), Action::None);
        assert_eq!(sup.decide(Event::Resume), Action::Spawn);
        assert_eq!(sup.decide(Event::Stop), Action::Kill);
        assert_eq!(sup.state, State::Stopped);
    }

    #[test]
    fn should_mine_modes_and_battery() {
        // Priority order: user pause and battery override mode;
        // idle threshold is inclusive; Always does not wait for idle.
        let mut cfg = config(); // idle 300, pause_on_battery true
        assert!(!should_mine(&cfg, false, 299, false));
        assert!(should_mine(&cfg, false, 300, false));
        assert!(!should_mine(&cfg, false, 9999, true));
        assert!(!should_mine(&cfg, true, 9999, false));
        cfg.mode = Mode::Always;
        assert!(should_mine(&cfg, false, 0, false));
        cfg.pause_on_battery = false;
        assert!(should_mine(&cfg, false, 0, true));
    }

    #[test]
    fn parse_summary_fields() {
        // Hashrate and pool are read from the XMRig summary shape;
        // empty JSON yields None, not a panic.
        let json = r#"{"uptime":3600,"hashrate":{"total":[1234.5,null,null]},"connection":{"pool":"pool.hashvault.pro:443"}}"#;
        let status = parse_summary(json);
        assert_eq!(status.hashrate_hs, Some(1234.5));
        assert_eq!(status.pool.as_deref(), Some("pool.hashvault.pro:443"));
        assert_eq!(status.uptime_secs, Some(3600));
        assert_eq!(parse_summary("{}").hashrate_hs, None);
    }

    #[test]
    fn dechunk_and_exponent() {
        // Whole chunked data joins up, a corrupt size stops cleanly,
        // exponent numbers are read, header detection ignores case.
        assert_eq!(
            dechunk("5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"),
            "hello world"
        );
        assert_eq!(dechunk("zz\r\nhello"), "");
        assert_eq!(
            parse_summary(r#"{"hashrate":{"total":[1.25e3]}}"#).hashrate_hs,
            Some(1250.0)
        );
        assert!(contains_ascii_case_insensitive(
            "Transfer-Encoding: Chunked",
            "transfer-encoding: chunked"
        ));
        assert!(!contains_ascii_case_insensitive(
            "Content-Length: 5",
            "transfer-encoding: chunked"
        ));
    }

    #[test]
    fn error_paths_never_panic() {
        // Garbage API bodies parse to empty status, not a panic.
        let status = parse_summary("not json at all");
        assert_eq!(status.hashrate_hs, None);
        assert_eq!(parse_summary("").uptime_secs, None);
        // Truncated and oversized chunks stop cleanly.
        assert_eq!(dechunk("5\r\nhel"), "");
        assert_eq!(dechunk("ffffffff\r\nx"), "");
        assert_eq!(dechunk(""), "");
        // Fetching a dead port errors fast instead of hanging.
        assert!(fetch_status(1, "token").is_err());
    }

    #[test]
    fn single_instance_lock() {
        // A second lock is rejected while the first lives, and may be
        // taken again after Drop releases it.
        let path = std::env::temp_dir().join(format!("tenax-test-{}.lock", std::process::id()));
        let _ = fs::remove_file(&path);
        let first = SingleInstance::acquire(&path).unwrap();
        assert!(SingleInstance::acquire(&path).is_err());
        drop(first);
        assert!(SingleInstance::acquire(&path).is_ok());
    }
}
