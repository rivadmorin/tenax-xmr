//! Jendela wizard + dialog password native Win32, kontrol standar.
//! Tanggung jawab: tampilkan WizardForm, kembalikan Config atau batal.
//! Hitam OLED + putih monokrom, label pendek, tanpa framework GUI.
//! Bukan: logika form/validasi (wizard/config), tray (tray_glue).
//! Dependensi: config, wizard, runner (salt), winutil; FFI Win32.
//! Titik ekstensi: field baru = WizardForm dulu, lalu kontrol di sini.

use crate::config::Config;

/// Format hashrate ringkas: H/s, kH/s, MH/s. None/negatif = "-".
pub fn format_hashrate(hs: Option<f64>) -> String {
    // Tak terbaca/negatif bukan angka: tampil strip, jangan karang.
    let Some(hs) = hs.filter(|v| *v >= 0.0) else {
        return "-".to_owned();
    };
    // Ambang satuan desimal sesuai kebiasaan mining.
    if hs >= 1_000_000.0 {
        format!("{:.2} MH/s", hs / 1_000_000.0)
    } else if hs >= 1_000.0 {
        format!("{:.2} kH/s", hs / 1_000.0)
    } else {
        format!("{hs:.0} H/s")
    }
}

/// Format uptime detik jadi "1j 2m 3d" ringkas. None = "-".
pub fn format_uptime(secs: Option<u64>) -> String {
    // Tak terbaca: strip, sama seperti hashrate.
    let Some(secs) = secs else {
        return "-".to_owned();
    };
    // Pecah jam/menit/detik; jam boleh lebih dari 24.
    format!("{}j {}m {}d", secs / 3600, (secs % 3600) / 60, secs % 60)
}

/// Jendela status; refresh dipanggil tiap 2 dtk selama terbuka saja.
#[cfg(windows)]
pub fn show_status<F>(refresh: F)
where
    F: FnMut() -> Vec<String> + Send + 'static,
{
    windows::show_status(refresh)
}

/// Non-Windows tak punya jendela status.
#[cfg(not(windows))]
pub fn show_status<F>(_refresh: F)
where
    F: FnMut() -> Vec<String> + Send + 'static,
{
}
use crate::wizard::WizardForm;

#[cfg(windows)]
pub fn run_wizard(base: &Config) -> Result<Option<Config>, String> {
    windows::run_wizard(base)
}

#[cfg(not(windows))]
pub fn run_wizard(_base: &Config) -> Result<Option<Config>, String> {
    Err("wizard Tenax hanya tersedia di Windows".to_owned())
}

/// Dialog password kunci; None = batal. Isi tak pernah dicetak.
#[cfg(windows)]
pub fn prompt_password(title: &str) -> Option<String> {
    windows::prompt_password(title)
}

