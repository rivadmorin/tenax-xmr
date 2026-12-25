//! Tray glue <-> runner/platform: the only Tenax tray.
//! Responsibilities: App (runtime state), frugal tick timer, right-click
//! menu, tooltip, translating clicks/signals into Events for the Supervisor.
//! Not: restart policy (runner), wizard window (window), raw OS
//! signals (platform). Spawn/kill only from Actions returned by decide.
//! Dependencies: config, engine, lock, platform, runner, window, winutil.
//! Extension point: new menu item = ID + Event handler + menu_state test.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::platform::{self, JobObject, MenuState};
use crate::runner::{self, Action, EngineStatus, Event, State, Supervisor};
use crate::state::Desired;

const API_PORT: u16 = 18080;
/// A 5s supervisor timer is enough: idle/battery/backoff do not need 2s,
/// XMRig itself does pause-on-active/battery for fine-grained pauses.
const TICK_MS: u32 = 5000;

/// Fetch status every 2 ticks (10s) and only while Running: the
/// hashrate label does not need TCP+HTTP every tick. Pure, tested.
fn status_due(tick: u64, state: State) -> bool {
    state == State::Running && tick.is_multiple_of(2)
}

/// Failed may retry after a long cooldown. Pure, tested.
fn failed_retry_due(want: bool, failed_secs: Option<u64>) -> bool {
    // 30 minutes: long enough for pool/OS trouble to recover, no tight loop.
    want && failed_secs.is_some_and(|secs| secs >= 1800)
}

/// Watchdog only after the engine initialization grace period. Pure, tested.
fn watchdog_due(started_secs: Option<u64>) -> bool {
    // RandomX on a slow laptop can take >5 minutes; allow 10 before judging.
    started_secs.is_some_and(|secs| secs >= 600)
}

/// Manual Start/Resume ignores the idle threshold, does not ignore
/// battery pause or manual pause. Pure, tested.
fn want_mine(
    config: &Config,
    user_paused: bool,
    manual: bool,
    idle_secs: u64,
    on_battery: bool,
) -> bool {
    // Manual pause wins over everything, including manual Start.
    if user_paused {
        return false;
    }
    // Manual: ignore idle, battery still respected if config asks.
    if manual {
        return !(config.pause_on_battery && on_battery);
    }
    // Non-manual: idle/battery policy belongs entirely to the runner.
    runner::should_mine(config, false, idle_secs, on_battery)
}

struct App {
    base: PathBuf,
    config: Config,
    sup: Supervisor,
    child: Option<Child>,
    // Lives as long as the tray lives: dropping the job kills an orphaned engine.
    _job: JobObject,
    _lock: runner::SingleInstance,
    token: String,
    status: Option<EngineStatus>,
    // Persistent user desire; restored from tenax.state.
    desired: Desired,
    user_paused: bool,
    manual: bool,
    started_at: Option<Instant>,
    backoff_until: Option<Instant>,
    failed_since: Option<Instant>,
    exiting: bool,
    ticks: u64,
    watchdog: crate::health::Watchdog,
    last_tip: String,
    last_error: Option<String>,
}

impl App {
    /// Create an instance; error string is display-ready, no panics.
    pub fn new(base: &Path) -> Result<Self, String> {
        // Lock first: a second instance fails before touching config/engine.
        let lock = runner::SingleInstance::acquire(&base.join(crate::paths::LOCK))?;
        // A corrupt config is restored from the checksum backup if available.
        let _ = crate::health::restore_if_corrupt(&base.join(crate::paths::CONFIG), |bytes| {
            std::str::from_utf8(bytes)
                .map(|text| Config::parse(text).is_ok())
                .unwrap_or(false)
        });
        let text = std::fs::read_to_string(base.join(crate::paths::CONFIG))
            .map_err(|e| format!("config.toml could not be read: {e}"))?;
        let config = Config::parse(&text).map_err(|e| e.to_string())?;
        // Validate pools + fingerprint before runtime.json is written.
        runner::validate_pools(&config)?;
        runner::validate_fingerprint(&config.tls_fingerprint)?;
        // Random token per run: other processes cannot guess the engine's local API.
        let token = runner::random_token()?;
        runner::write_runtime_config(
            &base.join("engine/runtime.json"),
            &crate::engine::xmrig_config_json(&config, API_PORT, &token),
        )?;
        // Corrupt state restores from the checksum backup if valid.
        let _ = crate::health::restore_if_corrupt(&base.join(crate::paths::STATE), |bytes| {
            std::str::from_utf8(bytes)
                .map(|text| crate::state::Desired::parse_strict(text).is_some())
                .unwrap_or(false)
        });
        // The last Desired decides whether mining starts on its own or stays paused.
        let desired = crate::state::load(base);
        // Last valid backup for crash/corrupt-file recovery.
        let _ = crate::health::backup_file(&base.join(crate::paths::CONFIG));
        let _ = crate::health::backup_file(&base.join(crate::paths::STATE));
        crate::health::append_log(base, "tray start");
        Ok(Self {
            base: base.to_path_buf(),
            config,
            sup: Supervisor::new(runner::RestartPolicy::default()),
            child: None,
            _job: JobObject::new()?,
            _lock: lock,
            token,
            status: None,
            desired,
            // Paused/Stopped hold the tick until a manual Start/Resume.
            user_paused: desired.user_paused(),
            manual: false,
            started_at: None,
            backoff_until: None,
            failed_since: None,
            exiting: false,
            ticks: 0,
            watchdog: crate::health::Watchdog::default(),
            last_tip: String::new(),
            last_error: None,
        })
    }

