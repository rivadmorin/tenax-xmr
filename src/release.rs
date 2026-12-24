//! Autostart, update check, uninstall (perintah rilis).
//! Tanggung jawab: Scheduled Task logon (utama) + registry Run
//! (fallback), laporan versi, hapus bersih.
//! Bukan: service Windows (butuh admin, risiko Defender), auto-ganti
//! binary (unsigned, update hanya laporan), packaging, Defender.
//! Dependensi: std + schtasks/reg/curl bawaan Windows 10/11, nol crate.
//! Titik ekstensi: perintah rilis baru di sini + cabang di main + README.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode};

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const APP: &str = "Tenax";

// Path exe berjalan: dasar folder aplikasi + target autostart.
fn exe() -> io::Result<PathBuf> {
    std::env::current_exe()
}

// Jalankan perintah Windows diam-diam; exit code non-nol = Err teks.
fn run_quiet(program: &str, args: &[&str]) -> Result<(), String> {
    // output() menelan stdout/stderr schtasks/reg agar tray bersih.
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program} gagal jalan: {e}"))?;
    // Sukses hanya bila exit code 0; pesan OS diteruskan apa adanya.
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} gagal: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

// Escape XML minimal untuk path exe di definisi task.
fn xml_escape(text: &str) -> String {
    // Ampersand dulu agar escape berikutnya tak ikut ter-escape ulang.
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

// Definisi Scheduled Task: logon + delay 30 dtk (jaringan siap),
// restart-on-failure 3x tiap 1 menit (tray crash hidup lagi; Exit
// bersih exit 0 tidak dihidupkan), baterai tidak menghentikan task,
// tanpa batas waktu jalan, instance ganda diabaikan.
fn task_xml(exe_path: &std::path::Path) -> String {
    // Folder exe jadi working dir: config/engine relatif ketemu.
    let dir = exe_path.parent().unwrap_or(exe_path);
    format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n",
            "<Task version=\"1.2\" ",
            "xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n",
            "<RegistrationInfo><Description>Tenax tray miner</Description>",
            "</RegistrationInfo>\n",
            "<Triggers><LogonTrigger><Enabled>true</Enabled>",
            "<Delay>PT30S</Delay></LogonTrigger>",
            "<CalendarTrigger><Repetition><Interval>PT5M</Interval>",
            "<Duration>PT24H</Duration><StopAtDurationEnd>false</StopAtDurationEnd>",
            "</Repetition><StartBoundary>2026-01-01T00:00:00</StartBoundary>",
            "<Enabled>true</Enabled><ScheduleByDay><DaysInterval>1</DaysInterval>",
            "</ScheduleByDay></CalendarTrigger></Triggers>\n",
            "<Principals><Principal id=\"Author\">",
            "<LogonType>InteractiveToken</LogonType>",
            "<RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\n",
            "<Settings>",
            "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<AllowHardTerminate>true</AllowHardTerminate>",
            "<StartWhenAvailable>true</StartWhenAvailable>",
            "<RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>",
            "<AllowStartOnDemand>true</AllowStartOnDemand>",
            "<Enabled>true</Enabled><Hidden>false</Hidden>",
            "<RunOnlyIfIdle>false</RunOnlyIfIdle>",
            "<WakeToRun>false</WakeToRun>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<Priority>7</Priority>",
            "<RestartOnFailure><Interval>PT1M</Interval><Count>3</Count>",
            "</RestartOnFailure></Settings>\n",
            "<Actions Context=\"Author\"><Exec><Command>{}</Command>",
            "<Arguments>tray --scheduled</Arguments>",
            "<WorkingDirectory>{}</WorkingDirectory>",
            "</Exec></Actions>\n</Task>\n"
        ),
        xml_escape(&exe_path.display().to_string()),
        xml_escape(&dir.display().to_string())
    )
}

