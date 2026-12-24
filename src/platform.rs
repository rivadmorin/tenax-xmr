//! Windows OS signals: idle, battery, job object, tray menu contract.
//! Responsibility: read signals + pure `menu_state` for the tray.
//! Not: mining decisions (runner::should_mine) or the tray UI itself.
//! Dependencies: `runner::{State, EngineStatus}` types; user32/kernel32 FFI.
//! Non-Windows: honest unknown/None signals, nothing fabricated.
//! Extension point: new signal = FFI reader + pure mapping + test.

use std::borrow::Cow;

use crate::runner::{EngineStatus, State};

// ---------- pure logic ----------

/// Idle seconds from GetTickCount/GetLastInputInfo ticks (ms, 32-bit wrap
/// every ~49.7 days). wrapping_sub handles the wrap correctly as long as
/// actual idle is < 49.7 days.
fn idle_secs(now_tick_ms: u32, last_input_tick_ms: u32) -> u64 {
    // wrapping_sub keeps the difference correct when the 32-bit tick
    // jumps past u32::MAX; the ms result is rounded down.
    u64::from(now_tick_ms.wrapping_sub(last_input_tick_ms)) / 1000
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Readable power source: AC, battery, or unknown.
pub enum PowerSource {
    Ac,
    Battery,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Power status from mapping the OS signal.
pub struct PowerStatus {
    pub source: PowerSource,
}

impl PowerStatus {
    /// Signal unreadable; treat as not on battery.
    pub const UNKNOWN: Self = Self {
        source: PowerSource::Unknown,
    };

    /// For `runner::should_mine`. Unknown = not battery: a desktop without a
    /// battery reports AC, and XMRig pause-on-battery remains a
    /// second safeguard in the engine config.
    /// True only if definitely on battery; unknown does not pause.
    pub fn on_battery(self) -> bool {
        // Exact comparison: only Battery is true; Unknown is
        // deliberately false so a failed signal does not stop mining.
        self.source == PowerSource::Battery
    }
}

/// Map raw ACLineStatus: 0 battery, 1 AC, 255 unknown.
fn map_power(ac_line_status: u8) -> PowerStatus {
    PowerStatus {
        // 0 and 1 are the only definite values from Win32;
        // 255 and any other unknown value become Unknown.
        source: match ac_line_status {
            0 => PowerSource::Battery,
            1 => PowerSource::Ac,
            _ => PowerSource::Unknown,
        },
    }
}

// ---------- tray menu contract ----------

/// Tray menu state derived from supervisor state + engine status.
/// The tray only draws this; decisions stay in runner::Supervisor.
#[derive(Clone, Debug, Eq, PartialEq)]
/// Tray menu label/enable contract, pure from state+status.
pub struct MenuState {
    pub start_enabled: bool,
    pub pause_enabled: bool,
    pub resume_enabled: bool,
    pub status_label: Cow<'static, str>,
}

/// Build MenuState; no I/O, safe to call every tick.
pub fn menu_state(state: State, status: Option<&EngineStatus>) -> MenuState {
    // The label follows the supervisor state as-is; the tray does not
    // reinterpret the engine state outside this contract.
    let label = match state {
        State::Stopped => Cow::Borrowed("Tenax — stopped"),
        State::Paused => Cow::Borrowed("Tenax — paused"),
        State::Backoff => Cow::Borrowed("Tenax — engine crashed, restart scheduled"),
        State::Failed => Cow::Borrowed("Tenax — engine failed, check logs/xmrig.log"),
        // Running with a readable hashrate shows a rounded number;
        // without status it is still called mining, just not read yet.
        State::Running => match status.and_then(|s| s.hashrate_hs) {
            Some(hs) => Cow::Owned(format!("Tenax — mining {hs:.0} H/s")),
            None => Cow::Borrowed("Tenax — mining, status not read yet"),
        },
    };
    // Enables derive from the same single state so Start,
    // Pause, and Resume are never wrongly active at the same time.
    MenuState {
        start_enabled: matches!(state, State::Stopped | State::Failed),
        pause_enabled: state == State::Running,
        resume_enabled: state == State::Paused,
        status_label: label,
    }
}

// ---------- OS signal readers ----------

/// Seconds since last input, None if it cannot be read.
#[cfg(windows)]
pub fn idle_seconds() -> Option<u64> {
    // The repr(C) layout must match Win32 LASTINPUTINFO exactly: struct
    // size, then the last-input tick as output.
    #[repr(C)]
    struct LastInputInfo {
        cb_size: u32,
        dw_time: u32,
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetLastInputInfo(info: *mut LastInputInfo) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }
    // cb_size must be filled by the caller so the API knows the struct version;
    // initial dw_time 0 is overwritten by the API if the call succeeds.
    let mut info = LastInputInfo {
        cb_size: std::mem::size_of::<LastInputInfo>() as u32,
        dw_time: 0,
    };
    // SAFETY: info is a valid repr(C) struct; the stack pointer lives for the call.
    let ok = unsafe { GetLastInputInfo(&mut info) };
    // API failed: return None, do not fabricate an idle number.
    if ok == 0 {
        return None;
    }
    // SAFETY: GetTickCount takes no arguments/pointers and only reads the
    // system tick; its result is paired with dw_time from the API.
    Some(idle_secs(unsafe { GetTickCount() }, info.dw_time))
}

#[cfg(not(windows))]
pub fn idle_seconds() -> Option<u64> {
    // Non-Windows has no idle reader: an honest None.
    None
}

/// Power status, UNKNOWN if it cannot be read.
#[cfg(windows)]
pub fn power_status() -> PowerStatus {
    // The repr(C) layout must match Win32 SYSTEM_POWER_STATUS exactly;
    // fields other than ac_line_status are filler so offsets line up.
    #[repr(C)]
    struct SystemPowerStatus {
        ac_line_status: u8,
        battery_flag: u8,
        battery_life_percent: u8,
        system_status_flag: u8,
        battery_life_time: u32,
        battery_full_life_time: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32;
    }
    // Initial unknown sentinel values (255/u32::MAX) follow the
    // Win32 convention, so unfilled leftovers are not read as definite.
    let mut raw = SystemPowerStatus {
        ac_line_status: 255,
        battery_flag: 255,
        battery_life_percent: 255,
        system_status_flag: 0,
        battery_life_time: u32::MAX,
        battery_full_life_time: u32::MAX,
    };
    // SAFETY: raw is a valid repr(C) struct for the duration of the call.
    // API failed: UNKNOWN, which on_battery treats as do not pause.
    if unsafe { GetSystemPowerStatus(&mut raw) } == 0 {
        return PowerStatus::UNKNOWN;
    }
    // Only the AC status drives the decision; battery percent/remaining
    // deliberately play no part in deciding mining.
    map_power(raw.ac_line_status)
}

#[cfg(not(windows))]
pub fn power_status() -> PowerStatus {
    // Non-Windows has no power reader: an honest UNKNOWN.
    PowerStatus::UNKNOWN
}

// ---------- job object: child dies when Tenax dies ----------

/// Windows job object with KILL_ON_JOB_CLOSE: an assigned engine
/// dies too if Tenax dies abruptly (crash/taskkill), instead of becoming
/// an orphan process that keeps mining without a tray. Drop closes the job handle;
/// that close is what kills still-assigned children, so the job must
/// live as long as the engine lives.
#[cfg(windows)]
/// Windows KILL_ON_JOB_CLOSE job object: XMRig dies too if
/// Tenax dies. Invariant: handle is valid while the struct lives.
pub struct JobObject {
    handle: *mut std::ffi::c_void,
}

#[cfg(windows)]
impl JobObject {
    /// Create an instance; display-ready error string, no panic.
    pub fn new() -> Result<Self, String> {
        use std::ffi::c_void;

        // SAFETY invariant: repr(C) layout matches the Win32 job object exactly;
        // do not change field order/types without checking Microsoft's docs.
        #[repr(C)]
        #[derive(Default)]
        struct IoCounters {
            read_operation_count: u64,
            write_operation_count: u64,
            other_operation_count: u64,
            read_transfer_count: u64,
            write_transfer_count: u64,
            other_transfer_count: u64,
        }
        // SAFETY invariant: field order/types match
        // JOBOBJECT_BASIC_LIMIT_INFORMATION exactly; limit_flags is at the offset
        // the kernel reads, so do not reorder.
        #[repr(C)]
        #[derive(Default)]
        struct BasicLimitInformation {
            per_process_user_time_limit: i64,
            per_job_user_time_limit: i64,
            limit_flags: u32,
            minimum_working_set_size: usize,
            maximum_working_set_size: usize,
            active_process_limit: u32,
            affinity: usize,
            priority_class: u32,
            scheduling_class: u32,
        }
        // SAFETY invariant: the extended struct starts with basic, then
        // counters and memory limits, exactly its Win32 layout.
        #[repr(C)]
        #[derive(Default)]
        struct ExtendedLimitInformation {
            basic: BasicLimitInformation,
            io: IoCounters,
            process_memory_limit: usize,
            job_memory_limit: usize,
            peak_process_memory_used: usize,
            peak_job_memory_used: usize,
        }

        // kernel32 FFI declarations must match the Win32 signatures exactly:
        // handles as opaque pointers, BOOL status as i32.
        #[link(name = "kernel32")]
        extern "system" {
            fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> *mut c_void;
            fn SetInformationJobObject(
                job: *mut c_void,
                class: u32,
                info: *mut c_void,
                length: u32,
            ) -> i32;
            fn CloseHandle(handle: *mut c_void) -> i32;
            fn GetLastError() -> u32;
        }
        // Info-class constant and kill-on-close flag from Win32;
        // a wrong value means the installed limit is not the intended one.
        const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
        const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

        // SAFETY: null attributes and name mean an anonymous job with
        // default security; no pointer needs to stay alive.
        let handle = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
        // A null handle means failure; GetLastError is read immediately
        // before another call overwrites this thread's error code.
        // SAFETY: GetLastError takes no arguments and only reads the error.
        if handle.is_null() {
            return Err(format!("CreateJobObjectW failed: {}", unsafe {
                GetLastError()
            }));
        }
        // All other limits at zero mean unlimited; the only
        // requested behavior is kill when the job handle closes.
        let mut info = ExtendedLimitInformation::default();
        info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the job handle is valid from CreateJobObjectW and info
        // lives for the call; its length is the exact struct size.
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                &mut info as *mut _ as *mut c_void,
                std::mem::size_of::<ExtendedLimitInformation>() as u32,
            )
        };
        // Failing to set the flag means the job protects nothing:
        // save the error code first before CloseHandle overwrites it,
        // then close the handle so it does not leak and report the error.
        // SAFETY: GetLastError/CloseHandle on our own handle
        // that has never been closed, so exactly one close.
        if ok == 0 {
            let code = unsafe { GetLastError() };
            unsafe { CloseHandle(handle) };
            return Err(format!("SetInformationJobObject failed: {code}"));
        }
        // Handle ownership moves to the struct; Drop closes it, and
        // that close is what kills the assigned engine.
        Ok(Self { handle })
    }

    /// Put the engine into the job. Failure = clear error; the caller must
    /// stop the engine, not let it run without a job.
    pub fn assign(&self, child: &std::process::Child) -> Result<(), String> {
        use std::ffi::c_void;
        use std::os::windows::io::AsRawHandle;

        // FFI declarations must match AssignProcessToJobObject and
        // GetLastError from kernel32 exactly.
        #[link(name = "kernel32")]
        extern "system" {
            fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
            fn GetLastError() -> u32;
        }
        // SAFETY: the job handle belongs to the still-live self, and the process
        // handle is borrowed from child for this synchronous call.
        let ok = unsafe { AssignProcessToJobObject(self.handle, child.as_raw_handle()) };
        // Assign failure is reported as an error, not ignored:
        // the caller must stop an engine not bound to the job.
        // SAFETY: GetLastError takes no arguments and is read right after
        // the failed call so its code is not yet overwritten.
        if ok == 0 {
            Err(format!("AssignProcessToJobObject failed: {}", unsafe {
                GetLastError()
            }))
        } else {
            Ok(())
        }
    }
}

