# Tenax Guardian + Jaringan Iroh — Desain Lengkap

Status: desain, belum diimplementasikan. Tanggal: Jumat, 25 Desember 2026.
Inspirasi: DashBeam (AGPL-3.0, kodenya tidak disalin) di atas Iroh.
Keputusan terkunci sebelumnya tetap berlaku: Windows saja, tray wajib,
pool HashVault saja, tanpa sertifikat OV, ringan dan cepat, kunci password,
persistence setelah login, Defender tidak boleh false alarm.

## 1. Tujuan dan bukan tujuan

Tujuan:

1. Sesama Tenax milik pengguna saling terhubung tanpa server pusat.
2. Komputer yang Tenax-nya rusak/terhapus tertolong otomatis oleh
   komputer lain yang sehat.
3. Update dan perbaikan menyebar antar-perangkat sendiri, terverifikasi.
4. Status antar-perangkat terlihat: online, versi, mining/pause, hashrate.

Bukan tujuan:

1. Bukan swarm publik. Hanya perangkat pengguna yang ter-pairing.
2. Bukan remote control. Peer tidak bisa menjalankan perintah apa pun.
3. Bukan sinkronisasi rahasia. Wallet, password kunci, seed, private key
   tidak pernah masuk jaringan.
4. Bukan pengganti backup. Guardian yang ikut terhapus tidak bisa
   menolong dirinya; itu wilayah installer manual.
5. Bukan mining terdistribusi. Tiap komputer tetap mining sendiri ke
   HashVault dengan wallet-nya sendiri.

## 2. Paradoks pertolongan dan jawabannya

App terhapus berarti tidak ada agen yang menerima dan menjalankan
perbaikan. Karena itu pertolongan otomatis butuh penjaga yang selamat
dari kerusakan Tenax:

- `tenax-guardian.exe`: binary kecil terpisah, satu tugas: memastikan
  Tenax ada, utuh, dan jalan sesuai desired state.
- Guardian dipasang sekali saat setup pertama, di folder berbeda dari
  Tenax, dengan Scheduled Task sendiri.
- Guardian tidak mining, tidak punya UI selain notifikasi dan log.
- Guardian adalah satu-satunya komponen yang boleh memasang ulang Tenax,
  dan hanya paket yang lolos verifikasi tanda tangan + hash (bab 7).

Tiga lapis pertahanan, urut dari yang paling sering bekerja:

1. Tenax sehat: update/perbaikan lewat jaringan Tenax sendiri.
2. Tenax rusak/hilang, guardian hidup: guardian minta paket ke peer,
   verifikasi, pasang ulang, jalankan.
3. Guardian ikut hilang: user pasang manual dari zip rilis. Tidak ada
   jalan otomatis yang jujur di lapis ini.

## 3. Komponen

```text
Komputer A (sehat)                     Komputer B (rusak)
+------------------+                   +------------------+
| tenax.exe        |                   | tenax-guardian   |
|  tray, mining    |                   |  cek, minta,     |
|  mesh node       |<--- Iroh QUIC --->|  verifikasi,     |
| tenax-guardian   |    terenkripsi    |  pasang ulang    |
|  cek kesehatan   |                   | tenax.exe (baru) |
+------------------+                   +------------------+
        ^                                       ^
        | relay Iroh hanya bila jalur langsung gagal (ciphertext saja)
```

### 3.1 tenax.exe (yang sudah ada + mesh)

- Semua fungsi sekarang tetap: wizard, tray, status, kunci, persistence.
- Tambahan opsional `mesh`: node Iroh, pairing, presence, seed paket
  perbaikan, terima update terverifikasi.
- Mesh mati secara default sampai user menyalakan dan pairing perangkat
  pertama. Mining tidak bergantung mesh.

### 3.2 tenax-guardian.exe (baru)

- Rust std + Iroh saja. Tanpa tray, tanpa wizard, tanpa mining.
- Jalan sebagai Scheduled Task user (bukan service, tanpa admin),
  trigger logon + tiap 30 menit, restart-on-failure.
