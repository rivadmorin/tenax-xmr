# Desain Tenax (`tenax-xmr`)

Status: repo privat, v0.1 terintegrasi (engine + wizard + tray +
packaging), CI Windows hijau (fmt/clippy/test/build, artifact ~218 KB),
pin XMRig 6.27.0 terisi dari SHA256SUMS resmi (aset
`xmrig-6.27.0-windows-x64.zip`), workflow rilis ada. Belum siap mining:
uji Defender/SmartScreen/PUA Windows bersih + uji visual belum lolos.
Tanggal: Kamis, 24 Desember 2026.

Nama **Tenax** berasal dari bahasa Latin: ulet, menggenggam kuat, tidak mudah lepas.

## Tujuan

Memakai komputer dan laptop pribadi yang sedang tidak terpakai untuk mining Monero (XMR), dengan filosofi:

- cepat;
- sederhana;
- portabel di Windows;
- pemasangan dan penggunaan semudah sekali klik;
- terlihat, dapat dihentikan, dan dapat dihapus dengan bersih.

Inspirasi fungsionalnya adalah kemudahan konfigurasi dan pembatasan sumber daya pada `silent-XMR-miner`.

## Keputusan utama

### Rust sebagai pengelola, XMRig sebagai mesin

`tenax` tidak menulis ulang RandomX. Aplikasi Rust bertugas:

1. menjalankan wizard pertama;
2. membuat konfigurasi XMRig;
3. menjalankan dan mengawasi proses XMRig;
4. menampilkan status dan hashrate;
5. mengatur autostart bila pengguna memilihnya;
6. memeriksa pembaruan;
7. menyediakan uninstall bersih.

Alasannya sederhana: kecepatan mining ditentukan RandomX, cache CPU, RAM, huge pages, dan XMRig. Rust yang tipis memberi overhead kecil tanpa mengorbankan hashrate. Menulis miner RandomX baru akan besar, lama, dan berisiko lebih lambat.

Proses, folder, konfigurasi, dan status mining harus mudah ditemukan pengguna. Aplikasi hanya dipasang pada komputer milik pengguna atau dengan izin pemiliknya.

## Pengalaman pengguna

### Pemasangan

v0.1 hanya Windows 10/11 x64. Rilis berupa satu arsip portabel:

```text
tenax-windows-x64.zip
SHA256SUMS
```

Fokus proyek hanya Windows. Platform lain di luar cakupan desain ini.

Isi arsip:

```text
tenax.exe
engine/xmrig.exe
engine/LICENSE-XMRig
config.example.toml
README.md
```

Pengguna mengekstrak arsip lalu mengeklik `tenax`. Tidak perlu memasang Rust, Python, Visual C++ runtime tambahan, atau layanan sistem untuk mode dasar.

XMRig tidak disimpan sebagai binary di repo. CI rilis mengambil versi XMRig resmi yang dipin, memverifikasi SHA-256 yang dipin, lalu mengemasnya bersama lisensi dan tautan sumbernya. Ini menjaga repo bersih dan rilis tetap sekali klik, termasuk saat komputer target sedang offline setelah arsip dipindahkan.

### Wizard pertama

Wizard hanya menanyakan hal yang benar-benar diperlukan:

1. alamat wallet XMR publik;
2. pool terisi HashVault; pengguna tetap dapat mengganti endpoint sendiri;
3. profil CPU: Hemat, Seimbang, atau Maksimal;
4. mode jalan: selalu atau hanya saat komputer idle;
5. autostart saat login: ya atau tidak, default ya (persisten).

Seed phrase dan private key tidak pernah diminta.

Setelah wizard selesai, mining langsung dimulai dan aplikasi tinggal di system tray Windows. Pengaturan tersimpan dalam satu file yang dapat dibaca manusia.

### Tray Windows

Tray wajib sejak v0.1 dan menjadi antarmuka utama:

