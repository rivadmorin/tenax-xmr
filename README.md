# Tenax (tenax-xmr)

Latin for tenacious, holding fast. Monero (XMR) miner for Windows 10/11
x64: a thin Rust tray manager around official pinned XMRig, pool HashVault
(pool.hashvault.pro:443, backup pool.hashvault.sh:443, TLS).

## Status: v0.1, not ready to mine

Do not mine with this build until the Defender/SmartScreen test gate
passes (docs/defender-test-checklist.md). Private unsigned binary, no OV
certificate: SmartScreen will warn, that is expected. A Defender
malware/PUA detection blocks release; Tenax never changes Defender
settings or adds exclusions.

Done: dependency-free config.toml parser, HashVault preset, CPU profiles
Hemat/Seimbang/Maksimal, XMRig JSON generator, doctor + config-example,
first-run setup wizard (native Win32), native tray supervising XMRig
(Start/Pause/Resume, klik kiri/menu Status jendela status+hashrate,
idle/battery pause, limited restart, live hashrate
label, single instance, job object), Windows CI green (fmt/clippy/test/
build, 5MB exe budget, artifact ~218 KB), release packaging workflow
with pinned XMRig 6.27.0 (`xmrig-6.27.0-windows-x64.zip`, SHA-256
verified from official SHA256SUMS), autostart/update-check/uninstall
commands, Windows version resource + icon.

Not yet: Defender/SmartScreen/PUA test pass on clean Windows 10/11,
visual test of wizard/tray on real Windows, TLS fingerprint pin
(optional config, empty = XMRig certificate validation only).

## Use

Commands: `doctor`, `config-example`, `tray`, `autostart-on`,
`autostart-off`, `update` (report only), `uninstall` (asks about config).
Verify the archive against SHA256SUMS before extracting. First run opens
the setup wizard and writes config.toml next to tenax.exe (public wallet
only, never a seed/private key).

Own computer only, or with the owner's permission. Tenax never asks for
a seed or private key. No WinRing0, no MSR mod, no installer/packer.

## Kunci password

Wizard setup pertama wajib password kunci (min 6). Yang disimpan hanya
`lock = "salt:hash"` (SHA-256 salt acak, 100k iterasi) di config.toml;
plaintext tak pernah disimpan/dicetak. Dilindungi: tray Pause, Exit, dan mematikan Autostart
(dialog password), CLI `autostart-off` dan `uninstall` (prompt stdin;
echo terlihat di terminal, itu batasnya). Start/Resume/status bebas.
Config lama tanpa lock tetap jalan; `doctor` memberi WARN belum dipasang.
Lupa password = hapus config.toml lalu setup ulang.

Batas jujur: kunci hanya cegah klik/perintah sembarang. Orang dengan
akses admin atau file config tetap bisa kill proses Tenax/XMRig atau
menghapus config. Ini bukan enkripsi dan bukan anti-tamper.

## Persistensi (restart/shutdown/sleep)

Wizard default autostart **nyala** (bisa dimatikan; mematikan wajib
kunci). Mekanisme utama Scheduled Task user `Tenax`: trigger logon +
delay 30 detik (jaringan siap), restart-on-failure 3x tiap 1 menit
(tray crash hidup lagi; Exit bersih tidak dihidupkan), baterai tidak
menghentikan task, tanpa admin/service. Task gagal dipasang ->
fallback registry Run HKCU. Tray mulai dengan config autostart nyala
memasang ulang task yang hilang (self-heal). `doctor` menampilkan
desired state + autostart yang benar-benar terpasang.

Keinginan user disimpan atomik di `tenax.state` samping config:
`running` (Start/Resume), `paused` (Pause manual), `stopped` (Exit
sengaja lewat kunci). Shutdown/restart Windows tanpa Exit: engine
stop bersih, desired tak berubah, login berikutnya mining lanjut
(tunduk mode idle/baterai). Exit sengaja: tetap berhenti sampai
Start manual. Pause manual: tetap jeda setelah reboot. Crash/kill
tray: state terakhir berlaku, task menghidupkan tray lagi. Bangun
dari sleep/hibernate: status basi dibuang, engine dicek/dihidupkan
seketika. Explorer restart: ikon tray dipasang lagi.