- Siklus cek: file Tenax ada, hash cocok manifest lokal, proses jalan
  bila desired state Running, versi tidak tertinggal jauh dari peer.
- Bila sehat: diam, keluar. Guardian tidak menetap di memori.
- Bila rusak: masuk mode perbaikan (bab 8), lalu keluar.
- Log append-only `guardian.log` berputar maks 1 MB, bisa dibaca user.
- Uninstall guardian: perintah eksplisit dari Tenax (wajib password
  kunci) atau hapus task + folder manual. Selalu bisa dimatikan user.

### 3.3 Paket perbaikan (repair bundle)

Satu blob Iroh berisi zip rilis yang sama dengan rilis resmi:

```text
tenax-windows-x64.zip
  tenax.exe
  engine/xmrig.exe
  config.example.toml
  README.md
  SHA256SUMS
  manifest.toml        <- baru
  manifest.toml.sig    <- baru
```

`manifest.toml`: versi, tanggal, hash BLAKE3 + SHA-256 tiap file,
versi minimum guardian, catatan rilis singkat.
`manifest.toml.sig`: tanda tangan Ed25519 kunci rilis pemilik.

## 4. Identitas dan kepercayaan

Tiga kunci berbeda, jangan dicampur:

1. **Kunci perangkat** (Ed25519, dibuat Iroh): identitas endpoint tiap
   komputer. Private key disimpan di folder data Tenax, ACL user saja.
   Ini identitas jaringan, bukan identitas orang.
2. **Kunci pairing**: daftar endpoint id yang dipercaya, disimpan lokal
   `peers.toml`. Masuk daftar hanya lewat pairing bab 5.
3. **Kunci rilis** (Ed25519, offline): menandatangani manifest paket.
   Public key ditanam di guardian dan Tenax. Private key tidak pernah
   ada di komputer mining, tidak pernah masuk jaringan.

Aturan emas: peer adalah kurir tak tepercaya. Kepercayaan datang dari
tanda tangan kunci rilis + hash manifest, bukan dari siapa pengirimnya.
Peer jahat paling banter mengirim paket yang ditolak verifikasi.

## 5. Pairing perangkat

Pairing sekali per pasangan perangkat, meniru pola DashBeam:

1. Di komputer A: menu tray "Tambah perangkat" menampilkan kode pairing
   (endpoint id + kode verifikasi 6 digit turunan kedua public key).
2. Di komputer B: masukkan kode, kedua layar menampilkan kode verifikasi
   yang sama. User memastikan cocok, tekan Setuju di keduanya.
3. Masing-masing menyimpan endpoint id lawan + nama perangkat pilihan
   user + tanggal pairing ke `peers.toml`.
4. Kanal kontrol persisten (ALPN `tenax/control/1`) menjaga presence:
   online/offline, versi, status mining, hashrate ringkas.
5. Cabut pairing: hapus dari daftar di satu sisi; sisi lain melihat
   perangkat hilang dan berhenti menerima darinya.

Batas: maks 16 perangkat ter-pairing. Tanpa pairing, node tidak
menerima koneksi kontrol dan tidak melayani blob apa pun.

Penemuan LAN (mDNS) hanya untuk memudahkan pairing awal di jaringan
yang sama, mati secara default, dan tidak pernah auto-pairing.

## 6. Jaringan Iroh

### 6.1 Transport

- Iroh Endpoint, QUIC + TLS 1.3, dial by public key.
- Relay publik Iroh sebagai fallback NAT; relay hanya melihat
  ciphertext. Opsi relay sendiri nanti bila perlu.
- Discovery alamat: pkarr/DNS bawaan Iroh; record ditandatangani kunci
  perangkat, layanan lookup dipercaya untuk ketersediaan, bukan integritas.
- Roaming: koneksi terikat kunci, ganti Wi-Fi tidak memutus sesi.

### 6.2 Protokol (ALPN)