    /// Latest MenuState for the tray to draw.
    pub fn menu(&self) -> MenuState {
        platform::menu_state(self.sup.state, self.status.as_ref())
    }

    /// Tooltip label only when changed: NIM_MODIFY to Explorer every
    /// tick for the same text is wasted IO.
    pub fn tip_if_changed(&mut self) -> Option<String> {
        // Base label from state, then pool and error appended if present.
        let mut label = self.menu().status_label.into_owned();
        // The active pool helps the user confirm where the engine is connected.
        if let Some(pool) = self.status.as_ref().and_then(|s| s.pool.as_deref()) {
            label.push_str(" — ");
            label.push_str(pool);
        }
        // The last error is shown too so failures are not silent.
        if let Some(error) = &self.last_error {
            label.push_str(" — ");
            label.push_str(error);
        }
        // Dedup: None means the caller does not need NIM_MODIFY.
        if label == self.last_tip {
            None
        } else {
            self.last_tip.clone_from(&label);
            Some(label)
        }
    }

    // Save desired; a write failure is recorded, the user action still proceeds.
    fn set_desired(&mut self, desired: Desired) {
        self.desired = desired;
        if let Err(e) = crate::state::save(&self.base, desired) {
            self.last_error = Some(e);
        } else {
            // Fresh backup on every change: never restore a stale desire.
            let _ = crate::health::backup_file(&self.base.join(crate::paths::STATE));
        }
    }

    /// User Start command -> Event to the supervisor.
    pub fn on_start(&mut self) {
        crate::health::append_log(&self.base, "start");
        self.set_desired(Desired::Running);
        self.user_paused = false;
        self.manual = true;
        self.handle(Event::Start);
    }

    /// User Pause command; does not resume on its own.
    pub fn on_pause(&mut self) {
        crate::health::append_log(&self.base, "pause");
        self.set_desired(Desired::Paused);
        self.user_paused = true;
        self.manual = false;
        self.handle(Event::Pause);
    }

    /// User Resume command -> Event to the supervisor.
    pub fn on_resume(&mut self) {
        self.set_desired(Desired::Running);
        self.user_paused = false;
        self.manual = true;
        self.handle(Event::Resume);
    }

    // Single Event entry point: decide (policy) separate from apply (effects).
    fn handle(&mut self, event: Event) {
        let action = self.sup.decide(event);
        // Failed effect = Failed + error stored for tooltip/menu.
        if let Err(e) = self.apply(action) {
            self.sup.state = State::Failed;
            self.last_error = Some(e);
        }
        // Record the start of Failed once for half-open; other states clear it.
        if self.sup.state == State::Failed {
            self.failed_since.get_or_insert_with(Instant::now);
        } else {
            self.failed_since = None;
        }
    }

    fn apply(&mut self, action: Action) -> Result<(), String> {
        match action {
            // Supervisor says nothing changes.
            Action::None => Ok(()),
            // Only record the deadline; the tick triggers BackoffDone later.
            Action::RestartAfter(delay) => {
                // Watchdog restart: the stuck engine is killed first.
                if let Some(mut child) = self.child.take() {
                    runner::stop_engine(&mut child, Duration::from_secs(5))?;
                }
                self.status = None;
                self.backoff_until = Some(Instant::now() + delay);
                Ok(())
            }
            // take() so the child is not stopped twice; stale status is discarded.
            Action::Kill => {
                self.backoff_until = None;
                if let Some(mut child) = self.child.take() {
                    runner::stop_engine(&mut child, Duration::from_secs(5))?;
                }
                self.status = None;
                Ok(())
            }
            // Spawn, then it must enter the job object before it counts as running.
            Action::Spawn => {
                let mut child = runner::spawn_engine(
                    &self.base.join("engine/xmrig.exe"),
                    &self.base.join("engine/runtime.json"),
                    &self.base.join("logs/xmrig.log"),
                )?;
                if let Err(e) = self._job.assign(&child) {
                    // Without the job, the engine could be orphaned: do not run.
                    let _ = runner::stop_engine(&mut child, Duration::from_secs(5));
                    return Err(e);
                }
                // started_at is the basis for ran_secs when the engine exits on its own.
                self.child = Some(child);
                self.started_at = Some(Instant::now());
                self.backoff_until = None;
                Ok(())
            }
        }
    }

