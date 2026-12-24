//! Runner engine: awasi proses XMRig + status HTTP API lokal.
//! Tanggung jawab: policy murni (Supervisor::decide, should_mine),
//! spawn/stop, restart terbatas, single-instance, token API, parser status.
//! Bukan: isi JSON XMRig (engine), sinyal OS (platform), UI (tray_glue),
//! validasi config (config; di-re-export untuk kompatibilitas).
//! Dependensi: `config`. Logika murni terpisah I/O agar ter-test di CI.
//! Titik ekstensi: event/aksi baru = varian Event/Action + cabang decide
//! + test policy. Jangan spawn/kill di luar Action hasil decide.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use crate::config::{Config, Mode};

/// Re-export kompatibilitas: definisi di `config` (putus siklus modul).
pub use crate::config::{validate_fingerprint, validate_pools};

/// Token API dari RNG OS. Tidak pernah dari waktu/PID/random lemah.
/// Token API 64 hex dari RNG OS. Error bila RNG gagal; jangan
/// fallback ke waktu/PID.
pub fn random_token() -> Result<String, String> {
    // 32 byte acak = 256 bit entropi; hex di bawah hanya pengkodean,
    // bukan sumber keacakan tambahan.
    let mut bytes = [0u8; 32];
    fill_random(&mut bytes)?;
    let mut out = String::with_capacity(64);
    // Tiap byte jadi tepat dua digit hex: nibble tinggi lalu rendah.
    // Invariant unwrap: nibble selalu 0..=15 sehingga radix 16 valid.
    for b in bytes {
        out.push(char::from_digit(u32::from(b >> 4), 16).unwrap());
        out.push(char::from_digit(u32::from(b & 0x0f), 16).unwrap());
    }
    Ok(out)
}

#[cfg(unix)]
fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    // /dev/urandom adalah RNG kernel; read_exact gagal bila byte kurang,
    // jadi token tidak dibuat dari buffer yang setengah terisi.
    let mut file = std::fs::File::open("/dev/urandom").map_err(|e| e.to_string())?;
    file.read_exact(buf).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    // Deklarasi FFI harus persis tanda tangan BCryptGenRandom: pointer
    // dan panjang buffer, flags, lalu status NTSTATUS sebagai i32.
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
    // SAFETY: buf slice valid; null algorithm = RNG sistem preferred.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    // NTSTATUS 0 berarti sukses; selain itu gagal keras tanpa fallback
    // ke sumber acak lemah.
    if status == 0 {
        Ok(())
    } else {
        Err(format!("BCryptGenRandom gagal: {status:#x}"))
    }
}

#[cfg(not(any(unix, windows)))]
fn fill_random(_buf: &mut [u8]) -> Result<(), String> {
    // Platform tak dikenal: gagal tertutup, jangan karang token sendiri.
    Err("RNG OS tidak tersedia di platform ini".to_owned())
}

// ---------- policy murni ----------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Keadaan supervisor engine.
pub enum State {
    Stopped,
    Running,
    Paused,
    Backoff,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Masukan policy: perintah user, sinyal, hasil proses.
pub enum Event {
    Start,
    Pause,
    Resume,
    Stop,
    /// Engine keluar sendiri setelah berjalan `ran_secs` detik.
    Exited {
        ran_secs: u64,
    },
    /// Waktu backoff habis.
    BackoffDone,
    /// Watchdog: engine hidup tapi API/hashrate macet terlalu lama.
    WatchdogRestart,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Keluaran policy; satu-satunya izin spawn/kill/restart.
pub enum Action {
    None,
    Spawn,
    Kill,
    /// Jadwalkan spawn ulang setelah jeda ini.
    RestartAfter(Duration),
}

#[derive(Clone, Copy, Debug)]
/// Batas restart crash agar tidak loop tanpa henti.
pub struct RestartPolicy {
    pub max_restarts: u32,
    /// Jalan selama ini dianggap stabil, hitungan restart direset.
    pub stable_secs: u64,
    pub base_backoff: Duration,
    /// Batas atas backoff eksponensial.
    pub max_backoff: Duration,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        // Default konservatif: 5 restart, dianggap stabil setelah
        // 2 menit, backoff awal 5 detik.
        Self {
            max_restarts: 5,
            stable_secs: 1800,
            base_backoff: Duration::from_secs(5),
            max_backoff: Duration::from_secs(300),
        }
    }
}

#[derive(Clone, Copy, Debug)]
/// Mesin state restart; murni, tanpa I/O proses.
pub struct Supervisor {
    pub state: State,
    pub restarts: u32,
    pub policy: RestartPolicy,
}

impl Supervisor {
    /// Buat instance; error string siap tampil, tanpa panik.
    pub fn new(policy: RestartPolicy) -> Self {
        // Mulai berhenti; spawn hanya lewat Event::Start di decide.
        Self {
            state: State::Stopped,
            restarts: 0,
            policy,
        }
    }