| ALPN | Isi | Siapa |
| --- | --- | --- |
| `iroh-blobs` | Paket perbaikan, blob BLAKE3 terverifikasi per chunk, resume | Tenax + guardian |
| `tenax/control/1` | Presence, status, undangan update, permintaan perbaikan | Tenax + guardian |
| `tenax/gossip/1` (nanti) | Pengumuman versi baru ke semua peer | Tenax saja |

Gossip ditunda: dengan <=16 perangkat, kontrol langsung cukup.
Tambahkan `iroh-gossip` hanya bila jumlah perangkat membengkak.

### 6.3 Pesan kontrol

Format biner kecil berbingkai panjang, versi di byte pertama.
Pesan yang diizinkan, daftar tertutup:

- `hello { versi, nama, status, hashrate }`
- `update-available { versi, hash_manifest }`
- `repair-request { versi_diminta_minimum }`
- `repair-offer { versi, ticket_blob }`
- `pair-request`, `pair-accept`, `pair-revoke`
- `ping` / `pong`

Tidak ada pesan perintah, tidak ada shell, tidak ada path file bebas.
Pesan tak dikenal dibuang dan dicatat. Rate limit per peer: 60 pesan
kontrol per menit, 1 transfer paket aktif per peer.

### 6.4 Yang tidak pernah dikirim

Wallet, password/hash kunci, config.toml utuh, seed, private key,
isi folder user, screenshot, keystroke. Status yang dikirim hanya
yang tampil di jendela status: mining/pause, hashrate, profil, versi.

## 7. Verifikasi paket (gerbang keamanan)

Guardian/Tenax memasang paket hanya bila semua lolos, urut:

1. Blob selesai diunduh, hash BLAKE3 cocok ticket.
2. `manifest.toml.sig` valid terhadap public key rilis tertanam.
3. Versi manifest lebih baru dari terpasang, atau sama persis untuk
   perbaikan file rusak. Downgrade ditolak kecuali user memaksa manual.
4. Hash SHA-256 tiap file di zip cocok manifest.
5. Isi zip hanya path yang diizinkan: `tenax.exe`, `engine/xmrig.exe`,
   `config.example.toml`, `README.md`, `SHA256SUMS`, `manifest.*`.
   Path absolut, `..`, symlink, file lain: tolak seluruh paket.
6. Ukuran total di bawah batas wajar (mis. 32 MB).

Gagal satu saja: paket dibuang, log ditulis, user dinotifikasi,
tidak ada eksekusi apa pun. Tidak ada pengecualian "peer terpercaya".

Kunci rilis hilang/bocor: rilis baru dengan kunci baru hanya bisa
masuk lewat pasang manual. Itu disengaja.

## 8. Alur perbaikan otomatis

```text
Guardian bangun (logon / tiap 30 menit)
  |
  v
Tenax ada + hash cocok + proses sesuai desired state?
  |-- ya --> catat sehat, keluar
  |
  tidak
  v
Minta repair-offer ke peer ter-pairing yang online (maks 3, bergilir)
  |
  v
Unduh blob (resume bila putus) --> verifikasi bab 7
  |-- gagal --> log + notifikasi, coba peer berikut, maks 3 putaran
  |
  lolos
  v
Cadangkan folder Tenax lama (tenax.bak-<tanggal>, simpan 1)
Pasang file baru, config.toml + peers.toml + state TIDAK ditimpa
Jalankan Tenax, tunggu heartbeat file status 60 detik
  |-- sehat --> hapus cadangan setelah 7 hari, log, keluar
  |
  gagal
  v
Rollback dari cadangan, log + notifikasi, berhenti mencoba
sampai cek terjadwal berikut (backoff, bukan loop panas)
```

Aturan tambahan:

- Perbaikan tidak jalan saat laptop baterai di bawah 20% atau user
  sedang memakai komputer untuk presentasi/fullscreen; tunda.
- Satu perbaikan per komputer per hari otomatis; lebih dari itu
  butuh klik user. Mencegah loop rusak-perbaiki-rusak.
- Desired state Paused/Stopped dihormati: guardian memperbaiki file,
  tidak menyalakan mining yang user matikan.
