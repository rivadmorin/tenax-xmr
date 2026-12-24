//! Glue tray <-> runner/platform: satu-satunya tray Tenax.
//! Tanggung jawab: App (state runtime), timer tick hemat, menu klik
//! kanan, tooltip, terjemahkan klik/sinyal jadi Event ke Supervisor.
//! Bukan: policy restart (runner), jendela wizard (window), sinyal OS
//! mentah (platform). Spawn/kill hanya dari Action hasil decide.
//! Dependensi: config, engine, lock, platform, runner, window, winutil.
//! Titik ekstensi: item menu baru = ID + handler Event + menu_state test.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::platform::{self, JobObject, MenuState};
use crate::runner::{self, Action, EngineStatus, Event, State, Supervisor};
use crate::state::Desired;

const API_PORT: u16 = 18080;
/// Timer supervisor 5 dtk cukup: idle/baterai/backoff tidak butuh 2 dtk,
/// XMRig sendiri pause-on-active/battery untuk jeda halus.
const TICK_MS: u32 = 5000;

/// Fetch status tiap 2 tick (10 dtk) dan hanya saat Running: label
/// hashrate tidak butuh TCP+HTTP tiap tick. Murni, ter-test.
fn status_due(tick: u64, state: State) -> bool {
    state == State::Running && tick.is_multiple_of(2)
}

/// Failed boleh coba lagi sesudah cooldown panjang. Murni, ter-test.
fn failed_retry_due(want: bool, failed_secs: Option<u64>) -> bool {
    // 30 menit: cukup lama untuk gangguan pool/OS pulih, tidak loop rapat.
    want && failed_secs.is_some_and(|secs| secs >= 1800)
}

/// Watchdog hanya sesudah tenggang inisialisasi engine. Murni, ter-test.
fn watchdog_due(started_secs: Option<u64>) -> bool {
    // RandomX laptop lambat bisa >5 menit; beri 10 menit sebelum menilai.
    started_secs.is_some_and(|secs| secs >= 600)
}

/// Manual Start/Resume mengabaikan ambang idle, tidak mengabaikan
/// pause baterai atau pause manual. Murni, ter-test.
fn want_mine(
    config: &Config,
    user_paused: bool,
    manual: bool,
    idle_secs: u64,
    on_battery: bool,
) -> bool {
    // Pause manual menang atas segalanya, termasuk Start manual.
    if user_paused {
        return false;
    }
    // Manual: abaikan idle, baterai tetap dihormati bila config minta.
    if manual {
        return !(config.pause_on_battery && on_battery);
    }
    // Non-manual: policy idle/baterai sepenuhnya milik runner.
    runner::should_mine(config, false, idle_secs, on_battery)
}

struct App {
    base: PathBuf,
    config: Config,
    sup: Supervisor,
    child: Option<Child>,
    // Hidup selama tray hidup: drop job membunuh engine yatim.
    _job: JobObject,
    _lock: runner::SingleInstance,
    token: String,
    status: Option<EngineStatus>,
    // Keinginan user persisten; dipulihkan dari tenax.state.
    desired: Desired,
    user_paused: bool,
    manual: bool,
    started_at: Option<Instant>,
    backoff_until: Option<Instant>,
    failed_since: Option<Instant>,
    ticks: u64,
    watchdog: crate::health::Watchdog,
    last_tip: String,
    last_error: Option<String>,
}