// Pasang Scheduled Task lewat file XML sementara (schtasks CLI tak
// punya opsi restart-on-failure; XML satu-satunya jalan tanpa crate).
fn install_task() -> Result<(), String> {
    let exe_path = exe().map_err(|e| e.to_string())?;
    // XML di folder temp user; dihapus lagi apa pun hasilnya.
    let xml_path = std::env::temp_dir().join("tenax-task.xml");
    // schtasks mengharapkan UTF-16LE + BOM untuk /XML.
    let mut bytes = vec![0xFF, 0xFE];
    for unit in task_xml(&exe_path).encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&xml_path, bytes).map_err(|e| format!("tulis XML task: {e}"))?;
    // /F menimpa task lama: pasang ulang = self-heal definisi usang.
    let result = run_quiet(
        "schtasks",
        &[
            "/Create",
            "/TN",
            APP,
            "/XML",
            &xml_path.display().to_string(),
            "/F",
        ],
    );
    // File sementara tak boleh tertinggal berisi path instalasi.
    let _ = std::fs::remove_file(&xml_path);
    result
}

// Registry Run HKCU: fallback bila Scheduled Task ditolak policy.
fn install_registry() -> Result<(), String> {
    let exe_path = exe().map_err(|e| e.to_string())?;
    // Nilai registry: path exe dikutip + argumen tray.
    run_quiet(
        "reg",
        &[
            "add",
            RUN_KEY,
            "/v",
            APP,
            "/t",
            "REG_SZ",
            "/d",
            &format!("\"{}\" tray", exe_path.display()),
            "/f",
        ],
    )
}

/// Pasang/hapus autostart, diam (untuk tray). On: Scheduled Task
/// logon delay 30 dtk + restart-on-failure; gagal -> registry Run.
/// Off: hapus keduanya. Efek: task/registry user, tanpa admin.
pub fn set_autostart(enable: bool) -> Result<(), String> {
    if enable {
        // Task utama; registry hanya bila task gagal total.
        install_task().or_else(|_| install_registry())
    } else {
        // Hapus dua-duanya; yang memang tak ada bukan kegagalan.
        let _ = run_quiet("schtasks", &["/Delete", "/TN", APP, "/F"]);
        let _ = run_quiet("reg", &["delete", RUN_KEY, "/v", APP, "/f"]);
        Ok(())
    }
}

/// Status autostart nyata untuk doctor: task dan/atau registry.
pub fn autostart_status() -> String {
    // Query baca-saja; gagal query = mekanisme itu dianggap tak ada.
    let task = run_quiet("schtasks", &["/Query", "/TN", APP]).is_ok();
    let registry = run_quiet("reg", &["query", RUN_KEY, "/v", APP]).is_ok();
    // Sebut keduanya agar drift config vs OS terlihat di doctor.
    match (task, registry) {
        (true, true) => "Scheduled Task + registry Run".to_owned(),
        (true, false) => "Scheduled Task logon + berkala 5 menit".to_owned(),
        (false, true) => "registry Run (fallback)".to_owned(),
        (false, false) => "tidak terpasang".to_owned(),
    }
}