    // Delay restart ke-n: base * 2^(n-1), dibatasi max_backoff.
    fn backoff_delay(&self) -> Duration {
        let shift = self.restarts.saturating_sub(1).min(16);
        let factor = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
        self.policy
            .base_backoff
            .saturating_mul(factor)
            .min(self.policy.max_backoff)
    }

    /// Satu-satunya tempat transisi state diputuskan. Murni, ter-test.
    /// Satu langkah policy: Event masuk, Action keluar.
    pub fn decide(&mut self, event: Event) -> Action {
        match (self.state, event) {
            // Start sah dari berhenti/gagal; riwayat crash lama dibuang
            // agar percobaan manual baru dapat jatah restart penuh.
            (State::Stopped | State::Failed, Event::Start) => {
                self.state = State::Running;
                self.restarts = 0;
                Action::Spawn
            }
            // Pause membunuh engine, tetapi state dibedakan dari Stop
            // agar Resume sah dan Exited susulan akibat kill diabaikan.
            (State::Running, Event::Pause) => {
                self.state = State::Paused;
                Action::Kill
            }
            // Resume adalah start bersih: hitungan crash lama direset.
            (State::Paused, Event::Resume) => {
                self.state = State::Running;
                self.restarts = 0;
                Action::Spawn
            }
            // Stop dari state aktif/backoff. Kill saat Backoff tanpa anak
            // ditoleransi pemanggil karena tidak ada proses untuk dibunuh.
            (State::Running | State::Paused | State::Backoff, Event::Stop) => {
                self.state = State::Stopped;
                Action::Kill
            }
            // Engine keluar sendiri saat Running: satu-satunya jalur
            // crash yang boleh memicu restart otomatis.
            (State::Running, Event::Exited { ran_secs }) => {
                // Jalan cukup lama berarti crash ini bukan loop crash
                // beruntun, jadi jatah restart dipulihkan dulu.
                if ran_secs >= self.policy.stable_secs {
                    self.restarts = 0;
                }
                // Batas dicek sebelum increment agar jumlah restart
                // otomatis tidak pernah melebihi max_restarts.
                if self.restarts >= self.policy.max_restarts {
                    self.state = State::Failed;
                    return Action::None;
                }
                // Masuk Backoff, bukan langsung spawn: beri pool/OS jeda
                // dan hindari restart rapat saat engine langsung mati.
                self.restarts += 1;
                self.state = State::Backoff;
                // Backoff eksponensial terbatas: 5, 10, 20, ... maks 5 menit.
                Action::RestartAfter(self.backoff_delay())
            }
            // Watchdog hanya dari Running; Pause/Stopped tidak dilawan.
            (State::Running, Event::WatchdogRestart) => {
                if self.restarts >= self.policy.max_restarts {
                    self.state = State::Failed;
                    return Action::None;
                }
                self.restarts += 1;
                self.state = State::Backoff;
                Action::RestartAfter(self.backoff_delay())
            }
            // Jeda selesai: satu-satunya jalan keluar Backoff ke spawn.
            (State::Backoff, Event::BackoffDone) => {
                self.state = State::Running;
                Action::Spawn
            }
            // Kombinasi lain tidak sah atau basi (mis. Exited setelah
            // Pause): abaikan, jangan ubah state atau spawn/kill.
            _ => Action::None,
        }
    }
}

/// Keputusan mining dari sinyal OS. Pembaca idle/baterai Win32 memberi
/// makan fungsi ini; logikanya sendiri murni.
/// Keputusan murni boleh mining dari mode/idle/baterai/pause user.
pub fn should_mine(
    config: &Config,
    user_paused: bool,
    idle_observed_secs: u64,
    on_battery: bool,
) -> bool {
    // Prioritas tertinggi: pause manual user mengalahkan semua mode.
    if user_paused {
        return false;
    }
    // Berikutnya baterai, hanya bila user mengaktifkan pause-nya;
    // sinyal unknown sudah dipetakan pemanggil menjadi bukan baterai.
    if config.pause_on_battery && on_battery {
        return false;
    }
    // Terakhir mode: Always langsung boleh, Idle menunggu ambang.
    // Ambang inklusif: idle tepat idle_seconds sudah boleh mining.
    match config.mode {
        Mode::Always => true,
        Mode::Idle => idle_observed_secs >= u64::from(config.idle_seconds),
    }
}

// ---------- single-instance ----------

/// Satu instance per folder aplikasi.
/// Windows: named mutex kernel, dilepas OS saat proses mati/crash,
/// jadi trigger berkala bisa menghidupkan tray lagi tanpa lock basi.
/// Non-Windows: lock file create_new untuk test/CI portabel.
pub struct SingleInstance {
    #[cfg(windows)]
    handle: usize,
    #[cfg(not(windows))]
    path: PathBuf,
}

impl SingleInstance {
    /// Ambil kunci; error bila instance lain memegangnya.
    pub fn acquire(path: &Path) -> Result<Self, String> {
        #[cfg(windows)]
        {
            // Nama mutex dari path kanonik lowercase: ejaan relatif,
            // huruf besar/kecil, dan symlink folder yang sama harus
            // menghasilkan mutex yang sama. Local = sesi user ini.
            let canonical = path
                .parent()
                .and_then(|parent| fs::canonicalize(parent).ok())
                .map(|parent| parent.join("tenax.lock"))
                .unwrap_or_else(|| path.to_path_buf());
            let normalized = canonical.to_string_lossy().to_lowercase();
            let digest = crate::lock::sha256(normalized.as_bytes());
            let mut name = String::from("Local\\Tenax-");
            // 16 byte pertama cukup membedakan folder, nama tetap pendek.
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
            // SAFETY: wide NUL-terminated dan hidup selama panggilan;
            // handle hasil hanya disimpan sebagai usize dan ditutup Drop.
            let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, wide.as_ptr()) };
            if handle.is_null() {
                return Err("gagal membuat mutex single-instance".to_owned());
            }
            // SAFETY: GetLastError dibaca segera sesudah CreateMutexW.
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                // SAFETY: handle baru dari CreateMutexW, belum dipakai lain.
                unsafe { CloseHandle(handle) };
                return Err("Tenax sudah berjalan".to_owned());
            }
            // File PID hanya diagnostik doctor, bukan bukti kepemilikan;
            // kegagalan menulisnya tidak menggagalkan mutex yang sah.
            let _ = fs::write(path, format!("{}\n", std::process::id()));
            Ok(Self {
                handle: handle as usize,
            })
        }
        #[cfg(not(windows))]
        {
            // create_new adalah test-and-set atomik dari OS.
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|_| "Tenax sudah berjalan (lock ada)".to_owned())?;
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
            // SAFETY: handle berasal dari CreateMutexW di acquire dan
            // hanya ditutup sekali di Drop; nol tidak pernah disimpan.
            unsafe { CloseHandle(self.handle as *mut std::ffi::c_void) };
        }
        #[cfg(not(windows))]
        {
            // Lepas lock best-effort; Drop tidak bisa melapor error.
            let _ = fs::remove_file(&self.path);
        }
    }
}