- klik kiri ikon: jendela status kecil;
- klik kanan ikon: menu Start/Pause/Resume, profil CPU, mode idle/always, Settings, Logs, autostart, Check update, Exit;
- tooltip: status, hashrate, profil, dan pool;
- ikon berbeda untuk mining, pause, dan error;
- menutup jendela status mengembalikan aplikasi ke tray;
- Exit dari menu menghentikan XMRig dengan bersih lalu menutup aplikasi;
- menjalankan `tenax.exe` kedua kali membuka status instance yang sudah berjalan, bukan membuat miner kedua;
- ikon ditambahkan kembali setelah Windows Explorer restart;
- notifikasi hanya untuk perubahan status penting dan error, bukan laporan berkala.

Jendela setup dan status memakai kontrol native Windows, hitam-putih monokrom, label pendek, dan hanya informasi penting di permukaan. Detail masuk ke Logs. Tidak memakai Electron, Tauri, webview, atau framework GUI besar.

### Penggunaan harian

Perintah minimum:

```text
tenax          # wizard bila belum ada config, lalu mulai
tenax status   # status, hashrate, pool, uptime
tenax stop     # berhenti bersih
tenax config   # ubah wallet, pool, profil, mode
tenax doctor   # cek CPU, RAM, huge pages, engine, pool
tenax update   # cek dan pasang pembaruan setelah konfirmasi
tenax uninstall
```

CLI tetap tersedia untuk diagnosis dan otomasi, tetapi penggunaan normal tidak membutuhkan konsol.

## Profil sumber daya

| Profil | Target thread | Perilaku |
| --- | ---: | --- |
| Hemat | sekitar 25% | prioritas rendah, cocok laptop |
| Seimbang | sekitar 50% | default |
| Maksimal | hingga 100% | untuk komputer khusus mining |

Persentase adalah target jumlah thread, bukan janji persentase CPU yang tepat. RandomX juga dibatasi cache: kebutuhan acuan XMRig adalah 2 MB L3 per thread, dataset fast mode sekitar 2.080 MB per NUMA node, dan cache awal 256 MB. Karena itu CPU dengan banyak thread belum tentu dapat memakai semuanya secara efisien.

Mode RAM:

- RAM cukup: RandomX fast mode.
- RAM sempit: light mode, dengan peringatan bahwa hashrate turun jauh.
- Huge pages diaktifkan bila sistem mengizinkan. XMRig menyebut kenaikan hashrate tipikal 20–30%, dan RandomX dapat naik hingga 50%.
- MSR mod tidak dipakai. `WinRing0x64.sys` tidak dikemas. Huge pages hanya dipakai bila Windows mengizinkannya tanpa driver tambahan.

## Aturan jalan dan berhenti

Default aman:

- pause saat laptop memakai baterai;
- mode idle memakai `pause-on-active` bawaan XMRig, default resume setelah 300 detik tanpa aktivitas;
- satu instance saja per pengguna;
- bila XMRig crash, restart terbatas dengan jeda bertambah, lalu berhenti dan tampilkan error;
- Ctrl+C atau `tenax stop` menghentikan XMRig dengan bersih;
- autostart default nyala dari wizard, mematikan wajib kunci password;
- uninstall menghapus autostart dan file aplikasi, lalu menanyakan apakah konfigurasi/wallet address ikut dihapus.

Pembatas suhu belum masuk v0.1. Suhu CPU di Windows tidak selalu tersedia tanpa driver atau hak khusus. Janji palsu lebih buruk daripada fitur yang ditunda. Perlindungan v0.1 adalah profil CPU, pause baterai, dan mode idle. Pembatas suhu menjadi kandidat lanjutan setelah diuji pada perangkat pengguna.

## Pool

Pool preset v0.1 adalah HashVault:

