//! Shared Win32 utils for `window` and `tray_glue`.
//! Responsibility: small FFI string helpers only.
//! Not: UI, tray, or engine logic. Dependencies: std only.
//! Extension point: other pure FFI helpers used by >=2 UI modules.

/// NUL-terminated UTF-16 for Win32 `*W` APIs. The buffer must live
/// as long as the caller uses the pointer; do not store the pointer.
pub(crate) fn wide(value: &str) -> Vec<u16> {
    // Encode UTF-16 then append NUL: required for Win32 *W API strings.
    value.encode_utf16().chain([0]).collect()
}
