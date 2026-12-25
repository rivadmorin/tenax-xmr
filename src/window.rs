//! Wizard window + native Win32 password dialog, standard controls.
//! Responsibility: show WizardForm, return Config or cancel.
//! OLED black + monochrome white, short labels, no GUI framework.
//! Not: form/validation logic (wizard/config), tray (tray_glue).
//! Dependencies: config, wizard, runner (salt), winutil; Win32 FFI.
//! Extension point: new field = WizardForm first, then a control here.

use crate::config::Config;

/// Compact hashrate format: H/s, kH/s, MH/s. None/negative = "-".
pub fn format_hashrate(hs: Option<f64>) -> String {
    // Unreadable/negative is not a number: show a dash, do not invent one.
    let Some(hs) = hs.filter(|v| *v >= 0.0) else {
        return "-".to_owned();
    };
    // Decimal unit thresholds, per mining convention.
    if hs >= 1_000_000.0 {
        format!("{:.2} MH/s", hs / 1_000_000.0)
    } else if hs >= 1_000.0 {
        format!("{:.2} kH/s", hs / 1_000.0)
    } else {
        format!("{hs:.0} H/s")
    }
}

/// Format uptime seconds as compact "1h 2m 3s". None = "-".
pub fn format_uptime(secs: Option<u64>) -> String {
    // Unreadable: dash, same as hashrate.
    let Some(secs) = secs else {
        return "-".to_owned();
    };
    // Split into hours/minutes/seconds; hours may exceed 24.
    format!("{}h {}m {}s", secs / 3600, (secs % 3600) / 60, secs % 60)
}

/// Status window; refresh is called every 2s only while open.
#[cfg(windows)]
pub fn show_status<F>(refresh: F)
where
    F: FnMut() -> Vec<String> + Send + 'static,
{
    windows::show_status(refresh)
}

/// Non-Windows has no status window.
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
    Err("Tenax wizard is only available on Windows".to_owned())
}

/// Lock password dialog; None = cancelled. Contents are never printed.
#[cfg(windows)]
pub fn prompt_password(title: &str) -> Option<String> {
    windows::prompt_password(title)
}