```text
utama:    pool.hashvault.pro:443
cadangan: pool.hashvault.sh:443
TLS:      aktif, sertifikat dipin dengan fingerprint
fee pool: 0,9% menurut halaman HashVault saat desain dibuat
payout:   minimum dapat diatur mulai 0,001 XMR; default wallet 0,11 XMR
```

HashVault memilih server berdasarkan posisi geografis dari hostname utama. Domain `.sh` adalah mirror cadangan resmi untuk pool, akun, saldo, statistik, dan API yang sama; HashVault menganjurkan domain itu dimasukkan sebagai failover.

Wizard harus mengingatkan pengguna menurunkan threshold payout di dashboard HashVault bila hashrate kecil. Minimum 0,001 XMR bukan default; tanpa diubah, payout menunggu 0,11 XMR.

Fingerprint TLS tidak ditulis dari ingatan. Saat implementasi, fingerprint diambil dari konfigurasi resmi HashVault yang berlaku, diuji terhadap kedua endpoint, lalu dipin di kode dan dicatat di catatan rilis. Bila fingerprint berubah, aplikasi gagal tertutup dan menampilkan error yang jelas.

P2Pool tidak masuk MVP. P2Pool menarik karena terdesentralisasi dan tanpa fee pool, tetapi membutuhkan `monerod` dan proses P2Pool yang tersinkron. Itu bertentangan dengan tujuan portabel dan sekali klik pada laptop lama. P2Pool dapat menjadi mode lanjutan untuk satu komputer utama, bukan dipasang di setiap laptop.

## Konfigurasi

Satu file `config.toml` di folder aplikasi untuk mode portabel:

```toml
wallet = "ALAMAT_XMR_PUBLIK"
worker = "laptop-1"
pool = "pool.hashvault.pro:443"
pool_backup = "pool.hashvault.sh:443"
tls = true

profile = "balanced"       # eco | balanced | max
mode = "idle"              # always | idle
idle_seconds = 300
pause_on_battery = true
autostart = true
donate_level = 1
```

`donate_level` adalah donasi bawaan XMRig dan harus ditampilkan terang-terangan di wizard.

Konfigurasi XMRig dihasilkan dari file ini. Pengguna tidak perlu mengedit JSON XMRig secara manual.

## Arsitektur kode

Satu crate Rust, tanpa workspace dan tanpa plugin:

```text
src/
  main.rs       # CLI dan alur utama
  config.rs     # baca, validasi, tulis config.toml
  engine.rs     # buat config XMRig, jalankan, awasi, hentikan
  doctor.rs     # cek perangkat dan engine
  platform.rs   # autostart dan path Windows
  tray.rs       # ikon tray, menu, tooltip, notifikasi
  window.rs     # jendela setup dan status native Windows
  update.rs     # cek rilis dan verifikasi checksum
```

Scaffold awal memakai nol dependensi eksternal: parser konfigurasi kecil,
generator JSON XMRig, dan tray Win32 langsung lewat FFI `std`. Dependensi
hanya ditambah bila kebutuhan nyata membuktikannya, misalnya verifikasi
checksum pembaruan atau klien HTTPS.

Tidak memakai async runtime besar hanya untuk mengawasi satu proses anak. Thread standar dan polling ringan cukup.

Status diambil dari HTTP API XMRig yang hanya bind ke `127.0.0.1`, memakai token acak per instalasi. API tidak dibuka ke LAN pada MVP.

## Fokus Windows dan rilis

Target hanya Windows 10/11 x64. Repo dibuat privat terlebih dahulu.

CI GitHub Actions:

- `cargo fmt --check`;
- `cargo clippy -- -D warnings`;
- `cargo test`;
- build release Windows x64;
- ambil XMRig resmi versi terpin;
- verifikasi SHA-256 XMRig;
- kemas arsip portabel;
- hasilkan `SHA256SUMS`;
- unggah artefak hanya untuk tag rilis.

### Gerbang Windows Defender dan SmartScreen