    /// Called by the tray timer every ~5 seconds.
    pub fn tick(&mut self) {
        // wrapping: ticks run forever, overflow must not panic.
        self.ticks = self.ticks.wrapping_add(1);
        // Did the engine exit on its own?
        if let Some(child) = &mut self.child {
            // Non-blocking poll: the UI thread must not wait on the engine.
            match child.try_wait() {
                // Exited on its own: report how long it ran to the restart policy.
                Ok(Some(_)) => {
                    self.child = None;
                    self.status = None;
                    let ran = self.started_at.map(|t| t.elapsed().as_secs()).unwrap_or(0);
                    self.handle(Event::Exited { ran_secs: ran });
                }
                // Still running: nothing to do.
                Ok(None) => {}
                // A failed poll is recorded, not treated as a dead engine.
                Err(e) => self.last_error = Some(e.to_string()),
            }
        }
        // Backoff expired: hand the respawn decision back to the supervisor.
        if self.sup.state == State::Backoff
            && self.backoff_until.is_some_and(|t| Instant::now() >= t)
        {
            self.handle(Event::BackoffDone);
        }

        // Sample idle/battery every tick; failed idle read = assume active.
        let idle = platform::idle_seconds().unwrap_or(0);
        let battery = platform::power_status().on_battery();
        let want = want_mine(&self.config, self.user_paused, self.manual, idle, battery);
        // Circuit breaker half-open: Failed is not permanent if the user
        // still wants to mine and the long cooldown has elapsed.
        if self.sup.state == State::Failed
            && failed_retry_due(want, self.failed_since.map(|t| t.elapsed().as_secs()))
        {
            crate::health::append_log(&self.base, "failed half-open retry");
            // Reset the cooldown before retrying: a failed retry waits
            // another full cooldown instead of retrying every tick.
            self.failed_since = Some(Instant::now());
            self.handle(Event::Start);
        }
        // Reconcile desire vs state; other transitions are not the tick's concern.
        match (want, self.sup.state) {
            // Wants to mine but stopped: start.
            (true, State::Stopped) => self.handle(Event::Start),
            // An automatic pause may resume on its own; a manual pause may not.
            (true, State::Paused) if !self.user_paused => self.handle(Event::Resume),
            // Does not want to mine but running: automatic pause.
            (false, State::Running) => {
                // Automatic pause (idle/battery), not a manual pause:
                // user_paused stays false so automatic resume works.
                self.manual = false;
                self.handle(Event::Pause);
            }
            // Other combinations (e.g. Backoff/Failed) are left to policy.
            _ => {}
        }

        if status_due(self.ticks, self.sup.state) {
            // shortcut: synchronous fetch with a 3s timeout on the UI thread every
            // 10s; localhost is normally ms, upgrade to a thread if it freezes.
            // Failed fetch = None: the old label is not kept stale.
            self.status = runner::fetch_status(API_PORT, &self.token).ok();
            // Watchdog: API/hashrate stuck for 5 minutes while it should be mining.
            let hashrate = self.status.as_ref().and_then(|s| s.hashrate_hs);
            let started_secs = self.started_at.map(|t| t.elapsed().as_secs());
            if watchdog_due(started_secs) && self.watchdog.observe(want, hashrate) {
                crate::health::append_log(&self.base, "watchdog restart engine");
                self.handle(Event::WatchdogRestart);
            }
        }
        // Heartbeat every 12 ticks = 60 seconds for guardian/doctor.
        if self.ticks.is_multiple_of(12) {
            crate::health::write_heartbeat(
                &self.base,
                self.desired.as_str(),
                &format!("{:?}", self.sup.state),
                self.status.as_ref().and_then(|s| s.hashrate_hs),
                self.sup.restarts,
            );
        }
    }