impl App {
    /// Buat instance; error string siap tampil, tanpa panik.
    pub fn new(base: &Path) -> Result<Self, String> {
        // Lock dulu: instance kedua gagal sebelum menyentuh config/engine.
        let lock = runner::SingleInstance::acquire(&base.join("tenax.lock"))?;
        // Config rusak dipulihkan dari backup checksum bila tersedia.
        let _ = crate::health::restore_if_corrupt(&base.join("config.toml"), |bytes| {
            std::str::from_utf8(bytes)
                .map(|text| Config::parse(text).is_ok())
                .unwrap_or(false)
        });
        let text = std::fs::read_to_string(base.join("config.toml"))
            .map_err(|e| format!("config.toml tidak terbaca: {e}"))?;
        let config = Config::parse(&text).map_err(|e| e.to_string())?;
        // Validasi pool + fingerprint sebelum runtime.json ditulis.
        runner::validate_pools(&config)?;
        runner::validate_fingerprint(&config.tls_fingerprint)?;
        // Token acak per jalan: API lokal engine tak bisa ditebak proses lain.
        let token = runner::random_token()?;
        runner::write_runtime_config(
            &base.join("engine/runtime.json"),
            &crate::engine::xmrig_config_json(&config, API_PORT, &token),
        )?;
        // Desired terakhir menentukan mining sendiri atau tetap jeda.
        let desired = crate::state::load(base);
        // Backup terakhir valid untuk pemulihan crash/file rusak.
        let _ = crate::health::backup_file(&base.join("config.toml"));
        let _ = crate::health::backup_file(&base.join("tenax.state"));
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
            // Paused/Stopped menahan tick sampai Start/Resume manual.
            user_paused: desired.user_paused(),
            manual: false,
            started_at: None,
            backoff_until: None,
            failed_since: None,
            ticks: 0,
            watchdog: crate::health::Watchdog::default(),
            last_tip: String::new(),
            last_error: None,
        })
    }

    /// MenuState terkini untuk digambar tray.
    pub fn menu(&self) -> MenuState {
        platform::menu_state(self.sup.state, self.status.as_ref())
    }

    /// Label tooltip hanya bila berubah: NIM_MODIFY ke Explorer tiap
    /// tick untuk teks yang sama adalah IO sia-sia.
    pub fn tip_if_changed(&mut self) -> Option<String> {
        // Label dasar dari state, lalu pool dan error ditempel bila ada.
        let mut label = self.menu().status_label.into_owned();
        // Pool aktif membantu user memastikan engine nyambung ke mana.
        if let Some(pool) = self.status.as_ref().and_then(|s| s.pool.as_deref()) {
            label.push_str(" — ");
            label.push_str(pool);
        }
        // Error terakhir ikut tampil agar kegagalan tak senyap.
        if let Some(error) = &self.last_error {
            label.push_str(" — ");
            label.push_str(error);
        }
        // Dedup: None berarti pemanggil tak perlu NIM_MODIFY.
        if label == self.last_tip {
            None
        } else {
            self.last_tip.clone_from(&label);
            Some(label)
        }
    }

    // Simpan desired; gagal tulis dicatat, aksi user tetap jalan.
    fn set_desired(&mut self, desired: Desired) {
        self.desired = desired;
        if let Err(e) = crate::state::save(&self.base, desired) {
            self.last_error = Some(e);
        }
    }

    /// Perintah user Start -> Event ke supervisor.
    pub fn on_start(&mut self) {
        crate::health::append_log(&self.base, "start");
        self.set_desired(Desired::Running);
        self.user_paused = false;
        self.manual = true;
        self.handle(Event::Start);
    }

    /// Perintah user Pause; tidak resume sendiri.
    pub fn on_pause(&mut self) {
        crate::health::append_log(&self.base, "pause");
        self.set_desired(Desired::Paused);
        self.user_paused = true;
        self.manual = false;
        self.handle(Event::Pause);
    }

    /// Perintah user Resume -> Event ke supervisor.
    pub fn on_resume(&mut self) {
        self.set_desired(Desired::Running);
        self.user_paused = false;
        self.manual = true;
        self.handle(Event::Resume);
    }

    // Satu pintu Event: decide (policy) terpisah dari apply (efek).
    fn handle(&mut self, event: Event) {
        let action = self.sup.decide(event);
        // Efek gagal = Failed + error disimpan untuk tooltip/menu.
        if let Err(e) = self.apply(action) {
            self.sup.state = State::Failed;
            self.last_error = Some(e);
        }
        // Catat awal Failed sekali untuk half-open; state lain membersihkan.
        if self.sup.state == State::Failed {
            self.failed_since.get_or_insert_with(Instant::now);
        } else {
            self.failed_since = None;
        }
    }

    fn apply(&mut self, action: Action) -> Result<(), String> {
        match action {
            // Supervisor bilang tak ada yang berubah.
            Action::None => Ok(()),
            // Catat deadline saja; tick yang memicu BackoffDone nanti.
            Action::RestartAfter(delay) => {
                // Watchdog restart: engine macet dibunuh dulu.
                if let Some(mut child) = self.child.take() {
                    runner::stop_engine(&mut child, Duration::from_secs(5))?;
                }
                self.status = None;
                self.backoff_until = Some(Instant::now() + delay);
                Ok(())
            }
            // take() agar child tak di-stop dua kali; status basi dibuang.
            Action::Kill => {
                self.backoff_until = None;
                if let Some(mut child) = self.child.take() {
                    runner::stop_engine(&mut child, Duration::from_secs(5))?;
                }
                self.status = None;
                Ok(())
            }
            // Spawn lalu wajib masuk job object sebelum dianggap jalan.
            Action::Spawn => {
                let mut child = runner::spawn_engine(
                    &self.base.join("engine/xmrig.exe"),
                    &self.base.join("engine/runtime.json"),
                    &self.base.join("logs/xmrig.log"),
                )?;
                if let Err(e) = self._job.assign(&child) {
                    // Tanpa job, engine bisa yatim: jangan jalan.
                    let _ = runner::stop_engine(&mut child, Duration::from_secs(5));
                    return Err(e);
                }
                // started_at jadi dasar ran_secs saat engine keluar sendiri.
                self.child = Some(child);
                self.started_at = Some(Instant::now());
                self.backoff_until = None;
                Ok(())
            }
        }
    }

    /// Dipanggil timer tray tiap ~5 detik.
    pub fn tick(&mut self) {
        // wrapping: tick jalan selamanya, overflow tak boleh panik.
        self.ticks = self.ticks.wrapping_add(1);
        // Engine keluar sendiri?
        if let Some(child) = &mut self.child {
            // Poll non-blocking: thread UI tak boleh menunggu engine.
            match child.try_wait() {
                // Keluar sendiri: laporkan lama jalan ke policy restart.
                Ok(Some(_)) => {
                    self.child = None;
                    self.status = None;
                    let ran = self.started_at.map(|t| t.elapsed().as_secs()).unwrap_or(0);
                    self.handle(Event::Exited { ran_secs: ran });
                }
                // Masih jalan: tak ada yang perlu dilakukan.
                Ok(None) => {}
                // Gagal poll dicatat, bukan dianggap engine mati.
                Err(e) => self.last_error = Some(e.to_string()),
            }
        }
        // Backoff habis: serahkan keputusan spawn lagi ke supervisor.
        if self.sup.state == State::Backoff
            && self.backoff_until.is_some_and(|t| Instant::now() >= t)
        {
            self.handle(Event::BackoffDone);
        }

        // Sampel idle/baterai tiap tick; gagal baca idle = anggap aktif.
        let idle = platform::idle_seconds().unwrap_or(0);
        let battery = platform::power_status().on_battery();
        let want = want_mine(&self.config, self.user_paused, self.manual, idle, battery);
        // Circuit breaker half-open: Failed tidak permanen bila user
        // masih ingin mining dan cooldown panjang sudah lewat.
        if self.sup.state == State::Failed
            && failed_retry_due(want, self.failed_since.map(|t| t.elapsed().as_secs()))
        {
            crate::health::append_log(&self.base, "failed half-open retry");
            self.handle(Event::Start);
        }
        // Rekonsiliasi keinginan vs state; transisi lain bukan urusan tick.
        match (want, self.sup.state) {
            // Ingin mining tapi berhenti: mulai.
            (true, State::Stopped) => self.handle(Event::Start),
            // Jeda otomatis boleh resume sendiri; pause manual tidak.
            (true, State::Paused) if !self.user_paused => self.handle(Event::Resume),
            // Tak ingin mining tapi jalan: jeda otomatis.
            (false, State::Running) => {
                // Jeda otomatis (idle/baterai), bukan pause manual:
                // user_paused tetap false supaya resume otomatis jalan.
                self.manual = false;
                self.handle(Event::Pause);
            }
            // Kombinasi lain (mis. Backoff/Failed) dibiarkan ke policy.
            _ => {}
        }

        if status_due(self.ticks, self.sup.state) {
            // shortcut: fetch sinkron timeout 3 dtk di thread UI tiap
            // 10 dtk; localhost normalnya ms, upgrade thread bila freeze.
            // Gagal fetch = None: label lama tak dipertahankan basi.
            self.status = runner::fetch_status(API_PORT, &self.token).ok();
            // Watchdog: API/hashrate macet 5 menit saat seharusnya mining.
            let hashrate = self.status.as_ref().and_then(|s| s.hashrate_hs);
            let started_secs = self.started_at.map(|t| t.elapsed().as_secs());
            if watchdog_due(started_secs) && self.watchdog.observe(want, hashrate) {
                crate::health::append_log(&self.base, "watchdog restart engine");
                self.handle(Event::WatchdogRestart);
            }
        }
        // Heartbeat tiap 12 tick = 60 detik untuk guardian/doctor.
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

    /// Baris jendela status dari data yang sudah ada; tanpa polling baru.
    pub fn status_lines(&self) -> Vec<String> {
        // Label profil/mode bahasa user, bukan nama config mentah.
        let profile = match self.config.profile {
            crate::config::Profile::Eco => "Hemat",
            crate::config::Profile::Balanced => "Seimbang",
            crate::config::Profile::Max => "Maksimal",
        };
        let mode = match self.config.mode {
            crate::config::Mode::Always => "Selalu",
            crate::config::Mode::Idle => "Saat idle",
        };
        // Pool dari API bila terbaca, else pool config yang dituju.
        let pool = self
            .status
            .as_ref()
            .and_then(|s| s.pool.clone())
            .unwrap_or_else(|| self.config.pool.clone());
        // Susun baris tetap urutannya agar refresh tak melompat.
        let mut lines = vec![
            self.menu().status_label.into_owned(),
            format!(
                "Hashrate: {}",
                crate::window::format_hashrate(self.status.as_ref().and_then(|s| s.hashrate_hs))
            ),
            format!("Profil: {profile}"),
            format!("Mode: {mode}"),
            format!("Pool: {pool}"),
            format!(
                "Uptime engine: {}",
                crate::window::format_uptime(self.status.as_ref().and_then(|s| s.uptime_secs))
            ),
        ];
        // Error terakhir tampil bila ada, sama seperti tooltip.
        if let Some(error) = &self.last_error {
            lines.push(format!("Error: {error}"));
        }
        lines
    }

    /// Exit sengaja (lewat kunci): desired Stopped, reboot tak
    /// menghidupkan mining sampai Start manual berikutnya.
    pub fn exit(&mut self) {
        crate::health::append_log(&self.base, "exit sah");
        self.set_desired(Desired::Stopped);
        self.handle(Event::Stop);
    }

    /// Shutdown/restart Windows: engine stop bersih, desired tak
    /// diubah, jadi login berikutnya mining lanjut seperti semula.
    pub fn on_session_end(&mut self) {
        // Tulis ulang desired yang sama: file pasti sinkron terakhir.
        self.set_desired(self.desired);
        self.handle(Event::Stop);
    }

    /// Bangun dari sleep/hibernate: status lama basi, tick sekarang
    /// juga (engine mati saat sleep terdeteksi + restart policy).
    pub fn on_power_resume(&mut self) {
        self.status = None;
        self.tick();
    }

    /// Toggle autostart dari menu; pemanggil wajib kunci saat off.
    /// Sukses: config ikut disimpan agar self-heal tak melawan user.
    pub fn toggle_autostart(&mut self) -> Result<bool, String> {
        let enable = !self.config.autostart;
        crate::release::set_autostart(enable)?;
        self.config.autostart = enable;
        self.config
            .save(&self.base.join("config.toml"))
            .map_err(|e| e.to_string())?;
        Ok(enable)
    }

    /// Autostart config nyala tapi task/registry hilang (dihapus
    /// manual): pasang lagi. Dipanggil sekali saat tray mulai.
    pub fn heal_autostart(&mut self) {
        if self.config.autostart {
            if let Err(e) = crate::release::set_autostart(true) {
                self.last_error = Some(e);
            }
        }
    }
}