/// Pasang/hapus autostart versi CLI: sama dengan set_autostart,
/// ditambah laporan satu baris ke terminal.
pub fn autostart(enable: bool) -> ExitCode {
    match set_autostart(enable) {
        Ok(()) => {
            println!("autostart {}", if enable { "on" } else { "off" });
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("autostart gagal: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Check latest GitHub release tag. Report only; never auto-download or
/// replace the running binary (unsigned build, user verifies SHA256SUMS).
/// Cek versi terbaru, laporan saja; tidak mengunduh/mengganti exe.
pub fn update_check() -> ExitCode {
    // curl bawaan Windows: -f gagal di HTTP error, tanpa crate HTTP.
    let out = Command::new("curl.exe")
        .args([
            "-fsSL",
            "-H",
            "Accept: application/vnd.github+json",
            "https://api.github.com/repos/rivadmorin/tenax-xmr/releases/latest",
        ])
        .output();
    // Sukses HTTP, respons rusak, dan gagal jaringan dibedakan di sini.
    match out {
        // Respons diterima: cari tag_name tanpa parser JSON penuh.
        Ok(o) if o.status.success() => {
            let body = String::from_utf8_lossy(&o.stdout);
            // Potong manual di sekitar "tag_name": cukup untuk satu field.
            match body
                .split("\"tag_name\"")
                .nth(1)
                .and_then(|s| s.split('"').nth(1))
            {
                // Tag ketemu: laporkan versi terpasang vs terbaru.
                Some(tag) => {
                    println!(
                        "terpasang v{}; rilis terbaru {tag}",
                        env!("CARGO_PKG_VERSION")
                    );
                    // Beda versi: arahkan unduh manual + verifikasi checksum.
                    if tag.trim_start_matches('v') != env!("CARGO_PKG_VERSION") {
                        println!(
                            "unduh manual dari rilis resmi, verifikasi SHA256SUMS sebelum ganti file"
                        );
                    }
                    ExitCode::SUCCESS
                }
                // Tag tak ketemu: respons tak sesuai bentuk yang diharapkan.
                None => {
                    eprintln!("respons rilis tidak terbaca");
                    ExitCode::FAILURE
                }
            }
        }
        // Offline / HTTP error / repo privat: satu pesan gagal umum.
        _ => {
            eprintln!("cek update gagal (offline/repo privat tanpa token)");
            ExitCode::FAILURE
        }
    }
}

/// Remove autostart + program files. Config deleted only on explicit yes.
/// Running exe cannot delete itself: hand off to a delayed cmd delete.
/// Hapus autostart + file aplikasi; tanya dulu soal config.
pub fn uninstall() -> ExitCode {
    // Autostart dimatikan dulu; gagalnya tak menghentikan uninstall.
    let _ = autostart(false);
    // Folder exe = folder aplikasi yang akan dihapus.
    let dir = match exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        Some(d) => d,
        None => return ExitCode::FAILURE,
    };
    // Config berisi wallet: hanya dihapus atas jawaban y eksplisit.
    print!("Hapus config.toml juga? [y/N] ");
    // Flush agar prompt tampil sebelum menunggu input.
    let _ = io::stdout().flush();
    let mut answer = String::new();
    let _ = io::stdin().read_line(&mut answer);
    // Default aman: selain y persis, config dipertahankan.
    let keep_config = !answer.trim().eq_ignore_ascii_case("y");
    // Delete everything except (optionally) config.toml, then self via cmd.
    // Sapu isi folder aplikasi satu per satu.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        // Entri gagal dibaca dilewati, bukan menggagalkan uninstall.
        for e in entries.flatten() {
            let name = e.file_name();
            // Config dipertahankan sesuai jawaban user.
            if keep_config && name == "config.toml" {
                continue;
            }
            // Exe berjalan tak bisa hapus dirinya: ditunda ke cmd di bawah.
            if e.path() == exe().unwrap_or_default() {
                continue;
            }
            // Folder dihapus rekursif, file biasa dihapus langsung.
            let _ = if e.path().is_dir() {
                std::fs::remove_dir_all(e.path())
            } else {
                std::fs::remove_file(e.path())
            };
        }
    }
    // cmd tertunda 2 detik menghapus exe setelah proses ini keluar.
    if let Ok(p) = exe() {
        let _ = Command::new("cmd")
            .args([
                "/C",
                &format!("timeout /t 2 /nobreak >nul & del /f /q \"{}\"", p.display()),
            ])
            .spawn();
    }
    // Laporan akhir menyebut nasib config agar user tak menebak.
    println!(
        "Tenax dihapus{}",
        if keep_config {
            ", config.toml dipertahankan"
        } else {
            ""
        }
    );
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // XML task memuat delay, restart, baterai, path ter-escape.
    fn task_xml_has_persistence_settings() {
        let xml = task_xml(std::path::Path::new(r"C:\A & B\tenax.exe"));
        assert!(xml.contains("<Delay>PT30S</Delay>"));
        assert!(xml.contains("<Interval>PT5M</Interval>"));
        assert!(xml.contains("<RestartOnFailure>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains(r"C:\A &amp; B\tenax.exe"));
        assert!(xml.contains("<Arguments>tray --scheduled</Arguments>"));
    }
}