Target rilis privat adalah `tenax.exe` bersih dari deteksi malware/PUA pada Windows 10/11 yang diperbarui. Sertifikat OV tidak dipakai. Karena binary tidak ditandatangani, peringatan SmartScreen tetap mungkin muncul dan diterima sebagai batas v0.1 privat. Target Defender adalah gerbang pengujian, bukan janji yang dapat diberikan hanya dari desain: Microsoft tidak menyediakan program known-list atau pencegahan false positive untuk developer.

Risiko terbesar bukan aplikasi Rust-nya, melainkan mesin mining. XMRig resmi dapat dikenali Defender sebagai CoinMiner/PUA karena kategori mining memang diawasi. Mengganti nama file, mengemas ulang, atau menyamarkan binary bukan solusi dan tidak dilakukan.

Syarat desain untuk menekan false alarm:

1. Binary tidak ditandatangani dan tidak memakai sertifikat OV. Tanda tangan self-signed juga tidak dipakai karena tidak membangun kepercayaan publik.
2. Metadata Windows lengkap dan konsisten: nama produk, perusahaan/penerbit, deskripsi, versi, dan ikon.
3. Tidak memakai packer, obfuscator, UPX, dropper, script installer, atau binary hasil modifikasi yang tidak jelas asal-usulnya.
4. `WinRing0x64.sys` tidak dikemas dan MSR mod dimatikan.
5. XMRig hanya diambil dari rilis resmi, versi dan SHA-256 dipin, lalu diverifikasi di CI.
6. Aplikasi tidak mengubah pengaturan Defender dan tidak membuat pengecualian sendiri.
7. Setiap kandidat rilis diuji pada VM Windows 10 dan Windows 11 bersih dengan Defender serta intelligence terbaru: unduh, ekstrak/pasang, jalankan wizard, mining, pause, autostart, update, dan uninstall.
8. Pengujian mencakup PUA protection mode audit dan block, SmartScreen, serta Smart App Control bila tersedia.
9. Bila `tenax.exe` atau installer terdeteksi, file persis yang dirilis diajukan sebagai software developer ke Microsoft Security Intelligence dan rilis ditahan sampai ada keputusan final.
10. Checksum, catatan rilis, dan asal XMRig diterbitkan bersama artefak.

Bila XMRig tetap terdeteksi sebagai CoinMiner/PUA setelah pengujian dan pengajuan ke Microsoft, v0.1 tidak boleh diklaim bebas false alarm. Pilihan yang tersisa harus diputuskan sebelum rilis: pengguna mengizinkan file secara manual di komputernya sendiri, mengganti strategi mesin mining, atau menunda rilis.

## Keamanan dan privasi

- Hanya alamat wallet publik yang disimpan.
- Tidak ada telemetri `tenax`.
- Tidak ada koneksi keluar selain pool, cek pembaruan yang diminta/disetujui, dan unduhan rilis.
- Pool memakai TLS bila endpoint mendukungnya.
- Pembaruan hanya dipasang setelah konfirmasi; checksum diverifikasi dan versi lama dipertahankan untuk rollback.
- File konfigurasi memakai ACL pengguna saat ini pada Windows.
- Log tidak mencatat token API.
- Nama worker default tidak memakai nama asli pengguna atau nomor seri perangkat.

## Uji kelayakan ekonomi

Sebelum mining 24 jam, `doctor` dan masa uji harus menjawab:

```text
hashrate stabil (H/s)
konsumsi tambahan dari dinding (W)
tarif listrik (Rp/kWh)
perkiraan XMR per hari
nilai hasil per hari
biaya listrik per hari
```

Rumus biaya:

```text
biaya/hari = watt_tambahan / 1000 × 24 × tarif_Rp_per_kWh
```

Laptop lama dapat menghasilkan XMR tetapi tetap rugi setelah listrik, panas, bunyi kipas, dan keausan baterai dihitung. Profil paling cepat belum tentu profil paling masuk akal; yang dicari adalah H/s per watt yang masih nyaman.

