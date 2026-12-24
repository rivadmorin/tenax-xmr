//! Sinyal OS Windows: idle, baterai, job object, kontrak menu tray.
//! Tanggung jawab: baca sinyal + `menu_state` murni untuk tray.
//! Bukan: keputusan mining (runner::should_mine) atau UI tray itu sendiri.
//! Dependensi: tipe `runner::{State, EngineStatus}`; FFI user32/kernel32.
//! Non-Windows: sinyal unknown/None jujur, bukan karangan.
//! Titik ekstensi: sinyal baru = pembaca FFI + pemetaan murni + test.

use std::borrow::Cow;

use crate::runner::{EngineStatus, State};

// ---------- logika murni ----------

/// Detik idle dari tick GetTickCount/GetLastInputInfo (ms, wrap 32-bit
/// tiap ~49,7 hari). wrapping_sub menangani wrap dengan benar selama
/// idle sebenarnya < 49,7 hari.
fn idle_secs(now_tick_ms: u32, last_input_tick_ms: u32) -> u64 {
    // wrapping_sub membuat selisih tetap benar saat tick 32-bit
    // melompat melewati u32::MAX; hasil ms dibulatkan ke bawah.
    u64::from(now_tick_ms.wrapping_sub(last_input_tick_ms)) / 1000
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Sumber daya terbaca: AC, baterai, atau tidak diketahui.
pub enum PowerSource {
    Ac,
    Battery,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Status daya hasil pemetaan sinyal OS.
pub struct PowerStatus {
    pub source: PowerSource,
}

impl PowerStatus {
    /// Sinyal tidak terbaca; perlakukan sebagai bukan baterai.
    pub const UNKNOWN: Self = Self {
        source: PowerSource::Unknown,
    };

    /// Untuk `runner::should_mine`. Unknown = bukan baterai: desktop tanpa
    /// baterai melaporkan AC, dan XMRig pause-on-battery tetap jadi
    /// pengaman kedua di config engine.
    /// True hanya bila pasti baterai; unknown tidak pause.
    pub fn on_battery(self) -> bool {
        // Perbandingan persis: hanya Battery yang true, Unknown
        // sengaja false agar sinyal gagal tidak menghentikan mining.
        self.source == PowerSource::Battery
    }
}

/// Petakan ACLineStatus mentah: 0 baterai, 1 AC, 255 unknown.
fn map_power(ac_line_status: u8) -> PowerStatus {
    PowerStatus {
        // 0 dan 1 adalah satu-satunya nilai pasti dari Win32;
        // 255 maupun nilai tak dikenal lain menjadi Unknown.
        source: match ac_line_status {
            0 => PowerSource::Battery,
            1 => PowerSource::Ac,
            _ => PowerSource::Unknown,
        },
    }
}

// ---------- kontrak menu tray ----------

/// Keadaan menu tray diturunkan dari state supervisor + status engine.
/// Tray hanya menggambar ini; keputusan tetap di runner::Supervisor.
#[derive(Clone, Debug, Eq, PartialEq)]
/// Kontrak label/enable menu tray, murni dari state+status.
pub struct MenuState {
    pub start_enabled: bool,
    pub pause_enabled: bool,
    pub resume_enabled: bool,
    pub status_label: Cow<'static, str>,
}

/// Bangun MenuState; tanpa I/O, aman dipanggil tiap tick.
pub fn menu_state(state: State, status: Option<&EngineStatus>) -> MenuState {
    // Label mengikuti state supervisor apa adanya; tray tidak
    // menafsirkan ulang keadaan engine di luar kontrak ini.
    let label = match state {
        State::Stopped => Cow::Borrowed("Tenax — berhenti"),
        State::Paused => Cow::Borrowed("Tenax — jeda"),
        State::Backoff => Cow::Borrowed("Tenax — engine crash, restart terjadwal"),
        State::Failed => Cow::Borrowed("Tenax — engine gagal, cek logs/xmrig.log"),
        // Running dengan hashrate terbaca menampilkan angka bulat;
        // tanpa status tetap disebut mining, hanya belum terbaca.
        State::Running => match status.and_then(|s| s.hashrate_hs) {
            Some(hs) => Cow::Owned(format!("Tenax — mining {hs:.0} H/s")),
            None => Cow::Borrowed("Tenax — mining, status belum terbaca"),
        },
    };
    // Enable diturunkan dari satu state yang sama sehingga Start,
    // Pause, dan Resume tidak pernah aktif bersamaan secara keliru.
    MenuState {
        start_enabled: matches!(state, State::Stopped | State::Failed),
        pause_enabled: state == State::Running,
        resume_enabled: state == State::Paused,
        status_label: label,
    }
}

// ---------- pembaca sinyal OS ----------

/// Detik sejak input terakhir, None bila tidak bisa dibaca.
#[cfg(windows)]
pub fn idle_seconds() -> Option<u64> {
    // Layout repr(C) harus persis LASTINPUTINFO Win32: ukuran
    // struct lalu tick input terakhir sebagai keluaran.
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
    // cb_size wajib diisi pemanggil agar API tahu versi struct;
    // dw_time awal 0 akan ditimpa API bila panggilan sukses.
    let mut info = LastInputInfo {
        cb_size: std::mem::size_of::<LastInputInfo>() as u32,
        dw_time: 0,
    };
    // SAFETY: info struct repr(C) valid, pointer stack hidup selama call.
    let ok = unsafe { GetLastInputInfo(&mut info) };
    // API gagal: kembalikan None, jangan karang angka idle.
    if ok == 0 {
        return None;
    }
    // SAFETY: GetTickCount tanpa argumen/pointer, hanya membaca
    // tick sistem; hasilnya dipasangkan dengan dw_time dari API.
    Some(idle_secs(unsafe { GetTickCount() }, info.dw_time))
}

#[cfg(not(windows))]
pub fn idle_seconds() -> Option<u64> {
    // Non-Windows tidak punya pembaca idle: None yang jujur.
    None
}

/// Status daya, UNKNOWN bila tidak bisa dibaca.
#[cfg(windows)]
pub fn power_status() -> PowerStatus {
    // Layout repr(C) harus persis SYSTEM_POWER_STATUS Win32;
    // field selain ac_line_status hanya pengisi agar offset pas.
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
    // Nilai awal sentinel unknown (255/u32::MAX) mengikuti
    // konvensi Win32, supaya sisa tak terisi tidak terbaca pasti.
    let mut raw = SystemPowerStatus {
        ac_line_status: 255,
        battery_flag: 255,
        battery_life_percent: 255,
        system_status_flag: 0,
        battery_life_time: u32::MAX,
        battery_full_life_time: u32::MAX,
    };
    // SAFETY: raw struct repr(C) valid selama call.
    // API gagal: UNKNOWN, yang oleh on_battery berarti tidak pause.
    if unsafe { GetSystemPowerStatus(&mut raw) } == 0 {
        return PowerStatus::UNKNOWN;
    }
    // Hanya status AC yang dipakai keputusan; persen/sisa baterai
    // sengaja tidak ikut menentukan mining.
    map_power(raw.ac_line_status)
}

#[cfg(not(windows))]
pub fn power_status() -> PowerStatus {
    // Non-Windows tidak punya pembaca daya: UNKNOWN yang jujur.
    PowerStatus::UNKNOWN
}

// ---------- job object: anak mati saat Tenax mati ----------

/// Job object Windows dengan KILL_ON_JOB_CLOSE: engine yang di-assign
/// ikut mati bila Tenax mati mendadak (crash/taskkill), tidak jadi
/// proses yatim yang terus mining tanpa tray. Drop menutup handle job;
/// tutup itu yang membunuh anak yang masih ter-assign, jadi job harus
/// hidup selama engine hidup.
#[cfg(windows)]
/// Job object Windows KILL_ON_JOB_CLOSE: XMRig ikut mati bila
/// Tenax mati. Invariant: handle valid selama struct hidup.
pub struct JobObject {
    handle: *mut std::ffi::c_void,
}

#[cfg(windows)]
impl JobObject {
    /// Buat instance; error string siap tampil, tanpa panik.
    pub fn new() -> Result<Self, String> {
        use std::ffi::c_void;

        // SAFETY invariant: layout repr(C) persis Win32 job object;
        // jangan ubah urutan/tipe field tanpa cek dokumentasi Microsoft.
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
        // SAFETY invariant: urutan/tipe field persis
        // JOBOBJECT_BASIC_LIMIT_INFORMATION; limit_flags di offset
        // yang dibaca kernel, jadi jangan disusun ulang.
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
        // SAFETY invariant: struct extended diawali basic lalu
        // counters dan batas memori, persis layout Win32-nya.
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

        // Deklarasi FFI kernel32 harus persis tanda tangan Win32:
        // handle sebagai pointer buram, status BOOL sebagai i32.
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
        // Konstanta kelas info dan flag kill-on-close dari Win32;
        // nilai salah berarti limit yang dipasang bukan yang dimaksud.
        const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
        const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

        // SAFETY: atribut dan nama null berarti job anonim dengan
        // keamanan bawaan; tidak ada pointer yang harus tetap hidup.
        let handle = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
        // Handle null berarti gagal; GetLastError dibaca segera
        // sebelum panggilan lain menimpa kode error thread ini.
        // SAFETY: GetLastError tanpa argumen, hanya membaca error.
        if handle.is_null() {
            return Err(format!("CreateJobObjectW gagal: {}", unsafe {
                GetLastError()
            }));
        }
        // Semua limit lain nol berarti tanpa batas; satu-satunya
        // perilaku yang diminta adalah kill saat handle job ditutup.
        let mut info = ExtendedLimitInformation::default();
        info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: handle job valid dari CreateJobObjectW dan info
        // hidup selama panggilan; panjangnya ukuran struct persis.
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                &mut info as *mut _ as *mut c_void,
                std::mem::size_of::<ExtendedLimitInformation>() as u32,
            )
        };
        // Gagal memasang flag berarti job tidak melindungi apa pun:
        // simpan kode error dulu sebelum CloseHandle menimpanya,
        // lalu tutup handle agar tidak bocor dan laporkan error.
        // SAFETY: GetLastError/CloseHandle pada handle milik sendiri
        // yang belum pernah ditutup, jadi tepat satu kali tutup.
        if ok == 0 {
            let code = unsafe { GetLastError() };
            unsafe { CloseHandle(handle) };
            return Err(format!("SetInformationJobObject gagal: {code}"));
        }
        // Kepemilikan handle berpindah ke struct; Drop yang menutup
        // dan penutupan itulah yang membunuh engine ter-assign.
        Ok(Self { handle })
    }

    /// Masukkan engine ke job. Gagal = error jelas; pemanggil harus
    /// menghentikan engine, bukan membiarkannya jalan tanpa job.
    pub fn assign(&self, child: &std::process::Child) -> Result<(), String> {
        use std::ffi::c_void;
        use std::os::windows::io::AsRawHandle;

        // Deklarasi FFI harus persis AssignProcessToJobObject dan
        // GetLastError dari kernel32.
        #[link(name = "kernel32")]
        extern "system" {
            fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
            fn GetLastError() -> u32;
        }
        // SAFETY: handle job milik self yang masih hidup dan handle
        // proses dipinjam dari child selama panggilan sinkron ini.
        let ok = unsafe { AssignProcessToJobObject(self.handle, child.as_raw_handle()) };
        // Gagal assign dilaporkan sebagai error, bukan diabaikan:
        // pemanggil wajib menghentikan engine yang tak terikat job.
        // SAFETY: GetLastError tanpa argumen, dibaca segera setelah
        // panggilan yang gagal agar kodenya belum tertimpa.
        if ok == 0 {
            Err(format!("AssignProcessToJobObject gagal: {}", unsafe {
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
        // Menutup handle terakhir job memicu KILL_ON_JOB_CLOSE.
        // SAFETY: handle valid milik struct dan hanya ditutup di
        // sini, tepat sekali; hasil abaikan karena Drop tak melapor.
        #[link(name = "kernel32")]
        extern "system" {
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }
        // SAFETY: handle milik struct, ditutup tepat sekali di sini.
        unsafe { CloseHandle(self.handle) };
    }
}

/// Stub non-Windows yang jujur: job object tidak ada, bukan pura-pura.
#[cfg(not(windows))]
pub struct JobObject;

#[cfg(not(windows))]
impl JobObject {
    /// Buat instance; error string siap tampil, tanpa panik.
    pub fn new() -> Result<Self, String> {
        // Stub jujur: error eksplisit agar pemanggil berhenti,
        // bukan jalan tanpa perlindungan job object.
        Err("job object hanya tersedia di Windows".to_owned())
    }

    /// Ikat proses anak ke job; gagal = engine tidak boleh jalan.
    pub fn assign(&self, _child: &std::process::Child) -> Result<(), String> {
        // Sama seperti new: assign pura-pura sukses akan membuat
        // engine yatim tanpa ada yang menyadari.
        Err("job object hanya tersedia di Windows".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_plain_and_wrap() {
        // Selisih biasa, nol, dan tick yang sudah wrap melewati
        // u32::MAX semuanya harus menghasilkan detik yang benar.
        assert_eq!(idle_secs(10_000, 4_000), 6);
        assert_eq!(idle_secs(4_000, 4_000), 0);
        // Tick wrap: now kecil, last besar dekat u32::MAX.
        assert_eq!(idle_secs(2_000, u32::MAX - 2_999), 5);
    }

    #[test]
    fn power_mapping() {
        // 0 baterai, 1 AC, 255 dan nilai asing Unknown; hanya
        // baterai pasti yang membuat on_battery true.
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
        // Tiap state memberi enable yang saling eksklusif dan
        // label yang sesuai, termasuk Running tanpa status terbaca.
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
        assert!(running_blind.status_label.contains("belum terbaca"));

        let paused = menu_state(State::Paused, None);
        assert!(paused.resume_enabled && !paused.pause_enabled);

        let failed = menu_state(State::Failed, None);
        assert!(failed.start_enabled);
        assert!(failed.status_label.contains("gagal"));

        let backoff = menu_state(State::Backoff, None);
        assert!(!backoff.start_enabled && !backoff.pause_enabled && !backoff.resume_enabled);
    }
}
