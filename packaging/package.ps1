# Contract: input is the built exe + dist/engine from fetch-xmrig.
# A forbidden file (.sys/.bat/.ps1/etc.) in the package = throw.
# Assemble tenax-windows-x64.zip: exe, engine, config example, README. No installer.
# Built exe + OutDir are required: no guessing package paths.
param(
  [Parameter(Mandatory)][string]$Exe,
  [Parameter(Mandatory)][string]$OutDir
)
# Any error stops packaging: a half-built zip must not pass.
$ErrorActionPreference = 'Stop'
# The tenax/ staging folder becomes the zip contents exactly as assembled.
$stage = Join-Path $OutDir 'tenax'
# Prepare staging + engine subfolder; -Force for reruns.
New-Item -ItemType Directory -Force "$stage/engine" | Out-Null
# The main exe goes in as tenax.exe at the package root.
Copy-Item $Exe "$stage/tenax.exe"
# The fetch-xmrig engine output (exe + license + SOURCE) goes in as-is.
Copy-Item "$OutDir/engine/*" "$stage/engine/" -Recurse
# The example config + README from the repo root complete the package.
Copy-Item 'config.example.toml' "$stage/config.example.toml"
# README ships so the package is usable without opening the repo.
Copy-Item 'README.md' "$stage/README.md"
# Fail if anything forbidden slipped in.
# Scan staging: forbidden drivers/scripts must not enter the zip.
$bad = Get-ChildItem $stage -Recurse -Include *.sys,*.bat,*.cmd,*.ps1,*.vbs,*.js
if ($bad) { throw "Forbidden file in package: $($bad.FullName -join ', ')" }
# Zip the staging contents; -Force overwrites the previous run's zip.
Compress-Archive "$stage/*" "$OutDir/tenax-windows-x64.zip" -Force
# Final log for the CI trail.
Write-Host 'tenax-windows-x64.zip assembled'