    /// Status window lines from data already at hand; no new polling.
    pub fn status_lines(&self) -> Vec<String> {
        // Profile/mode labels in user language, not raw config names.
        let profile = match self.config.profile {
            crate::config::Profile::Eco => "Eco",
            crate::config::Profile::Balanced => "Balanced",
            crate::config::Profile::Max => "Maximum",
            crate::config::Profile::Auto => "Auto",
        };
        let mode = match self.config.mode {
            crate::config::Mode::Always => "Always",
            crate::config::Mode::Idle => "When idle",
        };
        // Pool from the API if readable, else the config pool it targets.
        let pool = self
            .status
            .as_ref()
            .and_then(|s| s.pool.clone())
            .unwrap_or_else(|| self.config.pool.clone());
        // Keep the line order fixed so refreshes do not jump around.
        let mut lines = vec![
            self.menu().status_label.into_owned(),
            format!(
                "Hashrate: {}",
                crate::window::format_hashrate(self.status.as_ref().and_then(|s| s.hashrate_hs))
            ),
            format!("Profile: {profile}"),
            format!("Mode: {mode}"),
            format!("Pool: {pool}"),
            format!(
                "Uptime engine: {}",
                crate::window::format_uptime(self.status.as_ref().and_then(|s| s.uptime_secs))
            ),
        ];
        // The last error is shown if present, same as the tooltip.
        if let Some(error) = &self.last_error {
            lines.push(format!("Error: {error}"));
        }
        lines
    }

    /// Deliberate Exit (through the lock): desired Stopped, a reboot does not
    /// revive mining until the next manual Start.
    pub fn exit(&mut self) {
        self.exiting = true;
        crate::health::append_log(&self.base, "authorized exit");
        self.set_desired(Desired::Stopped);
        self.handle(Event::Stop);
    }

    /// Windows shutdown/restart: engine stops cleanly, desired is not
    /// changed, so at the next login mining continues as before.
    pub fn on_session_end(&mut self) {
        // Rewrite the same desired: the file is guaranteed in sync last.
        self.set_desired(self.desired);
        self.handle(Event::Stop);
    }

    /// Wake from sleep/hibernate: old status is stale, tick right
    /// now too (an engine that died during sleep is detected + restart policy).
    pub fn on_power_resume(&mut self) {
        self.status = None;
        self.tick();
    }

    /// Toggle autostart from the menu; the caller must unlock when turning off.
    /// On success: config is saved too so self-heal does not fight the user.
    pub fn toggle_autostart(&mut self) -> Result<bool, String> {
        let enable = !self.config.autostart;
        crate::release::set_autostart(enable)?;
        self.config.autostart = enable;
        self.config
            .save(&self.base.join(crate::paths::CONFIG))
            .map_err(|e| e.to_string())?;
        Ok(enable)
    }

    /// Autostart config is on but the task/registry entry is gone (deleted
    /// manually): install it again. Called once when the tray starts.
    pub fn heal_autostart(&mut self) {
        if self.config.autostart {
            if let Err(e) = crate::release::set_autostart(true) {
                self.last_error = Some(e);
            }
        }
    }
}

#[cfg(windows)]
pub fn run(scheduled: bool) -> Result<(), String> {
    windows::run(scheduled)
}

#[cfg(not(windows))]
pub fn run(_scheduled: bool) -> Result<(), String> {
    Err("the Tenax tray is only available on Windows".to_owned())
}

#[cfg(windows)]
mod windows {
    use super::App;
    use crate::winutil::wide;
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::ptr::{null, null_mut};

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hicon = *mut c_void;
    type Hmenu = *mut c_void;
    type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

    // Window/tray callback messages (WM_TRAYICON = WM_APP+1).
    const WM_DESTROY: u32 = 0x0002;
    const WM_TIMER: u32 = 0x0113;
    const WM_COMMAND: u32 = 0x0111;
    const WM_TRAYICON: u32 = 0x8001;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CONTEXTMENU: u32 = 0x007b;
    // Windows session ending (shutdown/restart/logoff).
    const WM_QUERYENDSESSION: u32 = 0x0011;
    const WM_ENDSESSION: u32 = 0x0016;
    // Power changes: sleep/hibernate and waking from them.
    const WM_POWERBROADCAST: u32 = 0x0218;
    const PBT_APMRESUMESUSPEND: usize = 0x0007;
    const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
    // Shell_NotifyIconW operations + flags.
    const NIM_ADD: u32 = 0x0000;
    const NIM_MODIFY: u32 = 0x0001;
    const NIM_DELETE: u32 = 0x0002;
    const NIF_MESSAGE: u32 = 0x0001;
    const NIF_ICON: u32 = 0x0002;
    const NIF_TIP: u32 = 0x0004;
    // Popup menu item flags.
    const MF_STRING: u32 = 0x0000;
    const MF_GRAYED: u32 = 0x0001;
    const MF_SEPARATOR: u32 = 0x0800;
    const MF_CHECKED: u32 = 0x0008;
    // TrackPopupMenu returns the chosen ID, not WM_COMMAND.
    const TPM_RETURNCMD: u32 = 0x0100;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    // Menu command IDs; status is only a label, not clickable.
    const ID_STATUS: usize = 1001;
    const ID_STATUS_OPEN: usize = 1011;
    const ID_EXIT: usize = 1002;
    const ID_START: usize = 1003;
    const ID_PAUSE: usize = 1004;
    const ID_RESUME: usize = 1005;
    const ID_AUTOSTART: usize = 1006;
    const ID_GENERATOR: usize = 1007;
    const ID_EXPORT_PROFILE: usize = 1008;
    const TIMER_ID: usize = 1;