Batas jujur: mining lanjut **setelah login user**, bukan sebelum
login (itu butuh service admin; sengaja tidak dipakai, risiko
Defender). Laptop mati total tentu berhenti. User/admin tetap bisa
mematikan task/proses/file state secara manual; kunci hanya cegah
klik/perintah sembarang lewat Tenax.

## Peta modul

Satu binary, nol dependensi runtime (winres hanya build-dependency).
Aturan arah dependensi: modul daun tidak impor modul di atasnya;
`main` satu-satunya yang tahu semua. Header `//!` tiap file adalah
kontrak modulnya (tanggung jawab, bukan tanggung jawab, ekstensi).

| Modul | Tugas | Dependensi |
|---|---|---|
| `config` | tipe/default/parser config.toml, validasi, allowlist pool | lock |
| `lock` | SHA-256 murni, hash password+salt iterasi, verifikasi | std |
| `engine` | Config -> JSON XMRig (murni, tanpa I/O) | config |
| `runner` | policy supervisor, spawn/stop XMRig, status API lokal | config |
| `platform` | sinyal idle/baterai, job object, menu_state murni | runner (tipe) |
| `wizard` | logika form setup (bebas Win32) | config, lock |
| `window` | jendela wizard + dialog password native Win32 | config, wizard, runner, winutil |
| `tray_glue` | tray + App runtime, Event -> Supervisor -> Action | config, engine, platform, release, runner, state, winutil |
| `winutil` | helper string FFI bersama (Windows) | std |
| `doctor` | laporan diagnostik dasar | config, engine |
| `doctor_security` | cek keamanan file instalasi (baca-saja) | config |
| `state` | desired state persisten running/paused/stopped | std |
| `release` | autostart task/registry, update check, uninstall | std + schtasks/reg/curl |
| `main` | routing CLI, folder dasar | semua |

Alur data:

```text
config.toml --config::parse/validate--> Config
Config + token acak --engine::xmrig_config_json--> engine/runtime.json
tray_glue: klik menu + sinyal platform --Event--> runner::Supervisor
Supervisor --Action--> spawn/stop xmrig.exe (job object platform)
xmrig HTTP API 127.0.0.1+token --runner::fetch_status--> label tray
```

Spawn/kill hanya dari `Action` hasil `Supervisor::decide`; jangan
jalankan/hentikan engine dari UI langsung.

## Mengembangkan

- Modul baru: file `src/<nama>.rs` + header `//!` (tanggung jawab,
  bukan tanggung jawab, dependensi, titik ekstensi) + `mod` di main +
  baris tabel di atas. Logika murni pisahkan dari I/O/FFI agar ter-test.
- Perintah CLI baru: cabang match di `main`, implementasi di modul
  pemilik, baris help, dokumentasi di README.
- Field config baru: field + kunci parser + `to_toml` + validasi +
  `config.example.toml` + test round-trip. Profil baru: varian
  `Profile` + hint + label wizard. Pool baru: keputusan keamanan,
  ubah allowlist di `config::validate_pools` + test + DESIGN.
- Item menu tray baru: ID + handler Event di tray_glue + `menu_state`.
- Unsafe/FFI: komentar `SAFETY` invariant di titiknya; struct
  `repr(C)` persis layout Win32, string `winutil::wide` harus hidup
  selama pointer dipakai.

Build/test (Windows atau CI): `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings`, `cargo test`,
`cargo build --release`. CI `.github/workflows/ci.yml` menjalankan
semuanya + gerbang ukuran tenax.exe maks 5MB. Release:
`.github/workflows/release.yml` (workflow_dispatch / tag `v*`) mengambil
XMRig resmi terpin dari `packaging/xmrig.pin`, verifikasi SHA-256
(gagal tertutup bila mismatch), kemas `tenax-windows-x64.zip` +
`SHA256SUMS`. Naikkan pin hanya dari SHA256SUMS rilis resmi.

Gerbang rilis: checklist Defender di
`docs/defender-test-checklist.md` harus lolos di Windows 10/11 bersih
sebelum build disebut siap mining. Deteksi CoinMiner/PUA = rilis
ditahan, ajukan file persis ke Microsoft, jangan samarkan binary.

## License

Tenax: MIT, see LICENSE. XMRig: GPL-3.0, own license in engine/.
XMRig binary is never stored in this repo; it is fetched from the
official release at packaging time and checksum-verified.
