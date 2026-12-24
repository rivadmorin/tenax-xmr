# Audit Ponytail Ultra Tenax — Jumat, 25 Desember 2026

Ruang lingkup: `DESIGN.md`, `docs/guardian-iroh.md`,
`docs/package-c-plan.md`, kode `src/` (5.322 baris), CI/release,
packaging, fuzz. Audit baca-saja; tidak ada kode diubah oleh audit ini.
CI commit Paket A `e351d9f` masih berjalan saat audit dimulai, jadi
temuan kode adalah temuan sumber, bukan klaim hasil CI terbaru.

## Vonis

Inti Tenax benar dan ramping: Rust tipis, XMRig resmi, nol dependensi
runtime, tray native, pool terkunci, desired state, Job Object.
Yang tidak ponytail adalah urutan dan luasnya: desain sudah 982 baris
di tiga dokumen dan Paket C/guardian/Iroh dibahas sebelum bukti paling
murah didapat, yaitu Tenax jalan di Windows nyata dan lolos Defender.
Fitur tahan banting bertambah di atas fondasi yang masih punya lubang
persistensi dasar. Perbaiki lubang itu dulu; guardian sesudahnya.

## P0 — persistensi dasar masih bisa gagal

1. **Lock basi mengunci kebangkitan.** `SingleInstance` adalah file
   `create_new` yang hanya dihapus saat Drop (`src/runner.rs:278`).
   Tray dibunuh paksa/crash: `tenax.lock` tertinggal, trigger berkala
   5 menit dan logon berikutnya gagal start selamanya sampai file
   dihapus manual. Ini membatalkan janji persistensi Paket A.
   Perbaikan terkecil: named mutex Win32 atau file lock OS yang
   dilepas kernel saat proses mati; PID di file hanya diagnostik.
2. **Trigger berkala melawan Exit sah.** Task menjalankan `tenax tray`
   tiap 5 menit tanpa membedakan peluncuran terjadwal dan manual.
   Desired `stopped` membuat mining tidak jalan, tetapi proses tray
   tetap hidup lagi sesudah Exit berpassword. Perbaikan terkecil:
   argumen `tray --scheduled`; mode terjadwal keluar seketika bila
   desired `stopped` atau autostart mati.
3. **Failed adalah jalan buntu.** Sesudah `max_restarts` habis,
   supervisor masuk `Failed`; tick hanya menghidupkan `Stopped` dan
   `Paused`, jadi tidak ada half-open/coba lagi sesudah cooldown
   panjang. Circuit breaker tanpa pemulihan bukan persistensi.
   Perbaikan terkecil: `Failed` boleh coba lagi sesudah cooldown
   panjang (mis. 30 menit) atau saat kondisi berubah.
4. **Job Object bertabrakan dengan adopsi engine.** Job
   `KILL_ON_JOB_CLOSE` membunuh XMRig saat tray mati. Itu benar untuk
   anti-yatim sekarang, tetapi mustahil digabung dengan adopsi engine
   hidup/handover Paket C tanpa mengubah kepemilikan job ke
   supervisor/guardian. Keputusan arsitektur harus eksplisit sebelum
   kode supervisor ditulis.

## P1 — desain dan kode tidak sinkron

5. **Janji desain belum ada di kode.** Menu profil/mode/Settings/Logs/
   Check update, ikon status berbeda, notifikasi, CLI
   `status`/`stop`/`config`, instance kedua membuka status, ACL config,
   fingerprint TLS terpin fail-closed: tertulis di `DESIGN.md`,
   belum terbukti di kode. Fingerprint kosong saat ini diterima,
   berlawanan dengan bunyi desain. Ponytail: coret janji dari desain
   atau implementasikan; jangan biarkan keduanya hidup.
6. **Arsitektur dokumen basi.** Daftar modul `DESIGN.md` masih menyebut
   `tray.rs`/`update.rs` dan tidak menyebut runner/state/health/lock/
   doctor_security/tray_glue. Tiga dokumen tumpang tindih
   (DESIGN, guardian-iroh, package-c-plan) akan terus drift.
   Perbaikan terkecil: satu sumber kebenaran per topik, dokumen lain
   hanya menunjuk.
7. **CI lokal tidak sama dengan CI GitHub.** `.github/workflows/ci.yml`
   di workspace belum memuat job deny/fuzz yang ditambahkan lewat
   browser. Snapshot lokal bukan cermin repo; audit/push berikutnya
   bisa menimpa workflow tanpa sadar.
8. **Update check hampir pasti gagal.** Repo privat + curl tanpa token
   ke GitHub API latest release (`src/release.rs:194`). Fitur ini
   memberi rasa update tanpa jalur update nyata. Ponytail: hapus
   sampai ada kanal rilis yang benar-benar bisa diakses user.

## P1 — keamanan dan ketahanan yang belum ditutup

9. **Rahasia di file tanpa ACL.** `config.toml` (wallet + hash kunci)
   dan `engine/runtime.json` (wallet + token API) ditulis tanpa ACL
   pengguna, padahal desain menjanjikannya. Port API tetap 18080.