- Password kunci tetap berlaku setelah perbaikan; config tidak berubah.

## 9. Update menyebar

1. Pemilik merilis versi baru: zip + manifest bertanda tangan dipasang
   manual di satu komputer (atau diunduh dari GitHub rilis).
2. Komputer itu mengumumkan `update-available` ke peer ter-pairing.
3. Peer mengunduh blob dari komputer mana pun yang punya (multi-peer,
   chunk terverifikasi), verifikasi bab 7, pasang saat Tenax pause
   atau restart berikutnya. Tidak memaksa restart mining yang jalan
   kecuali user menyetujui.
4. Guardian ikut diperbarui hanya lewat Tenax sehat + password kunci,
   tidak pernah oleh peer langsung. Penjaga tidak diganti orang asing.

## 10. Ukuran, kinerja, Defender

- Iroh + tokio + iroh-blobs menambah beberapa MB dan dependensi async.
  Perkiraan kasar `tenax.exe` 0,5 MB menjadi 4-8 MB; guardian 3-6 MB.
  Angka pasti hanya dari build nyata, gerbang ukuran CI disesuaikan
  sadar, bukan diam-diam.
- Mesh idle: koneksi kontrol persisten + keepalive hemat. Target CPU
  idle mendekati nol, RAM tambahan puluhan MB. Diukur sebelum rilis.
- Fitur mesh di balik Cargo feature `mesh`, build tanpa mesh tetap
  sekecil sekarang untuk komputer yang tidak butuh jaringan.
- Defender: miner + P2P + auto-reinstall adalah pola diawasi.
  Mitigasi tetap: tanpa packer/obfuscator, metadata lengkap, XMRig
  resmi terpin, tidak menyentuh pengaturan Defender, guardian
  transparan dan gampang di-uninstall, log terbuka.
- Uji VM Windows 10/11 bersih wajib ulang untuk build mesh + guardian
  sebelum klaim apa pun soal false alarm.

## 11. Dependensi baru yang dibutuhkan

Semua butuh izin install eksplisit pemilik sebelum masuk Cargo.toml:

- `iroh` (transport, endpoint, relay, discovery)
- `iroh-blobs` (blob BLAKE3, resume, ticket)
- `tokio` (runtime async, fitur minimal)
- `ed25519-dalek` atau verifikasi bawaan Iroh untuk tanda tangan manifest
- `serde` + format biner kecil untuk pesan kontrol (atau parser manual
  seperti sekarang, diputuskan saat prototipe)

Lisensi Iroh/iroh-blobs MIT/Apache-2.0, cocok dengan deny.toml.
Kode DashBeam AGPL-3.0 tidak disalin; hanya idenya.

## 12. Tahapan implementasi

1. **Manifest + tanda tangan**: format manifest, alat tanda tangan
   offline, verifikasi di Tenax. Tanpa jaringan dulu.
2. **Guardian lokal**: cek kesehatan, cadangan, rollback, pasang dari
   zip lokal terverifikasi. Tanpa Iroh dulu.
3. **Pairing + presence**: node Iroh di Tenax, pairing kode, status
   antar-perangkat di jendela status.
4. **Perbaikan via peer**: blob paket, repair-request/offer, guardian
   mengunduh dan memasang.
5. **Update menyebar**: pengumuman versi, unduh multi-peer, pasang
   terjadwal.
6. **Pengerasan**: rate limit, fuzz pesan kontrol, uji Defender VM,
   uji NAT/relay, uji roaming, dokumentasi uninstall.

Tiap tahap: CI hijau, ukuran dilaporkan, uji Windows nyata sebelum
lanjut. Ponytail ultra tetap prioritas; tahap berhenti bila tahap
sebelumnya belum terbukti jalan.

## 13. Keputusan yang masih di pemilik

1. Mesh default mati sampai pairing pertama (usulku: ya).
2. Relay publik Iroh dulu, relay sendiri nanti (usulku: ya).
3. Guardian cek tiap 30 menit + logon (usulku: ya).
4. Batas ukuran baru setelah build mesh pertama diukur.
5. Kunci rilis disimpan di mana (offline, bukan di komputer mining).

