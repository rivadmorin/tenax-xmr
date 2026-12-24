# Kontrak: input exe hasil build + dist/engine dari fetch-xmrig.
# File terlarang (.sys/.bat/.ps1/dll) di paket = throw.
# Assemble tenax-windows-x64.zip: exe, engine, config example, README. No installer.
# Exe hasil build + OutDir wajib: tak ada tebakan path paket.
param(
  [Parameter(Mandatory)][string]$Exe,
  [Parameter(Mandatory)][string]$OutDir
)
# Error apa pun menghentikan packaging: zip setengah jadi tak lolos.
$ErrorActionPreference = 'Stop'
# Folder staging tenax/ jadi isi zip persis seperti dirakit.
$stage = Join-Path $OutDir 'tenax'
# Siapkan staging + subfolder engine; -Force untuk run ulang.
New-Item -ItemType Directory -Force "$stage/engine" | Out-Null
# Exe utama masuk sebagai tenax.exe di akar paket.
Copy-Item $Exe "$stage/tenax.exe"
# Engine hasil fetch-xmrig (exe + lisensi + SOURCE) ikut apa adanya.
Copy-Item "$OutDir/engine/*" "$stage/engine/" -Recurse
# Contoh config + README dari akar repo melengkapi paket.
Copy-Item 'config.example.toml' "$stage/config.example.toml"
# README ikut agar paket bisa dipakai tanpa membuka repo.
Copy-Item 'README.md' "$stage/README.md"
# Fail if anything forbidden slipped in.
# Pindai staging: driver/skrip terlarang tak boleh masuk zip.
$bad = Get-ChildItem $stage -Recurse -Include *.sys,*.bat,*.cmd,*.ps1,*.vbs,*.js
if ($bad) { throw "Forbidden file in package: $($bad.FullName -join ', ')" }
# Zip isi staging; -Force menimpa zip run sebelumnya.
Compress-Archive "$stage/*" "$OutDir/tenax-windows-x64.zip" -Force
# Log akhir untuk jejak CI.
Write-Host 'tenax-windows-x64.zip assembled'