// ---------- I/O proses ----------

/// Tulis config runtime atomik: file sementara lalu rename, supaya XMRig
/// tidak pernah membaca JSON setengah tertulis.
/// Tulis runtime.json (berisi token): folder dibuat bila perlu.
pub fn write_runtime_config(path: &Path, json: &str) -> Result<(), String> {
    // Folder tujuan dibuat dulu; path tanpa parent tidak perlu dibuat.
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // File sementara di folder yang sama agar rename tetap satu
    // filesystem dan pembaca hanya melihat isi lama atau baru utuh.
    let tmp = path.with_extension("json.tmp");
    // Tulis penuh ke tmp dulu, baru rename menimpa tujuan sekaligus.
    fs::write(&tmp, json).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Jalankan xmrig.exe dengan config runtime, log ke file.
pub fn spawn_engine(exe: &Path, runtime_config: &Path, log: &Path) -> Result<Child, String> {
    // Cek awal agar error-nya jelas menyebut engine hilang, bukan
    // error spawn OS yang samar.
    if !exe.exists() {
        return Err(format!("engine tidak ditemukan: {}", exe.display()));
    }
    // Folder log dibuat bila perlu, sama seperti folder config.
    if let Some(parent) = log.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Append, bukan truncate: riwayat crash sebelumnya tetap ada
    // untuk diagnosis setelah restart.
    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| e.to_string())?;
    // Handle kedua dari file yang sama khusus stderr, supaya stdout
    // dan stderr sama-sama masuk satu log tanpa berebut satu handle.
    let log_err = log_file.try_clone().map_err(|e| e.to_string())?;

    // Stdin ditutup (engine tidak membaca konsol) dan kedua stream
    // keluar diarahkan ke log; tidak ada jendela konsol yang ditunggu.
    let mut command = Command::new(exe);
    command
        .arg("--config")
        .arg(runtime_config)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));
    // Khusus Windows: cegah jendela konsol engine berkedip di desktop.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // Child dikembalikan ke pemanggil: kepemilikan proses dan
    // kewajiban stop/wait ada di sana, bukan disembunyikan di sini.
    command.spawn().map_err(|e| e.to_string())
}