    // wnd_proc carries no context: App is stored thread-local on the UI thread.
    thread_local! {
        static APP: RefCell<Option<App>> = const { RefCell::new(None) };
        // TaskbarCreated message ID (Explorer restart) + tray icon.
        static TASKBAR_CREATED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        static TRAY_ICON: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    // SAFETY invariant: repr(C) structs match the Win32 layout exactly; wide()
    // strings must live as long as the pointer is used by the FFI call.
    // Hidden window class receiving tray messages.
    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<WndProc>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Hicon,
        h_cursor: *mut c_void,
        hbr_background: *mut c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }
    // Cursor coordinates for popup menu positioning.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: i32,
        y: i32,
    }
    // Message from the message loop queue.
    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
        l_private: u32,
    }
    // Tray icon GUID; zero = identify via hwnd+uid only.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    // Tray icon data for Shell_NotifyIconW.
    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        hwnd: Hwnd,
        uid: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: Hicon,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: Guid,
        h_balloon_icon: Hicon,
    }

    // SAFETY: all FFI below requires valid pointers + wide() strings
    // alive during the call; OS handles are null-checked before use.
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: Hwnd,
            menu: Hmenu,
            instance: Hinstance,
            param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn PostQuitMessage(code: i32);
        fn LoadIconW(instance: Hinstance, name: *const u16) -> Hicon;
        fn CreatePopupMenu() -> Hmenu;
        fn AppendMenuW(menu: Hmenu, flags: u32, id: usize, text: *const u16) -> i32;
        fn TrackPopupMenu(
            menu: Hmenu,
            flags: u32,
            x: i32,
            y: i32,
            reserved: i32,
            hwnd: Hwnd,
            rect: *const c_void,
        ) -> i32;
        fn DestroyMenu(menu: Hmenu) -> i32;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, kind: u32) -> i32;
        fn SetTimer(hwnd: Hwnd, id: usize, ms: u32, proc_: *mut c_void) -> usize;
        fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
    }
    // shell32: tray icon only.
    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
    }
    // kernel32: this process's module handle only.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Hinstance;
    }
    // user32: TaskbarCreated broadcast message ID from Explorer.
    #[link(name = "user32")]
    extern "system" {
        fn RegisterWindowMessageW(name: *const u16) -> u32;
    }

    // Assemble NOTIFYICONDATAW; unused fields are zeroed.
    fn notify_data(hwnd: Hwnd, icon: Hicon, tip_text: &str) -> NotifyIconDataW {
        let mut tip = [0u16; 128];
        // Tip max 127 units + closing NUL in the last slot.
        for (slot, ch) in tip.iter_mut().zip(tip_text.encode_utf16()).take(127) {
            *slot = ch;
        }
        NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            hwnd,
            uid: 1,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            u_callback_message: WM_TRAYICON,
            h_icon: icon,
            sz_tip: tip,
            dw_state: 0,
            dw_state_mask: 0,
            sz_info: [0; 256],
            u_timeout_or_version: 0,
            sz_info_title: [0; 64],
            dw_info_flags: 0,
            guid_item: Guid {
                data1: 0,
                data2: 0,
                data3: 0,
                data4: [0; 8],
            },
            h_balloon_icon: null_mut(),
        }
    }

    // Short borrow; None before init / after exit, not a panic.
    fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
        APP.with(|cell| cell.borrow_mut().as_mut().map(f))
    }

    // Lock gate for Pause/Exit: empty lock = allow (old
    // config), set lock requires the correct password. Start/Resume are free.
    fn unlocked() -> bool {
        // Copy the hash out of the borrow: a modal dialog must not hold APP.
        let stored = with_app(|app| app.config.lock.clone()).unwrap_or_default();
        if stored.is_empty() {
            return true;
        }
        // Cancel/wrong = deny + message; correct = proceed with the action.
        match crate::window::prompt_password("Tenax locked") {
            Some(password) if crate::lock::verify(&stored, &password) => true,
            _ => {
                // SAFETY: wide() lives for the duration of MessageBoxW.
                unsafe {
                    let text = wide("Incorrect password. Action denied.");
                    let caption = wide("Tenax");
                    MessageBoxW(null_mut(), text.as_ptr(), caption.as_ptr(), 0x10);
                }
                false
            }
        }
    }

    // SAFETY: hwnd is a valid tray window belonging to this thread.
    unsafe fn update_tip(hwnd: Hwnd) {
        // Only if the label changed; TIP flag only so the icon is not overwritten.
        if let Some(Some(label)) = with_app(|app| app.tip_if_changed()) {
            let mut data = notify_data(hwnd, null_mut(), &label);
            data.u_flags = NIF_TIP;
            Shell_NotifyIconW(NIM_MODIFY, &mut data);
        }
    }

    // Open the status window; refresh reads App, with no new polling
    // (API fetch keeps the existing tray tick rhythm).
    // Copy text via clip.exe stdin: no clipboard FFI, no dependency.
    fn copy_to_clipboard(text: &str) {
        use std::io::Write;
        use std::process::{Command, Stdio};
        if let Ok(mut child) = Command::new("clip.exe").stdin(Stdio::piped()).spawn() {
            if let Some(stdin) = child.stdin.as_mut() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
        }
    }

    fn open_status() {
        crate::window::show_status(|| {
            with_app(|app| app.status_lines())
                .unwrap_or_else(|| vec!["Tenax — not ready yet".to_owned()])
        });
    }

    // SAFETY: hwnd is valid; the menu is created + destroyed in this function.
    unsafe fn show_menu(hwnd: Hwnd) {
        // Without App (not yet init/already exited) no menu makes sense.
        let Some((menu_state, autostart)) = with_app(|app| (app.menu(), app.config.autostart))
        else {
            return;
        };
        let menu = CreatePopupMenu();
        // Menu creation failed: stay silent, the tray stays alive.
        if menu.is_null() {
            return;
        }
        // wide() lives while AppendMenuW reads its pointer.
        let item = |flags: u32, id: usize, label: &str| {
            let text = wide(label);
            AppendMenuW(menu, flags, id, text.as_ptr());
        };
        // Status on top: state label + item to open the status window.
        item(MF_STRING | MF_GRAYED, ID_STATUS, &menu_state.status_label);
        item(MF_STRING, ID_STATUS_OPEN, "Status...");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        // Irrelevant actions are grayed, not hidden: the menu stays stable.
        let flag = |enabled: bool| {
            if enabled {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            }
        };
        // Start/Pause/Resume follow the latest supervisor state.
        item(flag(menu_state.start_enabled), ID_START, "Start");
        item(flag(menu_state.pause_enabled), ID_PAUSE, "Pause");
        item(flag(menu_state.resume_enabled), ID_RESUME, "Resume");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        // Autostart checked = persistent after login; turning it off
        // via the handler requires the lock, turning it on is free.
        let autostart_flag = if autostart {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        item(autostart_flag, ID_AUTOSTART, "Autostart after login");
        // One click copies the preconfigured PowerShell installer line.
        item(MF_STRING, ID_GENERATOR, "Copy PowerShell installer");
        item(MF_STRING, ID_EXPORT_PROFILE, "Export profile...");
        // Exit is always enabled: the user must always be able to quit.
        item(MF_STRING, ID_EXIT, "Exit");

        // Menu appears at the cursor; foreground is required so an outside click closes it.
        let mut point = Point { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        // Blocking until the user chooses/closes; result = command ID.
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        // Single-use menu: destroy it before running the action.
        DestroyMenu(menu);
        // Translate the menu ID into an App command; 0 = menu cancelled.
        match command as usize {
            // Status is lock-free: it only reads, changes nothing.
            id if id == ID_STATUS_OPEN => open_status(),
            ID_START => {
                with_app(|app| app.on_start());
            }
            // Pause stops mining: lock required if one is set.
            ID_PAUSE => {
                if unlocked() {
                    with_app(|app| app.on_pause());
                }
            }
            ID_RESUME => {
                with_app(|app| app.on_resume());
            }
            // Turning autostart off = a persistent action, lock required;
            // turning it on is free. Failure shows as a tooltip error.
            ID_AUTOSTART => {
                let turning_off = with_app(|app| app.config.autostart).unwrap_or(false);
                if !turning_off || unlocked() {
                    with_app(|app| {
                        if let Err(e) = app.toggle_autostart() {
                            app.last_error = Some(e);
                        }
                    });
                }
            }
            // Generator is lock-free: it only copies public settings.
            ID_GENERATOR => {
                let line = with_app(|app| crate::generator::powershell_oneliner(&app.config));
                if let Some(line) = line {
                    copy_to_clipboard(&line);
                }
            }
            // Export writes the worker profile beside the exe.
            ID_EXPORT_PROFILE => {
                with_app(|app| {
                    let path = app.base.join(crate::profile::PROFILE_FILE);
                    let text = crate::profile::export(&app.config, "owner-mesh");
                    if let Err(e) = std::fs::write(&path, text) {
                        app.last_error = Some(e.to_string());
                    }
                });
            }
            // Exit requires the lock; only after passing does DestroyWindow clean up.
            ID_EXIT if unlocked() => {
                with_app(|app| app.exit());
                DestroyWindow(hwnd);
            }
            _ => {}
        }
        // The action may change the label: refresh the tooltip immediately.
        update_tip(hwnd);
    }

    // SAFETY: called by the OS on the UI thread; hwnd/msg from the queue are valid.
    unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize {
        match msg {
            // Supervisor tick + tooltip; return 0 = message handled.
            WM_TIMER => {
                with_app(|app| app.tick());
                update_tip(hwnd);
                0
            }
            // Tray icon click: l holds the original mouse message.
            WM_TRAYICON => {
                match l as u32 {
                    // Right click / keyboard menu key opens the menu.
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                    // Left click (single/double): status window.
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => open_status(),
                    _ => {}
                }
                0
            }
            // Alternative Exit path besides the TrackPopupMenu result.
            WM_COMMAND if w == ID_EXIT => {
                // The alternative path goes through the lock gate just the same.
                if unlocked() {
                    with_app(|app| app.exit());
                    DestroyWindow(hwnd);
                }
                0
            }
            // Shutdown is being asked about: answer yes, clean up at ENDSESSION.
            WM_QUERYENDSESSION => 1,
            // Session truly ending: stop cleanly, desired unchanged,
            // next login mining continues. w=0 means the shutdown was cancelled.
            WM_ENDSESSION => {
                if w != 0 {
                    with_app(|app| app.on_session_end());
                }
                0
            }
            // Wake from sleep/hibernate: reconcile immediately,
            // without waiting for the next 5-second tick.
            WM_POWERBROADCAST => {
                if w == PBT_APMRESUMESUSPEND || w == PBT_APMRESUMEAUTOMATIC {
                    with_app(|app| app.on_power_resume());
                    update_tip(hwnd);
                }
                1
            }
            // Explorer restarted: the tray icon is gone, install it again.
            msg if msg != 0 && msg == TASKBAR_CREATED.with(|c| c.get()) => {
                let icon = TRAY_ICON.with(|c| c.get()) as Hicon;
                let label = with_app(|app| {
                    app.last_tip.clear();
                    app.tip_if_changed()
                })
                .flatten()
                .unwrap_or_else(|| "Tenax".to_owned());
                let mut data = notify_data(hwnd, icon, &label);
                Shell_NotifyIconW(NIM_ADD, &mut data);
                0
            }
            // Cleanup: timer off, engine stop, icon removed, quit.
            // Only a lock-verified Exit writes desired Stopped; other
            // destroys (tray icon failure) keep the user's desire.
            WM_DESTROY => {
                KillTimer(hwnd, TIMER_ID);
                with_app(|app| {
                    if !app.exiting {
                        app.on_session_end();
                    }
                });
                let mut data = notify_data(hwnd, null_mut(), "");
                data.u_flags = 0;
                Shell_NotifyIconW(NIM_DELETE, &mut data);
                PostQuitMessage(0);
                0
            }
            // Other messages: default Windows behavior.
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }

    /// Run the tray until Exit; error string is display-ready.
    pub fn run(scheduled: bool) -> Result<(), String> {
        // Exe folder = config/engine folder; fallback is the working folder.
        let base: PathBuf = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        // App is created before the window: a failed init leaves no orphan icon.
        let app = match App::new(&base) {
            Ok(app) => app,
            Err(e) => {
                // Scheduled trigger while the tray already runs: exit
                // silently instead of a MessageBox every 5 minutes.
                if scheduled && e.contains("already running") {
                    return Ok(());
                }
                // Tray has no console: the error must be visible, not eprintln.
                unsafe {
                    let text = wide(&e);
                    let caption = wide("Tenax");
                    MessageBoxW(null_mut(), text.as_ptr(), caption.as_ptr(), 0x10);
                }
                return Err(e);
            }
        };
        // Store it thread-local so wnd_proc can access it.
        APP.with(|cell| *cell.borrow_mut() = Some(app));

        // SAFETY: handles are null-checked; wide() strings live during the FFI call.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class_name = wide("TenaxTrayWindow");
            let class = WndClassW {
                style: 0,
                lpfn_wnd_proc: Some(wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: instance,
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
            };
            // Without a registered class the window cannot be created.
            if RegisterClassW(&class) == 0 {
                return Err("failed to register the Windows tray window".to_owned());
            }
            let title = wide("Tenax");
            // Hidden window (style/size 0): only a message receiver.
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            // Window creation failed: stop before installing icon/timer.
            if hwnd.is_null() {
                return Err("failed to create the Windows tray window".to_owned());
            }
            // Self-heal autostart: config on, task gone = install it.
            with_app(|app| app.heal_autostart());
            // Listen for TaskbarCreated so the icon recovers when Explorer dies.
            let taskbar_name = wide("TaskbarCreated");
            TASKBAR_CREATED.with(|c| c.set(RegisterWindowMessageW(taskbar_name.as_ptr())));
            // 32512 = IDI_APPLICATION, the default Windows icon.
            let icon = LoadIconW(null_mut(), 32512usize as *const u16);
            TRAY_ICON.with(|c| c.set(icon as usize));
            // Initial tooltip from state; fallback is the app name.
            let label = with_app(|app| app.tip_if_changed())
                .flatten()
                .unwrap_or_else(|| "Tenax".to_owned());
            let mut data = notify_data(hwnd, icon, &label);
            // Adding the icon failed: destroy the window, do not run blind.
            if Shell_NotifyIconW(NIM_ADD, &mut data) == 0 {
                DestroyWindow(hwnd);
                return Err("failed to add the Windows tray icon".to_owned());
            }
            // Tick timer + an initial tick: do not wait for the first 5 seconds.
            SetTimer(hwnd, TIMER_ID, super::TICK_MS, null_mut());
            with_app(|app| app.tick());

            let mut msg = Msg {
                hwnd: null_mut(),
                message: 0,
                w_param: 0,
                l_param: 0,
                time: 0,
                pt: Point { x: 0, y: 0 },
                l_private: 0,
            };
            // Message loop until PostQuitMessage from WM_DESTROY.
            loop {
                let result = GetMessageW(&mut msg, null_mut(), 0, 0);
                // -1 = GetMessageW error, not quit.
                if result == -1 {
                    return Err("Windows tray message loop failed".to_owned());
                }
                // 0 = WM_QUIT: exit the loop cleanly.
                if result == 0 {
                    break;
                }
                // Translate keys, then dispatch to wnd_proc.
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            // Release App (lock/job/engine) after the loop finishes.
            APP.with(|cell| *cell.borrow_mut() = None);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Mode;

    // Minimal test config: dummy wallet passes the shape check, the rest defaults.
    fn config() -> Config {
        Config {
            wallet: "4".repeat(95),
            ..Config::default()
        }
    }

    #[test]
    // Manual ignores idle; battery + manual pause still win.
    fn manual_ignores_idle_not_battery_or_pause() {
        let cfg = config(); // Idle 300, pause_on_battery true
        assert!(want_mine(&cfg, false, true, 0, false));
        assert!(!want_mine(&cfg, false, true, 0, true));
        assert!(!want_mine(&cfg, true, true, 9999, false));
        assert!(!want_mine(&cfg, false, false, 0, false));
        let mut always = config();
        always.mode = Mode::Always;
        assert!(want_mine(&always, false, false, 0, false));
    }

    #[test]
    // Status fetch only on even ticks and only while Running.
    fn status_fetch_every_second_tick_running_only() {
        assert!(!status_due(1, State::Running));
        assert!(status_due(2, State::Running));
        assert!(status_due(4, State::Running));
        assert!(!status_due(2, State::Stopped));
        assert!(!status_due(2, State::Paused));
    }

    #[test]
    // Failed half-open and the watchdog grace period have clear bounds.
    fn failed_and_watchdog_gates() {
        assert!(!failed_retry_due(true, Some(1799)));
        assert!(failed_retry_due(true, Some(1800)));
        assert!(!failed_retry_due(false, Some(9999)));
        assert!(!watchdog_due(Some(599)));
        assert!(watchdog_due(Some(600)));
        assert!(!watchdog_due(None));
    }
}
