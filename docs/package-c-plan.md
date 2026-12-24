# Tenax Paket C — Rencana Implementasi Maksimal Guardian

Keputusan pemilik: Jumat, 25 Desember 2026 memilih Paket C.
Paket C mencakup Paket A + B + guardian maksimal. Dikerjakan bertahap
kecil terverifikasi; tiap tahap CI hijau sebelum tahap berikut diklaim.
Ponytail ultra prioritas pertama, 26 skill addyosmani proses di bawahnya.
Bakam 2-4 hanya kirim file ke Bakam utama; GitHub/push/PR/merge/CI
dipegang maintainer utama. Tanpa dependensi baru tanpa izin eksplisit pemilik.
Iroh/mesh tidak termasuk tahap ini kecuali pemilik memerintahkan lagi.

## Kontrak bersama

- Desired state tetap sumber kebenaran: running/paused/stopped.
  Pause tetap jeda, Exit sah tetap berhenti, autostart mati dan
  uninstall tidak dilawan.
- Semua aksi Start/Pause/Resume/Exit/repair/update idempotent.
- File state/config/journal memakai generasi + checksum + tulis atomik.
- Rahasia tidak masuk log/heartbeat/IPC: wallet penuh, password,
  hash kunci, token API tidak dicatat.
- Guardian/supervisor transparan, tercatat, gampang di-uninstall,
  tanpa admin/service, tanpa mengubah Defender.
- Job Object XMRig yang sudah ada dipertahankan.

## Tahap 1 — Paket A

- Scheduled Task trigger berkala 5 menit + IgnoreNew.
- Heartbeat atomik 60 detik + watchdog API/hashrate macet.
- Backup config/state terakhir valid + checksum.
- Backoff eksponensial + circuit breaker.
- Health log berputar + ringkasan doctor.

## Tahap 2 — Paket B

- Intent journal Start/Pause/Resume/Exit/update/repair.
- State A/B generasi/checksum/fsync + mirror registry ringkas.
- Startup self-test + degraded/safe mode.
- Kunci perubahan wallet/pool + audit perubahan teredaksi.
- Circuit breaker per subsistem.
- Uji kekacauan otomatis untuk state/config/proses/jaringan.

## Tahap 3 — Paket C

- Pisah tray/UI, supervisor mining, guardian.
- Mutual watchdog + lease/generasi anti split-brain.
- Adopsi XMRig sehat sesudah tray/supervisor restart.
- Handover supervisor tanpa membunuh engine.
- Cache perbaikan offline bertanda tangan/manifest/hash.
- Rollback A/B versi sehat terakhir.
- Repair/update transaksional berjurnal.
- Paket rilis memuat guardian + dokumentasi uninstall.

## Gerbang selesai

- CI Windows/deny/fuzz hijau.
- Ukuran tiap binary dilaporkan dan di bawah gerbang yang disepakati.
- Release artifact terverifikasi isi + checksum.
- Uji Windows nyata/Defender/visual tetap gerbang terpisah sebelum
  klaim siap mining.
