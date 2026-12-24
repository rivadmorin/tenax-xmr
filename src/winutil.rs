//! Util Win32 bersama untuk `window` dan `tray_glue`.
//! Tanggung jawab: helper string FFI kecil saja.
//! Bukan: logika UI, tray, atau engine. Dependensi: std saja.
//! Titik ekstensi: helper FFI murni lain yang dipakai >=2 modul UI.

/// UTF-16 NUL-terminated untuk API `*W` Win32. Buffer harus hidup
/// selama pointer dipakai pemanggil; jangan simpan pointer-nya.
pub(crate) fn wide(value: &str) -> Vec<u16> {
    // Encode UTF-16 lalu tempel NUL: syarat string API *W Win32.
    value.encode_utf16().chain([0]).collect()
}