## 14. Saran tambahan (disetujui pemilik, Jumat, 25 Desember 2026)

1. **Heartbeat file**: Tenax menulis file status tiap menit (waktu,
   versi, status mining, hashrate). Guardian membedakan file ada tapi
   proses macet dari sehat. Heartbeat basi >5 menit saat desired state
   Running = tidak sehat.
2. **Perbaikan LAN dulu**: peer satu jaringan lokal diprioritaskan
   sebagai sumber paket, peer internet cadangan. Cepat, hemat kuota.
3. **Batas bandwidth + jam tenang**: unduh paket dibatasi kecepatan
   yang bisa diatur, pause saat aplikasi fullscreen/presentasi,
   lanjut otomatis sesudahnya (resume blob).
4. **Kode pemulihan offline**: satu kode pemulihan dicetak/disimpan
   pemilik di luar komputer untuk pairing ulang bila semua perangkat
   berganti. Kode hanya membuka pairing baru, tidak membuka wallet
   atau password kunci.
5. **Skor kesehatan peer**: peer yang berulang gagal/kirim paket tidak
   lolos verifikasi diturunkan prioritas sumber perbaikannya, dicatat
   di log, tidak diblokir permanen tanpa keputusan user.
6. **Backup config terenkripsi lokal**: guardian mencadangkan
   config.toml + peers.toml + state terenkripsi kunci lokal perangkat;
   password kunci tetap hanya hash. Pulih tanpa mengisi ulang wizard.
   Backup tidak pernah dikirim ke peer.
7. **Rotasi kunci perangkat**: identitas endpoint bisa diganti berkala
   atau saat dicurigai bocor; pairing lama dicabut, pairing baru wajib
   kode verifikasi lagi.
8. **Mode hanya-terima**: perangkat lemah bisa memilih tidak melayani
   paket ke peer, hanya menerima perbaikan/update.
9. **Notifikasi satu pintu**: perbaikan berhasil/gagal cukup satu
   notifikasi ringkas; detail lengkap di guardian.log.
10. **Uji kekacauan terjadwal**: sebulan sekali, hanya atas izin
    pemilik, simulasi file Tenax rusak di satu komputer untuk membuktikan
    guardian + peer benar-benar menolong. Hasil uji dicatat; gagal uji
    berarti fitur belum boleh diklaim bekerja.

## 15. Penguatan persistensi terkait guardian

Disetujui pemilik Jumat, 25 Desember 2026 untuk dicatat di desain dulu;
belum diimplementasikan. Rincian dan urutan pengerjaan ada di
`DESIGN.md` bagian "Rencana penguatan persistensi".

Paket inti sebelum guardian: trigger berkala 5 menit, heartbeat +
watchdog, backup config/state terakhir yang valid, crash-loop backoff,
dan health log ringkas. Tahap guardian menambahkan cache perbaikan
offline bertanda tangan, rollback A/B, path self-heal, trigger sesi,
serta thermal/baterai guard yang teruji.

Semua mekanisme menghormati desired state: Pause tetap jeda, Exit sah
tetap berhenti, autostart mati dan uninstall tidak dilawan.

## 16. Ketahanan guardian

Disetujui pemilik Jumat, 25 Desember 2026 untuk dicatat di desain dulu;
belum diimplementasikan. Rincian ada di `DESIGN.md` bagian "Desain
tahan banting".

Guardian adalah satu dari tiga proses terpisah (tray/UI, supervisor
mining, guardian) dengan mutual watchdog, lease, dan nomor generasi
anti split-brain. Repair/update berjalan sebagai transaksi berjurnal
dengan staging, verifikasi, uji heartbeat, commit, atau rollback.
State A/B + checksum + fsync dan mirror registry menjaga desired
state tetap valid sesudah crash/mati listrik. Semua pemulihan
menghormati Pause, Exit sah, autostart mati, dan uninstall.