#[cfg(windows)]
impl Drop for JobObject {
    fn drop(&mut self) {
        // Closing the job's last handle triggers KILL_ON_JOB_CLOSE.
        // SAFETY: the handle is valid, owned by the struct, and closed only
        // here, exactly once; result ignored because Drop cannot report.
        #[link(name = "kernel32")]
        extern "system" {
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }
        // SAFETY: handle owned by the struct, closed exactly once here.
        unsafe { CloseHandle(self.handle) };
    }
}

/// Honest non-Windows stub: there is no job object, no pretending.
#[cfg(not(windows))]
pub struct JobObject;

#[cfg(not(windows))]
impl JobObject {
    /// Create an instance; display-ready error string, no panic.
    pub fn new() -> Result<Self, String> {
        // Honest stub: explicit error so the caller stops,
        // rather than running without job-object protection.
        Err("job object is only available on Windows".to_owned())
    }

    /// Bind a child process to the job; failure = engine must not run.
    pub fn assign(&self, _child: &std::process::Child) -> Result<(), String> {
        // Same as new: a pretend-successful assign would create
        // an orphan engine without anyone noticing.
        Err("job object is only available on Windows".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_plain_and_wrap() {
        // Plain difference, zero, and a tick that already wrapped past
        // u32::MAX must all yield the correct seconds.
        assert_eq!(idle_secs(10_000, 4_000), 6);
        assert_eq!(idle_secs(4_000, 4_000), 0);
        // Tick wrap: now small, last large near u32::MAX.
        assert_eq!(idle_secs(2_000, u32::MAX - 2_999), 5);
    }

    #[test]
    fn power_mapping() {
        // 0 battery, 1 AC, 255 and foreign values Unknown; only
        // definite battery makes on_battery true.
        assert_eq!(map_power(1).source, PowerSource::Ac);
        assert_eq!(map_power(0).source, PowerSource::Battery);
        assert_eq!(map_power(255), PowerStatus::UNKNOWN);
        assert_eq!(map_power(7).source, PowerSource::Unknown);
        assert!(map_power(0).on_battery());
        assert!(!map_power(1).on_battery());
        assert!(!PowerStatus::UNKNOWN.on_battery());
    }

    #[test]
    fn menu_state_per_supervisor_state() {
        // Each state gives mutually exclusive enables and a
        // matching label, including Running with no readable status.
        let stopped = menu_state(State::Stopped, None);
        assert!(stopped.start_enabled && !stopped.pause_enabled && !stopped.resume_enabled);

        let status = EngineStatus {
            hashrate_hs: Some(1234.6),
            pool: None,
            uptime_secs: None,
        };
        let running = menu_state(State::Running, Some(&status));
        assert!(!running.start_enabled && running.pause_enabled && !running.resume_enabled);
        assert!(running.status_label.contains("1235 H/s"));

        let running_blind = menu_state(State::Running, None);
        assert!(running_blind.status_label.contains("not read yet"));

        let paused = menu_state(State::Paused, None);
        assert!(paused.resume_enabled && !paused.pause_enabled);

        let failed = menu_state(State::Failed, None);
        assert!(failed.start_enabled);
        assert!(failed.status_label.contains("failed"));

        let backoff = menu_state(State::Backoff, None);
        assert!(!backoff.start_enabled && !backoff.pause_enabled && !backoff.resume_enabled);
    }
}