## Tahapan

### v0.1 — bukti jalan

- Windows x64;
- wizard jendela native Windows;
- tray dengan status, menu kontrol, tooltip, dan notifikasi error;
- konfigurasi TOML;
- XMRig terpin dalam arsip rilis;
- profil Hemat/Seimbang/Maksimal;
- pause baterai dan mode idle;
- status, stop, doctor, uninstall;
- autostart persisten (Scheduled Task logon + fallback registry);
- tes konfigurasi dan pembuatan config XMRig.

### v0.2 — pematangan Windows

- pembaruan terverifikasi;
- laporan kegagalan pool yang lebih rinci;
- hasil uji Defender dipantau pada setiap rilis.

### v0.3 — hanya bila terbukti perlu

- pembatas suhu per perangkat yang teruji;
- jadwal jam tertentu;
- dashboard LAN dengan autentikasi;
- mode P2Pool untuk komputer utama.

## Yang sengaja dilewati

- Menulis ulang RandomX dalam Rust.
- GUI besar, Electron, webview, database, akun pengguna, cloud dashboard.
- Mengelola banyak komputer dari satu server pada MVP.
- GPU mining.
- Koin selain XMR.

## Keputusan yang masih terbuka

1. Bila XMRig tetap terdeteksi CoinMiner/PUA, izin manual pengguna diterima atau strategi mesin diganti.

Keputusan terkunci Kamis, 24 Desember 2026: nama Tenax (`tenax-xmr`), fokus Windows, repo privat dulu, pool preset HashVault, tray wajib sejak v0.1, dan tanpa sertifikat OV.

## Sumber desain

- Repositori inspirasi: <https://github.com/operationalguy/silent-XMR-miner>
- Dokumentasi CPU XMRig: <https://xmrig.com/docs/miner/config/cpu>
- Panduan optimasi RandomX: <https://xmrig.com/docs/miner/randomx-optimization-guide>
- Dokumentasi huge pages: <https://xmrig.com/docs/miner/hugepages>
- Opsi command line XMRig: <https://xmrig.com/docs/miner/command-line-options>
- HashVault Monero: <https://hashvault.pro/monero>
- Microsoft, software developer FAQ: <https://learn.microsoft.com/en-us/defender-xdr/developer-faq>

## Kunci password

Setup pertama wajib password (min 6); config hanya menyimpan
`lock = "salt:hash"` (SHA-256 murni std, salt acak RNG OS, 100k
iterasi, modul `lock`). Tray Pause/Exit/mematikan Autostart dan CLI autostart-off/
uninstall wajib password benar bila lock terisi; Start/Resume bebas.
Config lama tanpa lock diizinkan, doctor WARN. Lupa = hapus
config.toml. Batas: cegah klik sembarang saja; akses admin/file
config tetap bisa kill proses/hapus config. Bukan enkripsi.

## Persistensi

Keputusan pemilik Kamis, 24 Desember 2026: Tenax tidak mati karena
komputer/laptop restart atau shutdown. Mekanisme tanpa admin/service
(service ditolak: butuh admin, risiko Defender):

- Scheduled Task user `Tenax`: trigger logon, delay 30 detik,
  restart-on-failure 3x/1 menit (tray crash hidup lagi, Exit bersih
  tidak), baterai tidak menghentikan, StartWhenAvailable. Gagal
  pasang (policy) -> fallback registry Run HKCU. Config autostart
  nyala + task hilang = tray memasang ulang saat mulai (self-heal).
- Desired state atomik di `tenax.state`: running/paused/stopped.
  Start/Resume=running, Pause=paused, Exit sengaja=stopped.
  Shutdown/restart (WM_ENDSESSION) stop engine bersih tanpa mengubah
  desired: login berikut mining lanjut seperti semula. Pause manual
  tetap jeda; Exit tetap berhenti sampai Start manual. File state
  rusak/hilang dibaca running (persisten adalah default).
