# Kontrak: pin kosong/mismatch = throw (gagal tertutup). Hanya
# xmrig.exe + lisensi + SOURCE yang keluar; WinRing0 dibuang.
# Fetch pinned official XMRig, verify SHA-256, keep xmrig.exe + license only.
# Excludes WinRing0x64.sys (no MSR mod) and bundled config.
# OutDir wajib: tujuan xmrig.exe + lisensi + SOURCE hasil verifikasi.
param([Parameter(Mandatory)][string]$OutDir)
# Error apa pun menghentikan fetch: paket setengah jadi tak boleh lolos.
$ErrorActionPreference = 'Stop'
# Baca pin versi/asset/sha256 dari xmrig.pin di folder skrip ini.
$pin = @{}
# Parse baris kunci=nilai; baris lain diabaikan regex.
Get-Content "$PSScriptRoot/xmrig.pin" | ForEach-Object {
  if ($_ -match '^(\w+)=(.*)$') { $pin[$Matches[1]] = $Matches[2].Trim() }
}
# Pin kosong = gagal tertutup sebelum unduh apa pun.
if (-not $pin.sha256) { throw 'xmrig.pin sha256 empty: pin official SHA256SUMS value first' }
# URL rilis resmi XMRig sesuai versi + asset yang di-pin.
$url = "https://github.com/xmrig/xmrig/releases/download/v$($pin.version)/$($pin.asset)"
# Zip diunduh ke folder temp runner, bukan ke folder paket.
$zip = Join-Path $env:RUNNER_TEMP $pin.asset
# Unduh asset resmi persis seperti yang di-pin.
Invoke-WebRequest $url -OutFile $zip
# Hash aktual zip untuk dibandingkan dengan pin.
$actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
# Mismatch = throw: binary tak terverifikasi tak pernah dipaketkan.
if ($actual -ne $pin.sha256.ToLower()) { throw "XMRig SHA-256 mismatch: $actual" }
# Ekstrak ke temp terpisah agar isi lain arsip tak ikut keluar.
$tmp = Join-Path $env:RUNNER_TEMP 'xmrig-extract'
# Ekstrak arsip terverifikasi; -Force menimpa sisa run sebelumnya.
Expand-Archive $zip $tmp -Force
# Cari xmrig.exe di dalam arsip, apa pun struktur foldernya.
$exe = Get-ChildItem $tmp -Recurse -Filter xmrig.exe | Select-Object -First 1
# Arsip tanpa exe = asset salah: gagal, bukan paket kosong.
if (-not $exe) { throw 'xmrig.exe not in official archive' }
# Siapkan OutDir; -Force agar run ulang tak error.
New-Item -ItemType Directory -Force $OutDir | Out-Null
# Hanya exe yang keluar: WinRing0 + config bawaan tertinggal di temp.
Copy-Item $exe.FullName "$OutDir/xmrig.exe"
# GPL-3.0 license + source pointer ship with the binary.
# Lisensi GPL-3.0 dicari di arsip untuk ikut dipaketkan.
$lic = Get-ChildItem $tmp -Recurse -Include LICENSE,LICENSE.txt | Select-Object -First 1
# Lisensi disalin bila ada; ketiadaannya tak menggagalkan fetch.
if ($lic) { Copy-Item $lic.FullName "$OutDir/LICENSE-xmrig.txt" }
# SOURCE-xmrig.txt: asal, lisensi, dan pengecualian WinRing0 dicatat.
@"
XMRig $($pin.version), official build, unmodified.
Source: https://github.com/xmrig/xmrig/releases/tag/v$($pin.version)
License: GPL-3.0 (LICENSE-xmrig.txt). WinRing0/MSR driver intentionally excluded.
"@ | Set-Content "$OutDir/SOURCE-xmrig.txt" -Encoding ascii
# Log akhir versi + hash terverifikasi untuk jejak CI.
Write-Host "XMRig $($pin.version) verified $actual"