/// Stop engine. XMRig tanpa stdin/console tidak punya jalur keluar
/// anggun dari Tenax, jadi menunggu timeout hanya menunda Pause/Exit
/// tanpa hasil: kill lalu wait sampai benar-benar mati. `timeout`
/// dipertahankan agar pemanggil bisa minta tenggang di masa depan.
pub fn stop_engine(child: &mut Child, _timeout: Duration) -> Result<(), String> {
    // Sudah mati sendiri: try_wait sekaligus memanen status keluar,
    // jadi tidak perlu kill yang akan error pada proses selesai.
    if child.try_wait().map_err(|e| e.to_string())?.is_some() {
        return Ok(());
    }
    // Kill lalu wait sampai benar-benar mati dan terpanen, agar
    // pemanggil tidak spawn pengganti selagi proses lama masih hidup.
    child.kill().map_err(|e| e.to_string())?;
    child.wait().map_err(|e| e.to_string())?;
    Ok(())
}

// ---------- status API lokal ----------

#[derive(Clone, Debug, PartialEq)]
/// Ringkasan status dari HTTP API lokal XMRig.
pub struct EngineStatus {
    pub hashrate_hs: Option<f64>,
    pub pool: Option<String>,
    // Uptime engine detik dari summary; None bila tak terbaca.
    pub uptime_secs: Option<u64>,
}

