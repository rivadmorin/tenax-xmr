# Contract: empty pin/mismatch = throw (fail closed). Only
# xmrig.exe + license + SOURCE leave; WinRing0 is discarded.
# Fetch pinned official XMRig, verify SHA-256, keep xmrig.exe + license only.
# Excludes WinRing0x64.sys (no MSR mod) and bundled config.
# OutDir is required: destination for verified xmrig.exe + license + SOURCE.
param([Parameter(Mandatory)][string]$OutDir)
# Any error stops the fetch: a half-built package must not pass.
$ErrorActionPreference = 'Stop'
# Read the version/asset/sha256 pin from xmrig.pin in this script's folder.
$pin = @{}
# Parse key=value lines; the regex ignores other lines.
Get-Content "$PSScriptRoot/xmrig.pin" | ForEach-Object {
  if ($_ -match '^(\w+)=(.*)$') { $pin[$Matches[1]] = $Matches[2].Trim() }
}
# Empty pin = fail closed before downloading anything.
if (-not $pin.sha256) { throw 'xmrig.pin sha256 empty: pin official SHA256SUMS value first' }
# Official XMRig release URL for the pinned version + asset.
$url = "https://github.com/xmrig/xmrig/releases/download/v$($pin.version)/$($pin.asset)"
# The zip downloads to the runner temp folder, not the package folder.
$zip = Join-Path $env:RUNNER_TEMP $pin.asset
# Download the official asset exactly as pinned.
Invoke-WebRequest $url -OutFile $zip
# Actual zip hash, to compare against the pin.
$actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
# Mismatch = throw: an unverified binary is never packaged.
if ($actual -ne $pin.sha256.ToLower()) { throw "XMRig SHA-256 mismatch: $actual" }
# Extract to a separate temp folder so other archive contents stay out.
$tmp = Join-Path $env:RUNNER_TEMP 'xmrig-extract'
# Extract the verified archive; -Force overwrites leftovers from prior runs.
Expand-Archive $zip $tmp -Force
# Find xmrig.exe inside the archive, whatever its folder structure.
$exe = Get-ChildItem $tmp -Recurse -Filter xmrig.exe | Select-Object -First 1
# Archive without the exe = wrong asset: fail, not an empty package.
if (-not $exe) { throw 'xmrig.exe not in official archive' }
# Prepare OutDir; -Force so reruns do not error.
New-Item -ItemType Directory -Force $OutDir | Out-Null
# Only the exe leaves: WinRing0 + bundled config stay in temp.
Copy-Item $exe.FullName "$OutDir/xmrig.exe"
# GPL-3.0 license + source pointer ship with the binary.
# Look up the GPL-3.0 license in the archive to package it along.
$lic = Get-ChildItem $tmp -Recurse -Include LICENSE,LICENSE.txt | Select-Object -First 1
# Copy the license if present; its absence does not fail the fetch.
if ($lic) { Copy-Item $lic.FullName "$OutDir/LICENSE-xmrig.txt" }
# SOURCE-xmrig.txt: records origin, license, and the WinRing0 exclusion.
@"
XMRig $($pin.version), official build, unmodified.
Source: https://github.com/xmrig/xmrig/releases/tag/v$($pin.version)
License: GPL-3.0 (LICENSE-xmrig.txt). WinRing0/MSR driver intentionally excluded.
"@ | Set-Content "$OutDir/SOURCE-xmrig.txt" -Encoding ascii
# Final log of version + verified hash for the CI trail.
Write-Host "XMRig $($pin.version) verified $actual"