- Engine crash: supervisor restart terbatas (sudah ada). Tray crash:
  restart-on-failure task. Sleep/hibernate bangun
  (WM_POWERBROADCAST): status basi dibuang, tick seketika. Explorer
  restart (TaskbarCreated): ikon tray dipasang lagi. Single-instance
  tetap: instance kedua ditolak.
- Batas: lanjut setelah login user, bukan sebelum login; laptop mati
  total berhenti; admin/user tetap bisa mematikan task/proses/file
  manual. Kunci password cegah mematikan lewat Tenax saja.

### Rencana penguatan persistensi

Status: desain yang disetujui pemilik Jumat, 25 Desember 2026 untuk
dicatat dulu; belum diimplementasikan. Baseline yang sudah ada:
autostart login, restart-on-failure, fallback registry, self-heal task,
desired state, lanjut sesudah shutdown/sleep, dan failover HashVault.

Urutan pengerjaan yang direkomendasikan:

#### Paket inti

1. **Trigger berkala 5 menit.** Scheduled Task `Tenax` mendapat trigger
   berkala selain logon, dengan `IgnoreNew` agar tidak membuat instance
   kedua. Bila proses tray dibunuh paksa sedangkan autostart nyala dan
   desired state bukan `stopped`, Tenax hidup lagi paling lambat pada
   trigger berikut. Desired `paused` menghidupkan tray dalam keadaan
   jeda, bukan memaksa mining. Exit sah dengan password
   (`stopped`), autostart mati, dan uninstall tidak dilawan.
2. **Heartbeat + watchdog.** Tenax menulis heartbeat atomik tiap
   60 detik: waktu, versi, desired state, status engine, pool,
   hashrate, dan jumlah restart. Supervisor menganggap engine macet
   bila API lokal basi atau hashrate nol terus-menerus selama ambang
   yang ditetapkan (awal: 5 menit) padahal kondisi seharusnya mining.
   Mode idle, pause baterai, pause manual, dan gangguan pool yang
   terdeteksi tidak dihitung sebagai macet. Guardian kelak memakai
   heartbeat basi >5 menit sebagai tanda tray tidak sehat.
3. **Backup config + state.** Sesudah config/state berhasil dibaca atau
   diubah, simpan salinan terakhir yang valid secara atomik beserta
   checksum. Bila file utama rusak, pulihkan hanya dari backup yang
   checksum dan parse-nya valid; file utama yang masih valid tidak
   pernah ditimpa backup lama. Backup lokal mengikuti ACL user dan
   tidak dikirim ke peer. Backup terenkripsi guardian tetap rencana
   terpisah di `docs/guardian-iroh.md`.
4. **Crash-loop backoff.** Restart engine/perbaikan yang gagal memakai
   jeda naik bertahap (awal: 1, 2, 4, 8, 16, lalu maks 30 menit).
   Penghitung reset sesudah stabil 30 menit. Circuit breaker mencegah
   loop restart menghabiskan CPU, menulis log, dan memberi status jelas
   di `doctor`; pemulihan tetap dicoba pada jeda berikut.
5. **Health log ringkas.** Log kejadian berputar maks 1 MB: mulai,
   berhenti sah, crash, restart, heartbeat macet, pemulihan config,
   perubahan desired state, dan sebab terakhir berhenti. `doctor`
   merangkum uptime, jumlah restart, kegagalan terakhir, dan kesehatan
   trigger/task. Log tidak memuat wallet, password, hash kunci, atau
   token API.

#### Tahap berikut

6. **Guardian + cache perbaikan offline.** Guardian terpisah menyimpan
   paket perbaikan bertanda tangan di folder berbeda. Bila
   `tenax.exe` atau `engine/xmrig.exe` hilang/rusak, guardian
   memverifikasi manifest + hash lalu memasang ulang tanpa menunggu
   peer/Iroh. Config, state, dan password kunci tidak ditimpa.