/// Ambil /2/summary XMRig dari 127.0.0.1 saja, dengan Bearer token.
/// Ambil status 127.0.0.1 + token; baca dibatasi 64 KiB.
pub fn fetch_status(port: u16, token: &str) -> Result<EngineStatus, String> {
    // Loopback saja, tidak pernah alamat jaringan: API engine dan
    // tokennya tidak boleh terekspos keluar mesin ini.
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    // Batas baca agar engine macet tidak menggantung tick tray.
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|e| e.to_string())?;
    // Connection: close membuat server menutup stream setelah body,
    // jadi read_to_end punya titik akhir yang jelas.
    let request = format!(
        "GET /2/summary HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    // Batas keras: summary XMRig kecil; respons raksasa = API salah/rusak,
    // jangan biarkan read tanpa batas makan RAM tray.
    let mut buf = Vec::with_capacity(8192);
    stream
        .take(64 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    // UTF-8 ketat: body bukan teks valid berarti bukan API yang
    // diharapkan, tolak daripada menebak-nebak isinya.
    let response = String::from_utf8(buf).map_err(|e| e.to_string())?;
    // Pisah header/body pada baris kosong pertama sesuai HTTP.
    let (headers, raw_body) = response
        .split_once("\r\n\r\n")
        .ok_or("respons API tidak valid")?;
    let body_owned;
    // Body chunked dibongkar ke String milik sendiri yang hidup
    // selama body dipakai; body biasa meminjam langsung dari respons.
    let body = if contains_ascii_case_insensitive(headers, "transfer-encoding: chunked") {
        body_owned = dechunk(raw_body);
        &body_owned
    } else {
        raw_body
    };
    // Non-200 adalah error; hanya baris status yang dilaporkan,
    // body tidak ikut agar tidak membocorkan isi respons ke log/UI.
    if !response.starts_with("HTTP/1.1 200") {
        return Err(format!(
            "API engine menolak: {}",
            response.lines().next().unwrap_or("")
        ));
    }
    Ok(parse_summary(body))
}

fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    // Invariant pemanggil: needle konstanta tidak kosong, karena
    // windows(0) panik. Haystack lebih pendek menghasilkan false.
    // Geser jendela seukuran needle dan bandingkan abaikan kapital.
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Bongkar body chunked HTTP. Chunk rusak = berhenti, bukan panik.
fn dechunk(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    // Tiap iterasi memproses satu chunk: baris ukuran hex, lalu
    // tepat sejumlah byte itu sebagai isi chunk.
    while let Some((size_line, after)) = rest.split_once("\r\n") {
        // Ukuran bukan hex valid: berhenti dan pakai yang sudah
        // terkumpul daripada menebak batas chunk berikutnya.
        let Ok(size) = usize::from_str_radix(size_line.trim(), 16) else {
            break;
        };
        // Ukuran 0 adalah penanda akhir chunked; chunk terpotong
        // juga berhenti agar tidak membaca melewati data yang ada.
        if size == 0 || after.len() < size {
            break;
        }
        out.push_str(&after[..size]);
        // Lewati CRLF pemisah antar-chunk; bila server lalai
        // menyertakannya, lanjut dari posisi apa adanya.
        rest = after[size..].strip_prefix("\r\n").unwrap_or(&after[size..]);
    }
    out
}

/// Parser JSON minimal untuk tiga field yang ditampilkan tray.
/// Bukan parser JSON umum; field hilang = None, bukan panik.
pub(crate) fn parse_summary(json: &str) -> EngineStatus {
    // Hanya dua field yang ditampilkan tray yang dicari, masing-
    // masing lewat penanda persisnya; field lain sengaja diabaikan.
    EngineStatus {
        hashrate_hs: number_after(json, "\"total\":["),
        pool: string_after(json, "\"pool\":\""),
        // Uptime angka bulat; cast aman: negatif tak muncul dari XMRig.
        uptime_secs: number_after(json, "\"uptime\":").map(|v| v as u64),
    }
}

fn number_after(json: &str, marker: &str) -> Option<f64> {
    // Ambil teks sesudah kemunculan pertama penanda; tidak ada
    // penanda berarti field hilang dan hasilnya None.
    let rest = json.split(marker).nth(1)?.trim_start();
    // Pindai selama karakter masih bagian angka JSON, termasuk
    // tanda dan eksponen; karakter pertama di luar itu mengakhiri.
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .unwrap_or(rest.len());
    // null atau teks rusak gagal parse menjadi None, bukan panik.
    rest[..end].parse().ok()
}

fn string_after(json: &str, marker: &str) -> Option<String> {
    // Nilai string berakhir di tanda kutip berikutnya. Escape tidak
    // ditangani karena nilai pool berbentuk host:port tanpa kutip.
    let rest = json.split(marker).nth(1)?;
    let end = rest.find('"')?;
    Some(rest[..end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        // Config dasar valid; tiap test mengubah satu field saja.
        Config {
            wallet: "4".repeat(95),
            ..Config::default()
        }
    }

    #[test]
    fn pools_allowlist_hashvault_only() {
        // Hanya pool HashVault bertls yang lolos; pool lain dan
        // koneksi polos harus ditolak.
        assert!(validate_pools(&config()).is_ok());
        let mut bad = config();
        bad.pool = "pool.lain.example:443".to_owned();
        assert!(validate_pools(&bad).is_err());
        let mut plain = config();
        plain.tls = false;
        assert!(validate_pools(&plain).is_err());
    }

    #[test]
    fn fingerprint_must_be_sha256_hex() {
        // Kosong berarti tanpa pin; 64 hex dinormalkan huruf kecil;
        // panjang/karakter salah ditolak.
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
        // Token tepat 64 hex dan dua panggilan tidak boleh sama.
        let a = random_token().unwrap();
        let b = random_token().unwrap();
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn supervisor_restart_limited_then_failed() {
        // Crash cepat beruntun: backoff naik linear, lalu Failed
        // setelah jatah restart habis, bukan loop selamanya.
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
        // Jalan stabil memulihkan jatah sebelum crash ini dihitung.
        let mut sup = Supervisor::new(RestartPolicy::default());
        sup.decide(Event::Start);
        sup.decide(Event::Exited { ran_secs: 1 });
        sup.decide(Event::BackoffDone);
        assert_eq!(sup.restarts, 1);
        sup.decide(Event::Exited { ran_secs: 1801 });
        assert_eq!(sup.restarts, 1); // reset lalu +1 untuk crash ini
        assert_eq!(sup.state, State::Backoff);
    }

    #[test]
    fn pause_resume_stop() {
        // Pause membunuh tanpa restart, Exited susulannya diabaikan,
        // Resume spawn lagi, Stop berakhir di Stopped.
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
        // Urutan prioritas: pause user dan baterai mengalahkan mode;
        // ambang idle inklusif; Always tidak menunggu idle.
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
        // Hashrate dan pool terbaca dari bentuk summary XMRig;
        // JSON kosong menghasilkan None, bukan panik.
        let json = r#"{"uptime":3600,"hashrate":{"total":[1234.5,null,null]},"connection":{"pool":"pool.hashvault.pro:443"}}"#;
        let status = parse_summary(json);
        assert_eq!(status.hashrate_hs, Some(1234.5));
        assert_eq!(status.pool.as_deref(), Some("pool.hashvault.pro:443"));
        assert_eq!(status.uptime_secs, Some(3600));
        assert_eq!(parse_summary("{}").hashrate_hs, None);
    }

    #[test]
    fn dechunk_and_exponent() {
        // Chunked utuh tergabung, ukuran rusak berhenti bersih,
        // angka eksponen terbaca, deteksi header abaikan kapital.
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
    fn single_instance_lock() {
        // Lock kedua ditolak selama yang pertama hidup, dan boleh
        // diambil lagi setelah Drop melepasnya.
        let path = std::env::temp_dir().join(format!("tenax-test-{}.lock", std::process::id()));
        let _ = fs::remove_file(&path);
        let first = SingleInstance::acquire(&path).unwrap();
        assert!(SingleInstance::acquire(&path).is_err());
        drop(first);
        assert!(SingleInstance::acquire(&path).is_ok());
    }
}