10. **Backup checksum bukan autentikasi.** `config.toml.bak` +
    `.sha256` bisa diubah bersamaan oleh penyerang lokal; backup juga
    ditimpa tiap tray start dari config yang sedang berlaku, jadi
    config hasil pengalihan wallet ikut menjadi backup sah. State
    dibackup tetapi tidak pernah direstore.
11. **Watchdog bisa salah bunuh.** Hashrate nol/API kosong 5 menit
    memicu restart tanpa masa tenggang inisialisasi RandomX di laptop
    lambat dan tanpa membedakan pool putus. Restart watchdog ikut
    menghabiskan jatah `max_restarts` menuju `Failed` permanen.
12. **Uninstall terlalu berani.** Menghapus seluruh isi folder exe
    rekursif selain config, lalu `cmd /C del` tertunda dengan path
    hasil format string (`src/release.rs:245`). Folder portabel yang
    dicampur file user lain ikut hilang. Ponytail aman: hapus hanya
    daftar file Tenax yang dikenal.
13. **Log engine tak berputar.** `logs/xmrig.log` append selamanya;
    health log sudah berputar, log terbesar justru belum.

## P2 — kerumitan yang belum terbayar

14. **Parser dan kripto manual.** Parser TOML/JSON, SHA-256, hash
    password iterasi, dan FFI Win32 ditulis tangan demi nol
    dependensi. Itu masuk akal untuk scaffold, tetapi parser/kripto/
    binding OS adalah pengecualian klasik ponytail: satu crate matang
    (`serde`/`toml`, `argon2`, `windows-sys`) lebih kecil risiko
    daripada ratusan baris manual. Tetap butuh izin install pemilik dan
    pengukuran ukuran; jangan adopsi semuanya sekaligus.
15. **UI FFI mendominasi.** `window.rs` 973 + `tray_glue.rs` 999 baris,
    global `Mutex` dengan `unwrap()` di jalur pesan Windows. Mutex
    poisoned bisa mengubah error kecil menjadi panic beruntun.
16. **Komentar 19% baris.** Dokumentasi inline adalah perintah pemilik
    dan dipertahankan, tetapi sebagian komentar mengulang kode
    persis di bawahnya. Komentar yang tidak menambah alasan adalah
    beban rawat; pangkas hanya yang restatement, bukan yang menjelaskan
    kenapa/invariant/keamanan.
17. **`doctor_security.rs` memberi rasa aman.** 294 baris cek string
    atas file sendiri mudah lolos palsu dan tidak menggantikan uji
    Defender/ACL/TLS nyata. Pertahankan yang menangkap drift nyata,
    hapus yang hanya memeriksa teks yang baru ditulis Tenax sendiri.
18. **Fuzz tiap push mahal.** Fuzz 60 detik + install cargo-fuzz membuat
    CI ±3 menit untuk parser yang jarang berubah. Ponytail: fuzz
    terjadwal/manual + corpus regresi di unit test; deny tetap tiap push.
19. **Tes belum menyentuh Windows.** 39 unit test murni bagus, tetapi
    nol bukti wizard/tray/task XML/Explorer/sleep/Defender. XML task
    baru (principal tanpa UserId, CalendarTrigger berkala) belum
    divalidasi Windows nyata. Ini risiko terbesar, bukan kekurangan
    fitur.
20. **Iroh belum lulus uji kebutuhan.** Mesh menambah tokio, relay,
    pairing, kunci, dan permukaan Defender untuk masalah yang belum
    terbukti sering terjadi. Guardian lokal + cache offline menjawab
    sebagian besar kebutuhan tanpa jaringan. Iroh hanya bila jumlah
    perangkat dan kejadian rusak membuktikannya.

## Yang dipertahankan

- XMRig resmi terpin + SHA-256, tanpa WinRing0/MSR/packer.
- Nol dependensi runtime dan binary ±0,5 MB.
- Desired state, password lock, pool allowlist HashVault.
- Job Object anti-yatim untuk arsitektur satu proses sekarang.
- Supervisor murni ter-test, health/watchdog/backup Paket A.
- cargo-deny, fuzz parser, gerbang ukuran CI.
- Batas jujur: setelah login, tanpa admin/service, Defender belum
  terbukti.

## Urutan perbaikan yang disarankan

1. Named mutex/file lock OS + `tray --scheduled` hormati Exit.
2. `Failed` half-open sesudah cooldown + tenggang watchdog awal.
3. Uji Windows nyata: wizard, tray, task berkala, kill tray/engine,
   restart, sleep, Defender. Catat hasil apa adanya.
4. ACL config/runtime, rotasi xmrig.log, uninstall daftar file dikenal.
5. Sinkronkan desain dengan kode; hapus janji yang tidak dikerjakan.
6. Baru lanjut Paket B, lalu guardian lokal. Iroh paling akhir.

## Keputusan yang perlu pemilik

- Guardian tetap Paket C penuh, atau guardian lokal dulu tanpa Iroh?
- Dependensi matang boleh masuk satu-satu (windows-sys/argon2/serde)
  bila ukuran tetap di gerbang, atau nol dependensi adalah harga mati?
- Janji desain yang belum ada: dikerjakan atau dicoret dari desain?