7. **Rollback A/B.** Simpan versi sehat terakhir sebagai slot cadangan.
   Versi baru wajib lolos gerbang heartbeat dan status engine; bila
   gagal dalam masa uji, kembali otomatis ke slot sehat dan catat
   sebabnya. Downgrade manual tetap keputusan user.
8. **Path self-heal.** Saat Tenax mulai dari lokasi baru dan autostart
   memang nyala, perbarui action Scheduled Task ke path `tenax.exe`
   yang sedang berjalan. Guardian menyimpan lokasi instalasi kanonis
   agar folder yang dipindah tidak membuat task menunjuk file hilang.
9. **Trigger sesi.** Unlock, koneksi/putus RDP, dan bangun dari
   sleep/hibernate memicu pemeriksaan ulang desired state, baterai,
   idle, ikon tray, dan kesehatan engine. Trigger sesi tidak mengubah
   Pause/Exit sah menjadi mining.
10. **Thermal + baterai guard.** Pause sebelum suhu/baterai mencapai
    batas kritis dan resume dengan hysteresis sesudah aman. Sensor
    suhu Windows yang tidak andal tidak boleh menjadi satu-satunya
    penentu; pembacaan harus teruji per perangkat dan kegagalan sensor
    dicatat, bukan diam-diam mematikan mining selamanya.

#### Batas dan penerimaan

- Tetap tanpa Windows Service/admin dan tanpa jalan sebelum login.
- Semua trigger, guardian, cache, dan log terlihat oleh user;
  uninstall menghapus trigger/guardian dan menanyakan nasib
  config/cache. Tenax tidak mengubah pengaturan Defender.
- Persistensi tidak melawan Exit sah, Pause manual, autostart mati,
  uninstall, atau admin yang sengaja menghapus komponen.
- Uji penerimaan minimum: bunuh tray paksa, bunuh/macetsimulasi
  engine, rusak config/state, crash berulang, pindah folder, unlock,
  RDP, sleep/resume, restart/shutdown, Exit sah, autostart mati, dan
  uninstall. Tiap skenario harus membuktikan desired state dihormati.

### Desain tahan banting

Status: disetujui pemilik Jumat, 25 Desember 2026 untuk dicatat di
desain dulu; belum diimplementasikan. Fokusnya persistensi dan
ketahanan terhadap crash, mati listrik, file rusak, proses macet,
update terputus, dan kegagalan sebagian.

Prinsip:

- Pisah proses dan tanggung jawab agar satu kegagalan tidak
  menjatuhkan semuanya.
- Semua operasi Start/Pause/Resume/Exit/repair/update idempotent:
  aman diulang sesudah crash.
- State transaksional dan terverifikasi; tidak ada file setengah
  tertulis yang dipercaya.
- Degradasi anggun: fitur yang gagal dimatikan/dibatasi, fungsi sehat
  tetap jalan, sebabnya terlihat di status/log/doctor.
- Persistensi tidak melawan Exit sah, Pause manual, autostart mati,
  uninstall, atau admin yang sengaja menghapus komponen.

Rancangan:

1. **Tiga proses terpisah.** Tray/UI, supervisor mining, dan guardian
   dipisah. UI macet tidak menghentikan mining; supervisor mati
   dihidupkan guardian; guardian mati dihidupkan Scheduled Task.
   Komunikasi lokal memakai kanal ber-ACL user dan pesan berversi.
2. **Windows Job Object untuk XMRig.** Engine dimasukkan ke job agar
   tidak menjadi proses yatim, proses anak ikut dibersihkan, dan batas
   CPU/RAM dapat ditegakkan. Identitas proses memakai PID + waktu
   pembuatan proses agar PID yang dipakai ulang tidak salah dibunuh.