#[cfg(windows)]
pub fn run() -> Result<(), String> {
    windows::run()
}

#[cfg(not(windows))]
pub fn run() -> Result<(), String> {
    Err("tray Tenax hanya tersedia di Windows".to_owned())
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

    // Pesan jendela/callback tray (WM_TRAYICON = WM_APP+1).
    const WM_DESTROY: u32 = 0x0002;
    const WM_TIMER: u32 = 0x0113;
    const WM_COMMAND: u32 = 0x0111;
    const WM_TRAYICON: u32 = 0x8001;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CONTEXTMENU: u32 = 0x007b;
    // Sesi Windows berakhir (shutdown/restart/logoff).
    const WM_QUERYENDSESSION: u32 = 0x0011;
    const WM_ENDSESSION: u32 = 0x0016;
    // Perubahan daya: sleep/hibernate dan bangun darinya.
    const WM_POWERBROADCAST: u32 = 0x0218;
    const PBT_APMRESUMESUSPEND: usize = 0x0007;
    const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
    // Operasi + flag Shell_NotifyIconW.
    const NIM_ADD: u32 = 0x0000;
    const NIM_MODIFY: u32 = 0x0001;
    const NIM_DELETE: u32 = 0x0002;
    const NIF_MESSAGE: u32 = 0x0001;
    const NIF_ICON: u32 = 0x0002;
    const NIF_TIP: u32 = 0x0004;
    // Flag item menu popup.
    const MF_STRING: u32 = 0x0000;
    const MF_GRAYED: u32 = 0x0001;
    const MF_SEPARATOR: u32 = 0x0800;
    const MF_CHECKED: u32 = 0x0008;
    // TrackPopupMenu mengembalikan ID terpilih, bukan WM_COMMAND.
    const TPM_RETURNCMD: u32 = 0x0100;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    // ID perintah menu; status hanya label, tak bisa diklik.
    const ID_STATUS: usize = 1001;
    const ID_STATUS_OPEN: usize = 1011;
    const ID_EXIT: usize = 1002;
    const ID_START: usize = 1003;
    const ID_PAUSE: usize = 1004;
    const ID_RESUME: usize = 1005;
    const ID_AUTOSTART: usize = 1006;
    const TIMER_ID: usize = 1;

    // wnd_proc tak bawa konteks: App disimpan thread-local thread UI.
    thread_local! {
        static APP: RefCell<Option<App>> = const { RefCell::new(None) };
        // ID pesan TaskbarCreated (Explorer restart) + ikon tray.
        static TASKBAR_CREATED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        static TRAY_ICON: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    // SAFETY invariant: struct repr(C) persis layout Win32; string
    // wide() harus hidup selama pointer dipakai call FFI.
    // Kelas jendela tersembunyi penerima pesan tray.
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
    // Koordinat kursor untuk posisi menu popup.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: i32,
        y: i32,
    }
    // Pesan dari antrean message loop.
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
    // GUID ikon tray; nol = identifikasi lewat hwnd+uid saja.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    // Data ikon tray untuk Shell_NotifyIconW.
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

    // SAFETY: semua FFI di bawah wajib pointer valid + string wide()
    // hidup selama call; handle dari OS dicek null sebelum dipakai.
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
    // shell32: ikon tray saja.
    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
    }
    // kernel32: handle modul proses ini saja.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Hinstance;
    }
    // user32: ID pesan broadcast TaskbarCreated dari Explorer.
    #[link(name = "user32")]
    extern "system" {
        fn RegisterWindowMessageW(name: *const u16) -> u32;
    }

    // Rakit NOTIFYICONDATAW; field tak dipakai di-nol-kan.
    fn notify_data(hwnd: Hwnd, icon: Hicon, tip_text: &str) -> NotifyIconDataW {
        let mut tip = [0u16; 128];
        // Tip maks 127 unit + NUL penutup di slot terakhir.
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

    // Borrow singkat; None sebelum init / sesudah exit, bukan panik.
    fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
        APP.with(|cell| cell.borrow_mut().as_mut().map(f))
    }

    // Gerbang kunci untuk Pause/Exit: lock kosong = izinkan (config
    // lama), terisi wajib password benar. Start/Resume bebas.
    fn unlocked() -> bool {
        // Salin hash keluar borrow: dialog modal tak boleh pegang APP.
        let stored = with_app(|app| app.config.lock.clone()).unwrap_or_default();
        if stored.is_empty() {
            return true;
        }
        // Batal/salah = tolak + pesan; benar = lanjut aksi.
        match crate::window::prompt_password("Tenax terkunci") {
            Some(password) if crate::lock::verify(&stored, &password) => true,
            _ => {
                // SAFETY: wide() hidup selama MessageBoxW.
                unsafe {
                    let text = wide("Password salah. Aksi ditolak.");
                    let caption = wide("Tenax");
                    MessageBoxW(null_mut(), text.as_ptr(), caption.as_ptr(), 0x10);
                }
                false
            }
        }
    }

    // SAFETY: hwnd jendela tray valid milik thread ini.
    unsafe fn update_tip(hwnd: Hwnd) {
        // Hanya bila label berubah; flag TIP saja agar ikon tak tertimpa.
        if let Some(Some(label)) = with_app(|app| app.tip_if_changed()) {
            let mut data = notify_data(hwnd, null_mut(), &label);
            data.u_flags = NIF_TIP;
            Shell_NotifyIconW(NIM_MODIFY, &mut data);
        }
    }

    // Buka jendela status; refresh membaca App, tanpa polling baru
    // (fetch API tetap ritme tick tray yang sudah ada).
    fn open_status() {
        crate::window::show_status(|| {
            with_app(|app| app.status_lines())
                .unwrap_or_else(|| vec!["Tenax — belum siap".to_owned()])
        });
    }

    // SAFETY: hwnd valid; menu dibuat + dihancurkan di fungsi ini.
    unsafe fn show_menu(hwnd: Hwnd) {
        // Tanpa App (belum init/sudah exit) tak ada menu yang masuk akal.
        let Some((menu_state, autostart)) = with_app(|app| (app.menu(), app.config.autostart))
        else {
            return;
        };
        let menu = CreatePopupMenu();
        // Gagal buat menu: diam, tray tetap hidup.
        if menu.is_null() {
            return;
        }
        // wide() hidup selama AppendMenuW membaca pointer-nya.
        let item = |flags: u32, id: usize, label: &str| {
            let text = wide(label);
            AppendMenuW(menu, flags, id, text.as_ptr());
        };
        // Status di atas: label keadaan + item buka jendela status.
        item(MF_STRING | MF_GRAYED, ID_STATUS, &menu_state.status_label);
        item(MF_STRING, ID_STATUS_OPEN, "Status...");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        // Aksi tak relevan di-gray, bukan disembunyikan: menu stabil.
        let flag = |enabled: bool| {
            if enabled {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            }
        };
        // Start/Pause/Resume mengikuti state supervisor terkini.
        item(flag(menu_state.start_enabled), ID_START, "Start");
        item(flag(menu_state.pause_enabled), ID_PAUSE, "Pause");
        item(flag(menu_state.resume_enabled), ID_RESUME, "Resume");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        // Autostart tercentang = persisten setelah login; mematikan
        // lewat handler wajib kunci, menyalakan bebas.
        let autostart_flag = if autostart {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        item(autostart_flag, ID_AUTOSTART, "Autostart setelah login");
        // Exit selalu aktif: user harus selalu bisa keluar.
        item(MF_STRING, ID_EXIT, "Exit");

        // Menu muncul di kursor; foreground wajib agar klik luar menutup.
        let mut point = Point { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        // Blocking sampai user memilih/menutup; hasil = ID perintah.
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            null(),
        );
        // Menu sekali pakai: hancurkan sebelum aksi dijalankan.
        DestroyMenu(menu);
        // Terjemahkan ID menu jadi perintah App; 0 = menu dibatalkan.
        match command as usize {
            // Status bebas kunci: hanya membaca, tak mengubah apa pun.
            id if id == ID_STATUS_OPEN => open_status(),
            ID_START => {
                with_app(|app| app.on_start());
            }
            // Pause mematikan mining: wajib kunci bila terpasang.
            ID_PAUSE => {
                if unlocked() {
                    with_app(|app| app.on_pause());
                }
            }
            ID_RESUME => {
                with_app(|app| app.on_resume());
            }
            // Matikan autostart = aksi persisten, wajib kunci;
            // nyalakan bebas. Gagal tampil sebagai error tooltip.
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
            // Exit wajib kunci; lolos baru DestroyWindow bersih-bersih.
            ID_EXIT if unlocked() => {
                DestroyWindow(hwnd);
            }
            _ => {}
        }
        // Aksi bisa mengubah label: segarkan tooltip seketika.
        update_tip(hwnd);
    }

    // SAFETY: dipanggil OS di thread UI; hwnd/msg dari antrean valid.
    unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> isize {
        match msg {
            // Tick supervisor + tooltip; return 0 = pesan ditangani.
            WM_TIMER => {
                with_app(|app| app.tick());
                update_tip(hwnd);
                0
            }
            // Klik ikon tray: l berisi pesan mouse aslinya.
            WM_TRAYICON => {
                match l as u32 {
                    // Klik kanan / tombol menu keyboard membuka menu.
                    WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                    // Klik kiri (tunggal/ganda): jendela status.
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => open_status(),
                    _ => {}
                }
                0
            }
            // Jalur Exit alternatif selain hasil TrackPopupMenu.
            WM_COMMAND if w == ID_EXIT => {
                // Jalur alternatif sama-sama lewat gerbang kunci.
                if unlocked() {
                    DestroyWindow(hwnd);
                }
                0
            }
            // Shutdown ditanya: jawab boleh, bersih-bersih di ENDSESSION.
            WM_QUERYENDSESSION => 1,
            // Sesi benar-benar berakhir: stop bersih, desired tetap,
            // login berikut mining lanjut. w=0 berarti batal shutdown.
            WM_ENDSESSION => {
                if w != 0 {
                    with_app(|app| app.on_session_end());
                }
                0
            }
            // Bangun dari sleep/hibernate: rekonsiliasi seketika,
            // tak menunggu tick 5 detik berikutnya.
            WM_POWERBROADCAST => {
                if w == PBT_APMRESUMESUSPEND || w == PBT_APMRESUMEAUTOMATIC {
                    with_app(|app| app.on_power_resume());
                    update_tip(hwnd);
                }
                1
            }
            // Explorer restart: ikon tray hilang, pasang lagi.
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
            // Urutan keluar: timer mati, engine stop, ikon hapus, quit.
            WM_DESTROY => {
                KillTimer(hwnd, TIMER_ID);
                with_app(|app| app.exit());
                let mut data = notify_data(hwnd, null_mut(), "");
                data.u_flags = 0;
                Shell_NotifyIconW(NIM_DELETE, &mut data);
                PostQuitMessage(0);
                0
            }
            // Pesan lain: perilaku bawaan Windows.
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }

    /// Jalankan tray sampai Exit; error string siap tampil.
    pub fn run() -> Result<(), String> {
        // Folder exe = folder config/engine; fallback folder kerja.
        let base: PathBuf = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        // App dibuat sebelum jendela: gagal init tak tinggalkan ikon yatim.
        let app = match App::new(&base) {
            Ok(app) => app,
            Err(e) => {
                // Tray tanpa konsol: error harus terlihat, bukan eprintln.
                unsafe {
                    let text = wide(&e);
                    let caption = wide("Tenax");
                    MessageBoxW(null_mut(), text.as_ptr(), caption.as_ptr(), 0x10);
                }
                return Err(e);
            }
        };
        // Simpan ke thread-local agar wnd_proc bisa mengaksesnya.
        APP.with(|cell| *cell.borrow_mut() = Some(app));

        // SAFETY: handle dicek null; string wide() hidup selama call FFI.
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
            // Tanpa kelas terdaftar jendela tak bisa dibuat.
            if RegisterClassW(&class) == 0 {
                return Err("gagal mendaftarkan jendela tray Windows".to_owned());
            }
            let title = wide("Tenax");
            // Jendela tersembunyi (style/ukuran 0): hanya penerima pesan.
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
            // Gagal buat jendela: berhenti sebelum ikon/timer dipasang.
            if hwnd.is_null() {
                return Err("gagal membuat jendela tray Windows".to_owned());
            }
            // Self-heal autostart: config nyala, task hilang = pasang.
            with_app(|app| app.heal_autostart());
            // Dengarkan TaskbarCreated agar ikon pulih saat Explorer mati.
            let taskbar_name = wide("TaskbarCreated");
            TASKBAR_CREATED.with(|c| c.set(RegisterWindowMessageW(taskbar_name.as_ptr())));
            // 32512 = IDI_APPLICATION, ikon bawaan Windows.
            let icon = LoadIconW(null_mut(), 32512usize as *const u16);
            TRAY_ICON.with(|c| c.set(icon as usize));
            // Tooltip awal dari state; fallback nama aplikasi.
            let label = with_app(|app| app.tip_if_changed())
                .flatten()
                .unwrap_or_else(|| "Tenax".to_owned());
            let mut data = notify_data(hwnd, icon, &label);
            // Gagal tambah ikon: hancurkan jendela, jangan jalan buta.
            if Shell_NotifyIconW(NIM_ADD, &mut data) == 0 {
                DestroyWindow(hwnd);
                return Err("gagal menambahkan ikon tray Windows".to_owned());
            }
            // Timer tick + tick perdana: tak menunggu 5 detik pertama.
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
            // Message loop sampai PostQuitMessage dari WM_DESTROY.
            loop {
                let result = GetMessageW(&mut msg, null_mut(), 0, 0);
                // -1 = error GetMessageW, bukan quit.
                if result == -1 {
                    return Err("message loop tray Windows gagal".to_owned());
                }
                // 0 = WM_QUIT: keluar loop dengan bersih.
                if result == 0 {
                    break;
                }
                // Terjemahkan tombol lalu dispatch ke wnd_proc.
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            // Lepas App (lock/job/engine) setelah loop selesai.
            APP.with(|cell| *cell.borrow_mut() = None);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Mode;

    // Config uji minimal: wallet dummy lolos bentuk, sisanya default.
    fn config() -> Config {
        Config {
            wallet: "4".repeat(95),
            ..Config::default()
        }
    }

    #[test]
    // Manual abaikan idle; baterai + pause manual tetap menang.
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
    // Fetch status hanya tick genap dan hanya saat Running.
    fn status_fetch_every_second_tick_running_only() {
        assert!(!status_due(1, State::Running));
        assert!(status_due(2, State::Running));
        assert!(status_due(4, State::Running));
        assert!(!status_due(2, State::Stopped));
        assert!(!status_due(2, State::Paused));
    }

    #[test]
    // Failed half-open dan tenggang watchdog berbatas jelas.
    fn failed_and_watchdog_gates() {
        assert!(!failed_retry_due(true, Some(1799)));
        assert!(failed_retry_due(true, Some(1800)));
        assert!(!failed_retry_due(false, Some(9999)));
        assert!(!watchdog_due(Some(599)));
        assert!(watchdog_due(Some(600)));
        assert!(!watchdog_due(None));
    }
}