/// Non-Windows has no dialog; CLI callers use stdin.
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
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Wparam = usize;
    type Lparam = isize;
    type Lresult = isize;
    type WndProc = unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult;

    // Window messages handled by wnd_proc.
    const WM_DESTROY: u32 = 0x0002;
    const WM_COMMAND: u32 = 0x0111;
    const WM_CLOSE: u32 = 0x0010;
    const WM_CTLCOLORSTATIC: u32 = 0x0138;
    const WM_CTLCOLOREDIT: u32 = 0x0133;
    const WM_CTLCOLORBTN: u32 = 0x0135;
    // Main window + child control styles.
    const WS_OVERLAPPED: u32 = 0x0000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const WS_GROUP: u32 = 0x0002_0000;
    // Built-in Win32 edit/radio/checkbox/button styles.
    const ES_AUTOHSCROLL: u32 = 0x0080;
    // Password edit: characters are shown as dots.
    const ES_PASSWORD: u32 = 0x0020;
    // Status edit: read-only multiline, text updated by timer.
    const ES_MULTILINE: u32 = 0x0004;
    const ES_READONLY: u32 = 0x0800;
    // 2s status refresh timer, only while the window is open.
    const STATUS_TIMER: usize = 7;
    const WM_TIMER: u32 = 0x0113;
    const BS_AUTORADIOBUTTON: u32 = 0x0009;
    const BS_AUTOCHECKBOX: u32 = 0x0003;
    const BS_DEFPUSHBUTTON: u32 = 0x0001;
    const SS_LEFT: u32 = 0x0000;
    // Messages to read/write radio + checkbox check state.
    const BM_GETCHECK: u32 = 0x00F0;
    const BM_SETCHECK: u32 = 0x00F1;
    const BST_CHECKED: usize = 1;
    // Window position chosen by Windows; IDOK/IDCANCEL = standard dialog IDs.
    const CW_USEDEFAULT: i32 = -2147483648;
    const IDCANCEL: usize = 2;
    const IDOK: usize = 1;

    // Form control IDs; used by GetDlgItem on submit + initial setup.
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

    // Base config + submit result; result None = cancelled/not yet saved.
    struct State {
        base: Config,
        result: Option<Config>,
    }

    // wnd_proc has no context: wizard state is kept in a global Mutex.
    static STATE: Mutex<Option<State>> = Mutex::new(None);

    // SAFETY invariant: repr(C) structs match the Win32 layout exactly; wide()
    // strings must live as long as the pointer is used by the FFI call.
    // Wizard window class.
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

    // Coordinates inside Msg.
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
        w_param: Wparam,
        l_param: Lparam,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    // SAFETY: all FFI below requires valid handles/pointers + wide() strings
    // alive during the call; CreateWindowExW results are null-checked.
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

    // kernel32: this process's module handle only.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> Hinstance;
    }

    // gdi32: black background brush + stock brush for ctlcolor.
    #[link(name = "gdi32")]
    extern "system" {
        fn GetStockObject(object: i32) -> *mut c_void;
        fn CreateSolidBrush(color: u32) -> *mut c_void;
    }

    #[allow(clippy::too_many_arguments)]
    // SAFETY: parent/instance valid; wide() alive during CreateWindowExW.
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
        // Control ID via the menu parameter: Win32 child-window convention.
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

    // SAFETY: hwnd is a valid wizard window, id is an existing edit control.
    unsafe fn text_of(hwnd: Hwnd, id: usize) -> String {
        let item = GetDlgItem(hwnd, id as i32);
        // Fixed buffer is enough for wallet/pool; len<=0 = empty text.
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(item, buf.as_mut_ptr(), buf.len() as i32);
        if len <= 0 {
            return String::new();
        }
        // Lossy: broken input becomes replacement chars; validation rejects it.
        String::from_utf16_lossy(&buf[..len as usize])
    }

    // SAFETY: hwnd valid, id is an existing radio/checkbox.
    unsafe fn checked(hwnd: Hwnd, id: usize) -> bool {
        SendMessageW(GetDlgItem(hwnd, id as i32), BM_GETCHECK, 0, 0) as usize == BST_CHECKED
    }

    // SAFETY: hwnd valid, id is an existing radio/checkbox.
    unsafe fn set_checked(hwnd: Hwnd, id: usize, value: bool) {
        SendMessageW(
            GetDlgItem(hwnd, id as i32),
            BM_SETCHECK,
            if value { BST_CHECKED } else { 0 },
            0,
        );
    }

    // SAFETY: hwnd valid; wide() alive during SetWindowTextW.
    unsafe fn show_error(hwnd: Hwnd, message: &str) {
        let text = wide(message);
        SetWindowTextW(GetDlgItem(hwnd, ID_ERROR as i32), text.as_ptr());
    }

    // SAFETY: hwnd valid; called only from WM_COMMAND IDOK.
    unsafe fn submit(hwnd: Hwnd) {
        // Read all controls into a form; validation belongs to wizard/config.
        let form = WizardForm {
            wallet: text_of(hwnd, ID_WALLET),
            pool: text_of(hwnd, ID_POOL),
            // Profile radio: anything but Eco/Max falls back to Balanced.
            profile: if checked(hwnd, ID_ECO) {
                Profile::Eco
            } else if checked(hwnd, ID_MAX) {
                Profile::Max
            } else {
                Profile::Balanced
            },
            // Mode radio: anything but Always means When idle.
            mode: if checked(hwnd, ID_ALWAYS) {
                Mode::Always
            } else {
                Mode::Idle
            },
            autostart: checked(hwnd, ID_AUTOSTART),
            // Password read as-is; trimming would change the user's lock.
            password: text_of(hwnd, ID_PASSWORD),
        };
        // Hold the state lock during apply so the result cannot race another wnd_proc.
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(state) = guard.as_mut() {
            // Apply on top of base: fields the wizard does not edit are preserved.
            // 16-byte salt from the runner OS RNG token; failure = shown error.
            let salt = match crate::runner::random_token() {
                Ok(token) => match token.get(..32) {
                    Some(salt) => salt.to_owned(),
                    None => {
                        show_error(hwnd, "random token too short");
                        return;
                    }
                },
                Err(e) => {
                    show_error(hwnd, &e);
                    return;
                }
            };
            match form.apply(&state.base, &salt) {
                // Success: store the result, release the lock, close the window.
                Ok(config) => {
                    state.result = Some(config);
                    drop(guard);
                    DestroyWindow(hwnd);
                }
                // Validation failure: show the error, window stays open.
                Err(message) => show_error(hwnd, &message),
            }
        }
    }

    // SAFETY: called by the OS on the UI thread; hwnd/msg from a valid queue.
    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        match msg {
            // Button command; control ID is in the low 16 bits of w_param.
            WM_COMMAND => {
                match w_param & 0xffff {
                    // Save/Enter: submit the form.
                    IDOK => submit(hwnd),
                    // Cancel/Esc: close with no result.
                    IDCANCEL => {
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                0
            }
            // Window X button = cancel.
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            // Control colors requested by the OS on every repaint.
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                // OLED black, white text. COLORREF 0x00BBGGRR.
                SetTextColor(w_param as *mut c_void, 0x00FF_FFFF);
                SetBkColor(w_param as *mut c_void, 0x0000_0000);
                GetStockObject(4) as Lresult // BLACK_BRUSH
            }
            // Window destroyed: end the message loop.
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            // Other messages: default Windows behavior.
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    // Password dialog state: result None = cancelled/not yet OK.
    static PROMPT: Mutex<Option<Option<String>>> = Mutex::new(None);
    // One modal dialog at a time: nested modal loops dispatch tray
    // messages, so a second dialog would overwrite PROMPT/STATUS_REFRESH.
    static DIALOG_OPEN: AtomicBool = AtomicBool::new(false);

    // RAII guard; None when a dialog is already open.
    struct DialogGuard;
    impl DialogGuard {
        fn acquire() -> Option<Self> {
            // swap returns the previous value; true = already open.
            if DIALOG_OPEN.swap(true, Ordering::SeqCst) {
                None
            } else {
                Some(Self)
            }
        }
    }
    impl Drop for DialogGuard {
        fn drop(&mut self) {
            DIALOG_OPEN.store(false, Ordering::SeqCst);
        }
    }

    // SAFETY: called by the OS on the UI thread; hwnd/msg from a valid queue.
    unsafe extern "system" fn prompt_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        match msg {
            // OK: take the password edit contents, then close.
            WM_COMMAND if w_param & 0xffff == IDOK => {
                let value = text_of(hwnd, ID_PASSWORD);
                *PROMPT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Some(value));
                DestroyWindow(hwnd);
                0
            }
            // Cancel/X: close with no result.
            WM_COMMAND if w_param & 0xffff == IDCANCEL => {
                DestroyWindow(hwnd);
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            // Same colors as the wizard: OLED black, white text.
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                SetTextColor(w_param as *mut c_void, 0x00FF_FFFF);
                SetBkColor(w_param as *mut c_void, 0x0000_0000);
                GetStockObject(4) as Lresult
            }
            // Destroyed: end this dialog's loop.
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    /// Small modal-loop password dialog; None if cancelled/creation fails.
    pub fn prompt_password(title: &str) -> Option<String> {
        // A dialog is already open: fail closed, do not nest.
        let _guard = DialogGuard::acquire()?;
        // Reset the result before the window is created.
        *PROMPT.lock().unwrap_or_else(|e| e.into_inner()) = None;
        // SAFETY: handles null-checked; wide() alive during FFI calls.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class_name = wide("TenaxLockWindow");
            // OLED black background, same as the wizard.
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
            // Class may already be registered from a previous prompt.
            RegisterClassW(&class);
            let title_wide = wide(title);
            // Fixed small window: label, edit, two buttons.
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
            // Creation failure = cancelled; caller rejects the action (fail-closed).
            if hwnd.is_null() {
                return None;
            }
            // Label + dotted password edit.
            control(
                hwnd,
                instance,
                "STATIC",
                "Lock password",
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
            // OK is default (Enter), Cancel next to it.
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
                hwnd, instance, "BUTTON", "Cancel", WS_TABSTOP, 230, 84, 80, 28, IDCANCEL,
            );
            // Focus straight to the password edit.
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
            // Loop until WM_DESTROY; Tab/Enter/Esc get dialog behavior.
            loop {
                let result = GetMessageW(&mut msg, null_mut(), 0, 0);
                // Error/quit both end the dialog.
                if result <= 0 {
                    break;
                }
                if IsDialogMessageW(hwnd, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        // Take the result; outer None = cancelled.
        PROMPT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .flatten()
    }

    // Status refresh callback from the tray; dropped when the window closes.
    type StatusRefresh = Box<dyn FnMut() -> Vec<String> + Send>;
    static STATUS_REFRESH: Mutex<Option<StatusRefresh>> = Mutex::new(None);

    // SAFETY: hwnd is a valid status window; text replaced whole each refresh.
    unsafe fn refresh_status_text(hwnd: Hwnd) {
        // Call the callback without holding the lock during SetWindowTextW.
        let lines = {
            let mut guard = STATUS_REFRESH.lock().unwrap_or_else(|e| e.into_inner());
            match guard.as_mut() {
                Some(refresh) => refresh(),
                None => return,
            }
        };
        // Join lines with CRLF: Windows multiline EDIT requires it.
        let text = wide(&lines.join("\r\n"));
        SetWindowTextW(GetDlgItem(hwnd, ID_STATUS_TEXT as i32), text.as_ptr());
    }

    // SAFETY: called by the OS on the UI thread; hwnd/msg from a valid queue.
    unsafe extern "system" fn status_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: Wparam,
        l_param: Lparam,
    ) -> Lresult {
        match msg {
            // 2s timer: refresh text from the latest tray data.
            WM_TIMER if w_param == STATUS_TIMER => {
                refresh_status_text(hwnd);
                0
            }
            // Close/Esc/X: window disappears, tray keeps running.
            WM_COMMAND if w_param & 0xffff == IDCANCEL => {
                DestroyWindow(hwnd);
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            // Same colors as the wizard: OLED black, white text.
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORBTN => {
                SetTextColor(w_param as *mut c_void, 0x00FF_FFFF);
                SetBkColor(w_param as *mut c_void, 0x0000_0000);
                GetStockObject(4) as Lresult
            }
            // Destroyed: timer off, callback dropped, loop ends.
            WM_DESTROY => {
                KillTimer(hwnd, STATUS_TIMER);
                *STATUS_REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = None;
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    /// Show status in a modal loop; refresh only while open.
    pub fn show_status<F>(refresh: F)
    where
        F: FnMut() -> Vec<String> + Send + 'static,
    {
        // A dialog is already open: do not nest modal loops.
        let Some(_guard) = DialogGuard::acquire() else {
            return;
        };
        // Install the callback before the window is created.
        *STATUS_REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(refresh));
        // SAFETY: handles null-checked; wide() alive during FFI calls.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class_name = wide("TenaxStatusWindow");
            // OLED black background, same as the wizard.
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
            // Class may already be registered from a previous opening.
            RegisterClassW(&class);
            let title = wide("Tenax — Status");
            // Fixed small 380x300 window.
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
            // Creation failure: drop the callback, tray keeps running.
            if hwnd.is_null() {
                *STATUS_REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return;
            }
            // Read-only multiline status text, window-wide.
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
            // Close button; Esc/X also close.
            control(
                hwnd,
                instance,
                "BUTTON",
                "Close",
                WS_TABSTOP | WS_GROUP | BS_DEFPUSHBUTTON,
                250,
                218,
                90,
                28,
                IDCANCEL,
            );
            // Initial fill immediately, then a 2s timer while open.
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
            // Loop until closed; tray messages still dispatched by the OS.
            loop {
                let result = GetMessageW(&mut msg, null_mut(), 0, 0);
                // Error/quit both end the status window.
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

    /// Show the wizard; Ok(None) = cancelled by the user.
    pub fn run_wizard(base: &Config) -> Result<Option<Config>, String> {
        // Initial control values from the existing config.
        let form = WizardForm::from_config(base);
        // Install state before the window is created so wnd_proc is ready.
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(State {
            base: base.clone(),
            result: None,
        });
        // SAFETY: handles null-checked; wide() strings alive during FFI calls.
        unsafe {
            let instance = GetModuleHandleW(null());
            let class_name = wide("TenaxWizardWindow");
            // OLED black background for the whole window.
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
            // Class may already be registered from a previous call.
            RegisterClassW(&class);
            let title = wide("Tenax — Setup");
            // Fixed 560x540 window: one page, no resize.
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
            // Window creation failure: stop before controls/loop are installed.
            if hwnd.is_null() {
                return Err("failed to create wizard window".to_owned());
            }

            // Helper for a form-wide static label at position y.
            let label = |text: &str, y: i32, h: i32| {
                control(hwnd, instance, "STATIC", text, SS_LEFT, 20, y, 500, h, 0)
            };
            // Wallet block: label, edit, format hint.
            label("Public XMR wallet", 16, 20);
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
            // Pool block: label, edit, payout warning.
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
            // Profile radio group; WS_GROUP on the first item opens the group.
            label("Profile", 190, 20);
            control(
                hwnd,
                instance,
                "BUTTON",
                "Eco",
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
                "Balanced",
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
                "Max",
                BS_AUTORADIOBUTTON,
                270,
                212,
                120,
                24,
                ID_MAX,
            );
            // Mining mode radio group.
            label("Mode", 244, 20);
            control(
                hwnd,
                instance,
                "BUTTON",
                "Always",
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
                "When idle",
                BS_AUTORADIOBUTTON,
                140,
                266,
                120,
                24,
                ID_IDLE,
            );
            // Autostart checkbox, own group so radio arrows do not stray into it.
            control(
                hwnd,
                instance,
                "BUTTON",
                "Start at Windows login",
                WS_TABSTOP | WS_GROUP | BS_AUTOCHECKBOX,
                20,
                300,
                260,
                24,
                ID_AUTOSTART,
            );
            // Lock block: label, password edit, forgotten-password warning.
            label("Lock password (min 6)", 330, 20);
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
            // Donate note + empty error label below it.
            label(DONATE_NOTE, 406, 20);
            control(
                hwnd, instance, "STATIC", "", SS_LEFT, 20, 428, 500, 36, ID_ERROR,
            );
            // Save = default button (Enter); Cancel next to it.
            control(
                hwnd,
                instance,
                "BUTTON",
                "Save",
                WS_TABSTOP | WS_GROUP | BS_DEFPUSHBUTTON,
                330,
                472,
                90,
                30,
                IDOK,
            );
            control(
                hwnd, instance, "BUTTON", "Cancel", WS_TABSTOP, 430, 472, 90, 30, IDCANCEL,
            );

            // Initial radio/checkbox checks from the config form.
            set_checked(hwnd, ID_ECO, form.profile == Profile::Eco);
            set_checked(hwnd, ID_BALANCED, form.profile == Profile::Balanced);
            set_checked(hwnd, ID_MAX, form.profile == Profile::Max);
            set_checked(hwnd, ID_ALWAYS, form.mode == Mode::Always);
            set_checked(hwnd, ID_IDLE, form.mode == Mode::Idle);
            set_checked(hwnd, ID_AUTOSTART, form.autostart);
            // Initial focus on wallet: the first field the user fills in.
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
            // Message loop until PostQuitMessage from WM_DESTROY.
            loop {
                let result = GetMessageW(&mut msg, null_mut(), 0, 0);
                // -1 = GetMessageW error, not quit.
                if result == -1 {
                    return Err("wizard message loop failed".to_owned());
                }
                // 0 = WM_QUIT: exit the loop, take the result below.
                if result == 0 {
                    break;
                }
                // Tab, Enter, Esc, radio arrows: standard dialog behavior.
                if IsDialogMessageW(hwnd, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        // take() clears the state; None result = user cancelled.
        let state = STATE.lock().unwrap_or_else(|e| e.into_inner()).take();
        Ok(state.and_then(|s| s.result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashrate_units() {
        // H/kH/MH thresholds and unreadable values.
        assert_eq!(format_hashrate(None), "-");
        assert_eq!(format_hashrate(Some(950.0)), "950 H/s");
        assert_eq!(format_hashrate(Some(1234.5)), "1.23 kH/s");
        assert_eq!(format_hashrate(Some(2_500_000.0)), "2.50 MH/s");
    }

    #[test]
    fn uptime_format() {
        // Hours may exceed 24; None becomes a dash.
        assert_eq!(format_uptime(None), "-");
        assert_eq!(format_uptime(Some(3661)), "1h 1m 1s");
    }
}