3. **Intent journal.** Sebelum aksi penting, Tenax mencatat niat,
   generasi, dan tahap aksi. Crash di tengah Start/Pause/Exit/update/
   repair direkonsiliasi saat hidup lagi: selesaikan tahap yang aman
   atau rollback ke keadaan valid terakhir.
4. **State A/B + checksum + fsync.** Config/state disimpan bergantian
   ke dua slot dengan nomor generasi dan checksum, ditulis atomik dan
   di-fsync pada titik commit. Slot rusak ditolak; slot valid terbaru
   dipakai. Mati listrik saat menulis tidak merusak keduanya.
5. **Mirror state file + registry.** Ringkasan desired state dan
   generasi dicerminkan ke registry user sebagai cadangan bila file
   rusak, disk penuh, atau folder tidak bisa ditulis. Rekonsiliasi
   memilih generasi valid terbaru; mirror bukan tempat wallet,
   password, hash kunci, atau token.
6. **Mutual watchdog + fencing.** Tenax dan guardian saling memeriksa
   heartbeat. Lease kepemilikan dan nomor generasi mencegah proses
   lama yang bangun terlambat mengganggu instance baru atau membuat
   dua miner berjalan bersamaan.
7. **RegisterApplicationRestart.** Tenax mendaftarkan restart aplikasi
   Windows untuk crash/Windows Update sebagai lapis tambahan selain
   Scheduled Task dan fallback registry. Desired `stopped`, autostart
   mati, dan uninstall tetap tidak dilawan.
8. **Startup self-test + degraded mode.** Saat mulai, periksa config,
   state, hash binary/engine, izin folder, ruang disk, Scheduled
   Task, API lokal, DNS/TLS pool, dan heartbeat lama. Kegagalan
   menghasilkan mode aman/terbatas dengan sebab jelas, bukan mati
   total atau loop restart.
9. **Transaksi update/repair.** Tahap unduh, verifikasi manifest/hash,
   staging, pasang, uji heartbeat, commit, dan rollback dicatat di
   journal. File terkunci antivirus/proses lain dicoba ulang dengan
   backoff. Putus di tengah tidak meninggalkan instalasi setengah jadi.
10. **Isolasi XMRig.** Engine berjalan hak minimum, folder data
    terpisah dari binary, ACL user saja. Sandbox/restricted token
    yang lebih ketat hanya dipakai bila uji Windows membuktikan
    huge pages, jaringan pool, dan API lokal tetap bekerja.
11. **Tahan tekanan resource.** Prioritas proses di bawah normal,
    thread dinaikkan bertahap sesudah resume/start, dan pemantauan
    kebocoran RAM/handle/GDI. Tekanan resource menurunkan beban
    bertahap sebelum engine dipaksa restart.
12. **Black box lokal.** Ring buffer kejadian terakhir, health log
    berputar, Event Log Windows untuk kejadian penting, dan minidump
    lokal opsional. `doctor` menampilkan sebab mati terakhir, jumlah
    restart, MTTR pemulihan, dan komponen yang sedang degraded.
    Rahasia tidak masuk log/dump yang dibagikan.
13. **Uji kekacauan + soak test.** Matriks uji wajib: kill tray/
    supervisor/guardian/engine, proses macet, config/state dirusak,
    disk penuh/folder read-only, jam sistem melompat, jaringan/pool
    putus, Explorer mati, lock/unlock, RDP, sleep/hibernate/resume,
    Windows Update restart, update/repair terputus, file terkunci,
    dan soak test 72 jam. Tiap skenario membuktikan desired state,
    single-instance, rollback, dan tidak ada proses yatim.

Urutan implementasi yang direkomendasikan:

1. Job Object + identitas proses.
2. Intent journal + state A/B/checksum/fsync.
3. Startup self-test + degraded mode.
4. Uji kekacauan untuk paket inti.
5. Pisah supervisor/guardian + mutual watchdog/fencing.
6. Transaksi update/repair + black box lengkap.