/// Non-Windows tak punya dialog; pemanggil CLI pakai stdin.
#[cfg(not(windows))]
pub fn prompt_password(_title: &str) -> Option<String> {
    None
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::config::{Mode, Profile};
    use crate::winutil::wide;
    use crate::wizard::{DONATE_NOTE, LOCK_HINT, PAYOUT_WARNING, WALLET_HINT};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::Mutex;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Wparam = usize;
    type Lparam = isize;
    type Lresult = isize;
    type WndProc = unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult;

    // Pesan jendela yang ditangani wnd_proc.
    const WM_DESTROY: u32 = 0x0002;
    const WM_COMMAND: u32 = 0x0111;
    const WM_CLOSE: u32 = 0x0010;
    const WM_CTLCOLORSTATIC: u32 = 0x0138;
    const WM_CTLCOLOREDIT: u32 = 0x0133;
    const WM_CTLCOLORBTN: u32 = 0x0135;
    // Style jendela utama + kontrol anak.
    const WS_OVERLAPPED: u32 = 0x0000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const WS_GROUP: u32 = 0x0002_0000;
    // Style edit/radio/checkbox/tombol bawaan Win32.
    const ES_AUTOHSCROLL: u32 = 0x0080;
    // Edit password: karakter ditampilkan sebagai titik.
    const ES_PASSWORD: u32 = 0x0020;
    // Edit status: multiline baca-saja, teks diperbarui timer.
    const ES_MULTILINE: u32 = 0x0004;
    const ES_READONLY: u32 = 0x0800;
    // Timer refresh status 2 dtk, hanya selama jendela terbuka.
    const STATUS_TIMER: usize = 7;
    const WM_TIMER: u32 = 0x0113;
    const BS_AUTORADIOBUTTON: u32 = 0x0009;
    const BS_AUTOCHECKBOX: u32 = 0x0003;
    const BS_DEFPUSHBUTTON: u32 = 0x0001;
    const SS_LEFT: u32 = 0x0000;
    // Pesan baca/tulis centang radio + checkbox.
    const BM_GETCHECK: u32 = 0x00F0;
    const BM_SETCHECK: u32 = 0x00F1;
    const BST_CHECKED: usize = 1;
    // Posisi jendela dipilih Windows; IDOK/IDCANCEL = ID dialog standar.
    const CW_USEDEFAULT: i32 = -2147483648;
    const IDCANCEL: usize = 2;
    const IDOK: usize = 1;

    // ID kontrol form; dipakai GetDlgItem saat submit + set awal.
    const ID_WALLET: usize = 2001;
    const ID_POOL: usize = 2002;
    const ID_ECO: usize = 2011;
    const ID_BALANCED: usize = 2012;
    const ID_MAX: usize = 2013;
    const ID_ALWAYS: usize = 2021;
    const ID_IDLE: usize = 2022;
    const ID_AUTOSTART: usize = 2031;
    const ID_ERROR: usize = 2041;
    const ID_PASSWORD: usize = 2051;
    const ID_STATUS_TEXT: usize = 2061;

    // Base config + hasil submit; result None = batal/belum simpan.
    struct State {
        base: Config,
        result: Option<Config>,
    }

    // wnd_proc tanpa konteks: state wizard disimpan global ber-Mutex.
    static STATE: Mutex<Option<State>> = Mutex::new(None);

    // SAFETY invariant: struct repr(C) persis layout Win32; string
    // wide() harus hidup selama pointer dipakai call FFI.
    // Kelas jendela wizard.
    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<WndProc>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        hbr_background: *mut c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    // Koordinat di dalam Msg.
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
        w_param: Wparam,
        l_param: Lparam,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    // SAFETY: semua FFI di bawah wajib handle/pointer valid + string
    // wide() hidup selama call; hasil CreateWindowExW dicek null.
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
            menu: *mut c_void,
            instance: Hinstance,
            param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> Lresult;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> Lresult;
        fn IsDialogMessageW(hwnd: Hwnd, msg: *mut Msg) -> i32;
        fn PostQuitMessage(exit_code: i32);
        fn GetDlgItem(hwnd: Hwnd, id: i32) -> Hwnd;
        fn GetWindowTextW(hwnd: Hwnd, buf: *mut u16, max: i32) -> i32;
        fn SetWindowTextW(hwnd: Hwnd, text: *const u16) -> i32;
        fn SendMessageW(hwnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> Lresult;
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn SetTimer(hwnd: Hwnd, id: usize, ms: u32, proc_: *mut c_void) -> usize;
        fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
        fn SetTextColor(dc: *mut c_void, color: u32) -> u32;
        fn SetBkColor(dc: *mut c_void, color: u32) -> u32;
    }

    // kernel32: handle modul proses ini saja.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> Hinstance;
    }

    // gdi32: brush hitam latar + brush stok untuk ctlcolor.
    #[link(name = "gdi32")]
    extern "system" {
        fn GetStockObject(object: i32) -> *mut c_void;
        fn CreateSolidBrush(color: u32) -> *mut c_void;
    }

    #[allow(clippy::too_many_arguments)]
    // SAFETY: parent/instance valid; wide() hidup selama CreateWindowExW.
    unsafe fn control(
        parent: Hwnd,
        instance: Hinstance,
        class: &str,
        text: &str,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: usize,
    ) -> Hwnd {
        let class = wide(class);
        let text = wide(text);
        // ID kontrol lewat parameter menu: konvensi jendela anak Win32.
        CreateWindowExW(
            0,
            class.as_ptr(),
            text.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            parent,
            id as *mut c_void,
            instance,
            null_mut(),
        )
    }

    // SAFETY: hwnd jendela wizard valid, id kontrol edit yang ada.
    unsafe fn text_of(hwnd: Hwnd, id: usize) -> String {
        let item = GetDlgItem(hwnd, id as i32);
        // Buffer tetap cukup untuk wallet/pool; len<=0 = teks kosong.
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(item, buf.as_mut_ptr(), buf.len() as i32);
        if len <= 0 {
            return String::new();
        }
        // Lossy: input rusak jadi replacement char, validasi yang menolak.
        String::from_utf16_lossy(&buf[..len as usize])
    }

    // SAFETY: hwnd valid, id radio/checkbox yang ada.
    unsafe fn checked(hwnd: Hwnd, id: usize) -> bool {
        SendMessageW(GetDlgItem(hwnd, id as i32), BM_GETCHECK, 0, 0) as usize == BST_CHECKED
    }

    // SAFETY: hwnd valid, id radio/checkbox yang ada.
    unsafe fn set_checked(hwnd: Hwnd, id: usize, value: bool) {
        SendMessageW(
            GetDlgItem(hwnd, id as i32),
            BM_SETCHECK,
            if value { BST_CHECKED } else { 0 },
            0,
        );
    }

    // SAFETY: hwnd valid; wide() hidup selama SetWindowTextW.
    unsafe fn show_error(hwnd: Hwnd, message: &str) {
        let text = wide(message);
        SetWindowTextW(GetDlgItem(hwnd, ID_ERROR as i32), text.as_ptr());
    }

    // SAFETY: hwnd valid; dipanggil dari WM_COMMAND IDOK saja.
    unsafe fn submit(hwnd: Hwnd) {
        // Baca semua kontrol jadi form; validasi milik wizard/config.
        let form = WizardForm {
            wallet: text_of(hwnd, ID_WALLET),
            pool: text_of(hwnd, ID_POOL),
            // Radio profil: selain Hemat/Maksimal jatuh ke Seimbang.
            profile: if checked(hwnd, ID_ECO) {
                Profile::Eco
            } else if checked(hwnd, ID_MAX) {
                Profile::Max
            } else {
                Profile::Balanced
            },
            // Radio mode: selain Selalu berarti Saat idle.
            mode: if checked(hwnd, ID_ALWAYS) {
                Mode::Always
            } else {
                Mode::Idle
            },
            autostart: checked(hwnd, ID_AUTOSTART),
            // Password dibaca apa adanya; trim akan mengubah kunci user.
            password: text_of(hwnd, ID_PASSWORD),
        };
        // Kunci state selama apply agar hasil tak balapan wnd_proc lain.
        let mut guard = STATE.lock().unwrap();
        if let Some(state) = guard.as_mut() {
            // Apply di atas base: field tak diedit wizard tetap dipertahankan.
            // Salt 16 byte dari token RNG OS runner; gagal = error tampil.
            let salt = match crate::runner::random_token() {
                Ok(token) => token[..32].to_owned(),
                Err(e) => {
                    show_error(hwnd, &e);
                    return;
                }
            };
            match form.apply(&state.base, &salt) {
                // Sukses: simpan hasil, lepas kunci, tutup jendela.
                Ok(config) => {
                    state.result = Some(config);
                    drop(guard);
                    DestroyWindow(hwnd);
                }
                // Gagal validasi: tampilkan error, jendela tetap terbuka.
                Err(message) => show_error(hwnd, &message),
            }
        }
    }

    // SAFETY: dipanggil OS di thread UI; hwnd/msg dari antrean valid.
    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        match msg {
            // Perintah tombol; ID kontrol ada di 16 bit bawah w_param.
            WM_COMMAND => {
                match w_param & 0xffff {
                    // Simpan/Enter: submit form.
                    IDOK => submit(hwnd),
                    // Batal/Esc: tutup tanpa hasil.
                    IDCANCEL => {
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                0
            }
            // Tombol X jendela = batal.
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            // Warna kontrol diminta OS tiap repaint.
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                // Hitam OLED, teks putih. COLORREF 0x00BBGGRR.
                SetTextColor(w_param as *mut c_void, 0x00FF_FFFF);
                SetBkColor(w_param as *mut c_void, 0x0000_0000);
                GetStockObject(4) as Lresult // BLACK_BRUSH
            }
            // Jendela hancur: akhiri message loop.
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            // Pesan lain: perilaku bawaan Windows.
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    // State dialog password: hasil None = batal/belum OK.
    static PROMPT: Mutex<Option<Option<String>>> = Mutex::new(None);

    // SAFETY: dipanggil OS di thread UI; hwnd/msg dari antrean valid.
    unsafe extern "system" fn prompt_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        match msg {
            // OK: ambil isi edit password lalu tutup.
            WM_COMMAND if w_param & 0xffff == IDOK => {
                let value = text_of(hwnd, ID_PASSWORD);
                *PROMPT.lock().unwrap() = Some(Some(value));
                DestroyWindow(hwnd);
                0
            }
            // Batal/X: tutup tanpa hasil.
            WM_COMMAND if w_param & 0xffff == IDCANCEL => {
                DestroyWindow(hwnd);
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            // Warna sama wizard: hitam OLED, teks putih.
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                SetTextColor(w_param as *mut c_void, 0x00FF_FFFF);
                SetBkColor(w_param as *mut c_void, 0x0000_0000);
                GetStockObject(4) as Lresult
            }
            // Hancur: akhiri loop dialog ini.
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    /// Dialog password kecil modal-loop; None bila batal/gagal buat.
    pub fn prompt_password(title: &str) -> Option<String> {
        // Reset hasil sebelum jendela dibuat.
        *PROMPT.lock().unwrap() = None;
        // SAFETY: handle dicek null; wide() hidup selama call FFI.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class_name = wide("TenaxLockWindow");
            // Latar hitam OLED sama seperti wizard.
            let brush = CreateSolidBrush(0x0000_0000);
            let class = WndClassW {
                style: 0,
                lpfn_wnd_proc: Some(prompt_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: instance,
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: brush,
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
            };
            // Kelas boleh sudah terdaftar dari prompt sebelumnya.
            RegisterClassW(&class);
            let title_wide = wide(title);
            // Jendela kecil tetap: label, edit, dua tombol.
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title_wide.as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                360,
                180,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            // Gagal buat = batal; pemanggil menolak aksi (fail-closed).
            if hwnd.is_null() {
                return None;
            }
            // Label + edit password bertitik.
            control(
                hwnd,
                instance,
                "STATIC",
                "Password kunci",
                SS_LEFT,
                20,
                16,
                300,
                20,
                0,
            );
            control(
                hwnd,
                instance,
                "EDIT",
                "",
                WS_TABSTOP | WS_GROUP | ES_AUTOHSCROLL | ES_PASSWORD,
                20,
                40,
                300,
                26,
                ID_PASSWORD,
            );
            // OK default (Enter), Batal di sebelahnya.
            control(
                hwnd,
                instance,
                "BUTTON",
                "OK",
                WS_TABSTOP | WS_GROUP | BS_DEFPUSHBUTTON,
                140,
                84,
                80,
                28,
                IDOK,
            );
            control(
                hwnd, instance, "BUTTON", "Batal", WS_TABSTOP, 230, 84, 80, 28, IDCANCEL,
            );
            // Fokus langsung ke edit password.
            SetFocus(GetDlgItem(hwnd, ID_PASSWORD as i32));
            let mut msg = Msg {
                hwnd: null_mut(),
                message: 0,
                w_param: 0,
                l_param: 0,
                time: 0,
                pt: Point { x: 0, y: 0 },
                l_private: 0,
            };
            // Loop sampai WM_DESTROY; Tab/Enter/Esc perilaku dialog.
            loop {
                let result = GetMessageW(&mut msg, null_mut(), 0, 0);
                // Error/quit sama-sama mengakhiri dialog.
                if result <= 0 {
                    break;
                }
                if IsDialogMessageW(hwnd, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        // Ambil hasil; None luar = batal.
        PROMPT.lock().unwrap().take().flatten()
    }

    // Callback refresh status dari tray; dibuang saat jendela tutup.
    type StatusRefresh = Box<dyn FnMut() -> Vec<String> + Send>;
    static STATUS_REFRESH: Mutex<Option<StatusRefresh>> = Mutex::new(None);

    // SAFETY: hwnd jendela status valid; teks diganti utuh tiap refresh.
    unsafe fn refresh_status_text(hwnd: Hwnd) {
        // Panggil callback tanpa pegang kunci selama SetWindowTextW.
        let lines = {
            let mut guard = STATUS_REFRESH.lock().unwrap();
            match guard.as_mut() {
                Some(refresh) => refresh(),
                None => return,
            }
        };
        // Gabung baris CRLF: EDIT multiline Windows membutuhkannya.
        let text = wide(&lines.join("\r\n"));
        SetWindowTextW(GetDlgItem(hwnd, ID_STATUS_TEXT as i32), text.as_ptr());
    }

    // SAFETY: dipanggil OS di thread UI; hwnd/msg dari antrean valid.
    unsafe extern "system" fn status_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        match msg {
            // Timer 2 dtk: segarkan teks dari data tray terkini.
            WM_TIMER if w_param == STATUS_TIMER => {
                refresh_status_text(hwnd);
                0
            }
            // Tutup/Esc/X: jendela hilang, tray tetap jalan.
            WM_COMMAND if w_param & 0xffff == IDCANCEL => {
                DestroyWindow(hwnd);
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            // Warna sama wizard: hitam OLED, teks putih.
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                SetTextColor(w_param as *mut c_void, 0x00FF_FFFF);
                SetBkColor(w_param as *mut c_void, 0x0000_0000);
                GetStockObject(4) as Lresult
            }
            // Hancur: timer mati, callback dibuang, loop selesai.
            WM_DESTROY => {
                KillTimer(hwnd, STATUS_TIMER);
                *STATUS_REFRESH.lock().unwrap() = None;
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    /// Tampilkan status modal-loop; refresh hanya selama terbuka.
    pub fn show_status<F>(refresh: F)
    where
        F: FnMut() -> Vec<String> + Send + 'static,
    {
        // Pasang callback sebelum jendela dibuat.
        *STATUS_REFRESH.lock().unwrap() = Some(Box::new(refresh));
        // SAFETY: handle dicek null; wide() hidup selama call FFI.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class_name = wide("TenaxStatusWindow");
            // Latar hitam OLED sama seperti wizard.
            let brush = CreateSolidBrush(0x0000_0000);
            let class = WndClassW {
                style: 0,
                lpfn_wnd_proc: Some(status_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: instance,
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: brush,
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
            };
            // Kelas boleh sudah terdaftar dari pembukaan sebelumnya.
            RegisterClassW(&class);
            let title = wide("Tenax — Status");
            // Jendela kecil tetap 380x300.
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                380,
                300,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            // Gagal buat: buang callback, tray tetap jalan.
            if hwnd.is_null() {
                *STATUS_REFRESH.lock().unwrap() = None;
                return;
            }
            // Teks status multiline baca-saja selebar jendela.
            control(
                hwnd,
                instance,
                "EDIT",
                "",
                WS_TABSTOP | ES_MULTILINE | ES_READONLY,
                20,
                16,
                320,
                190,
                ID_STATUS_TEXT,
            );
            // Tombol Tutup; Esc/X juga menutup.
            control(
                hwnd,
                instance,
                "BUTTON",
                "Tutup",
                WS_TABSTOP | WS_GROUP | BS_DEFPUSHBUTTON,
                250,
                218,
                90,
                28,
                IDCANCEL,
            );
            // Isi awal seketika, lalu timer 2 dtk selama terbuka.
            refresh_status_text(hwnd);
            SetTimer(hwnd, STATUS_TIMER, 2000, null_mut());
            let mut msg = Msg {
                hwnd: null_mut(),
                message: 0,
                w_param: 0,
                l_param: 0,
                time: 0,
                pt: Point { x: 0, y: 0 },
                l_private: 0,
            };
            // Loop sampai tutup; pesan tray tetap ter-dispatch OS.
            loop {
                let result = GetMessageW(&mut msg, null_mut(), 0, 0);
                // Error/quit sama-sama mengakhiri jendela status.
                if result <= 0 {
                    break;
                }
                if IsDialogMessageW(hwnd, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }

    /// Tampilkan wizard; Ok(None) = dibatalkan user.
    pub fn run_wizard(base: &Config) -> Result<Option<Config>, String> {
        // Nilai awal kontrol dari config yang sudah ada.
        let form = WizardForm::from_config(base);
        // Pasang state sebelum jendela dibuat agar wnd_proc siap.
        *STATE.lock().unwrap() = Some(State {
            base: base.clone(),
            result: None,
        });
        // SAFETY: handle dicek null; string wide() hidup selama call FFI.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class_name = wide("TenaxWizardWindow");
            // Latar hitam OLED untuk seluruh jendela.
            let brush = CreateSolidBrush(0x0000_0000);
            let class = WndClassW {
                style: 0,
                lpfn_wnd_proc: Some(wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: instance,
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: brush,
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
            };
            // Kelas boleh sudah terdaftar dari pemanggilan sebelumnya.
            RegisterClassW(&class);
            let title = wide("Tenax — Setup");
            // Jendela tetap 560x540: satu halaman, tanpa resize.
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                560,
                540,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            // Gagal buat jendela: berhenti sebelum kontrol/loop dipasang.
            if hwnd.is_null() {
                return Err("gagal membuat jendela wizard".to_owned());
            }

            // Helper label statis selebar form di posisi y.
            let label = |text: &str, y: i32, h: i32| {
                control(hwnd, instance, "STATIC", text, SS_LEFT, 20, y, 500, h, 0)
            };
            // Blok wallet: label, edit, petunjuk format.
            label("Wallet XMR publik", 16, 20);
            control(
                hwnd,
                instance,
                "EDIT",
                &form.wallet,
                WS_TABSTOP | WS_GROUP | ES_AUTOHSCROLL,
                20,
                38,
                500,
                26,
                ID_WALLET,
            );
            label(WALLET_HINT, 68, 20);
            // Blok pool: label, edit, peringatan payout.
            label("Pool", 96, 20);
            control(
                hwnd,
                instance,
                "EDIT",
                &form.pool,
                WS_TABSTOP | ES_AUTOHSCROLL,
                20,
                118,
                500,
                26,
                ID_POOL,
            );
            label(PAYOUT_WARNING, 148, 36);
            // Grup radio profil; WS_GROUP di item pertama membuka grup.
            label("Profil", 190, 20);
            control(
                hwnd,
                instance,
                "BUTTON",
                "Hemat",
                WS_TABSTOP | WS_GROUP | BS_AUTORADIOBUTTON,
                20,
                212,
                110,
                24,
                ID_ECO,
            );
            control(
                hwnd,
                instance,
                "BUTTON",
                "Seimbang",
                BS_AUTORADIOBUTTON,
                140,
                212,
                120,
                24,
                ID_BALANCED,
            );
            control(
                hwnd,
                instance,
                "BUTTON",
                "Maksimal",
                BS_AUTORADIOBUTTON,
                270,
                212,
                120,
                24,
                ID_MAX,
            );
            // Grup radio mode mining.
            label("Mode", 244, 20);
            control(
                hwnd,
                instance,
                "BUTTON",
                "Selalu",
                WS_TABSTOP | WS_GROUP | BS_AUTORADIOBUTTON,
                20,
                266,
                110,
                24,
                ID_ALWAYS,
            );
            control(
                hwnd,
                instance,
                "BUTTON",
                "Saat idle",
                BS_AUTORADIOBUTTON,
                140,
                266,
                120,
                24,
                ID_IDLE,
            );
            // Checkbox autostart, grup sendiri agar panah radio tak nyasar.
            control(
                hwnd,
                instance,
                "BUTTON",
                "Mulai saat login Windows",
                WS_TABSTOP | WS_GROUP | BS_AUTOCHECKBOX,
                20,
                300,
                260,
                24,
                ID_AUTOSTART,
            );
            // Blok kunci: label, edit password, peringatan lupa.
            label("Password kunci (min 6)", 330, 20);
            control(
                hwnd,
                instance,
                "EDIT",
                "",
                WS_TABSTOP | WS_GROUP | ES_AUTOHSCROLL | ES_PASSWORD,
                20,
                352,
                260,
                26,
                ID_PASSWORD,
            );
            label(LOCK_HINT, 382, 20);
            // Catatan donate + label error kosong di bawahnya.
            label(DONATE_NOTE, 406, 20);
            control(
                hwnd, instance, "STATIC", "", SS_LEFT, 20, 428, 500, 36, ID_ERROR,
            );
            // Simpan = tombol default (Enter); Batal di sebelahnya.
            control(
                hwnd,
                instance,
                "BUTTON",
                "Simpan",
                WS_TABSTOP | WS_GROUP | BS_DEFPUSHBUTTON,
                330,
                472,
                90,
                30,
                IDOK,
            );
            control(
                hwnd, instance, "BUTTON", "Batal", WS_TABSTOP, 430, 472, 90, 30, IDCANCEL,
            );

            // Centang awal radio/checkbox sesuai form dari config.
            set_checked(hwnd, ID_ECO, form.profile == Profile::Eco);
            set_checked(hwnd, ID_BALANCED, form.profile == Profile::Balanced);
            set_checked(hwnd, ID_MAX, form.profile == Profile::Max);
            set_checked(hwnd, ID_ALWAYS, form.mode == Mode::Always);
            set_checked(hwnd, ID_IDLE, form.mode == Mode::Idle);
            set_checked(hwnd, ID_AUTOSTART, form.autostart);
            // Fokus awal ke wallet: field pertama yang diisi user.
            SetFocus(GetDlgItem(hwnd, ID_WALLET as i32));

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
                    return Err("message loop wizard gagal".to_owned());
                }
                // 0 = WM_QUIT: keluar loop, ambil hasil di bawah.
                if result == 0 {
                    break;
                }
                // Tab, Enter, Esc, panah radio: perilaku dialog standar.
                if IsDialogMessageW(hwnd, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        // take() membersihkan state; None result = user membatalkan.
        let state = STATE.lock().unwrap().take();
        Ok(state.and_then(|s| s.result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashrate_units() {
        // Ambang H/kH/MH dan nilai tak terbaca.
        assert_eq!(format_hashrate(None), "-");
        assert_eq!(format_hashrate(Some(950.0)), "950 H/s");
        assert_eq!(format_hashrate(Some(1234.5)), "1.23 kH/s");
        assert_eq!(format_hashrate(Some(2_500_000.0)), "2.50 MH/s");
    }

    #[test]
    fn uptime_format() {
        // Jam boleh lewat 24; None jadi strip.
        assert_eq!(format_uptime(None), "-");
        assert_eq!(format_uptime(Some(3661)), "1j 1m 1d");
    }
}
