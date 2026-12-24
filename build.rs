// Build script: Windows version resource + icon (winres, build-dep only).
// Not a runtime dependency. Icon embedded so the repo stays text-only; written
// to assets/ only if missing. Non-Windows: no-op.
// Windows version resource + icon. No-op off Windows so CI/linux checks pass.
fn main() {
    // Rebuild only when the icon changes, not on every file touch.
    println!("cargo:rerun-if-changed=assets/tenax.ico");
    // Non-Windows no-op: Linux CI/tests do not need Windows resources.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // Icon embedded so repo stays text-only; written only if missing.
    // ICO bytes containing an embedded 32x32 PNG in the build script.
    const ICON: &[u8] = &[
        0, 0, 1, 0, 1, 0, 32, 32, 0, 0, 1, 0, 32, 0, 115, 0, 0, 0, 22, 0, 0, 0, 137, 80, 78, 71,
        13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 32, 0, 0, 0, 32, 8, 6, 0, 0, 0, 115,
        122, 122, 244, 0, 0, 0, 58, 73, 68, 65, 84, 120, 156, 237, 211, 177, 9, 0, 48, 16, 2, 64,
        247, 95, 58, 153, 33, 96, 248, 47, 78, 176, 246, 26, 147, 228, 12, 23, 0, 96, 41, 160, 29,
        0, 128, 250, 11, 30, 6, 254, 220, 16, 0, 0, 0, 0, 0, 0, 160, 88, 0, 128, 89, 192, 5, 28,
        180, 218, 108, 20, 58, 220, 179, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    // Write the icon only if missing; write errors are ignored here.
    if !std::path::Path::new("assets/tenax.ico").exists() {
        let _ = std::fs::create_dir_all("assets");
        let _ = std::fs::write("assets/tenax.ico", ICON);
    }
    // Windows resource: icon + metadata shown in Explorer.
    let mut res = winres::WindowsResource::new();
    // Exe icon from the same file as the rerun trigger above.
    res.set_icon("assets/tenax.ico");
    // Product name/description for Windows file properties.
    res.set("ProductName", "Tenax");
    res.set(
        "FileDescription",
        "Tenax - portable Windows tray miner for Monero",
    );
    // Company + copyright; engine license referenced to SOURCE.
    res.set("CompanyName", "Tenax");
    res.set(
        "LegalCopyright",
        "Copyright (c) Tenax. XMRig engine GPL-3.0, see engine/SOURCE-xmrig.txt",
    );
    // Original + internal filename so the resource is consistent.
    res.set("OriginalFilename", "tenax.exe");
    res.set("InternalName", "tenax");
    // FileVersion/ProductVersion come from Cargo package version via winres defaults.
    // Embed failure = hard build failure, not an exe without identity.
    res.compile().expect("embed Windows version resource");
}
