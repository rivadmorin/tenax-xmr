# Tenax one-line installer for Windows PowerShell.
#   irm https://raw.githubusercontent.com/rivadmorin/tenax-xmr/main/install.ps1 | iex
#
# Downloads the latest Tenax release zip, verifies its SHA-256 against
# the release SHA256SUMS, installs to %LOCALAPPDATA%\Tenax (existing
# config.toml / tenax.state are preserved), and launches the tray.
#
# ISP-block support: every download is tried (1) directly, (2) via
# DNS-over-HTTPS resolution + curl --resolve (bypasses DNS poisoning /
# DNS-based ISP blocking), and (3) via public GitHub mirror proxies.
# Mirrors are untrusted couriers only: the zip must still match the
# SHA-256 from SHA256SUMS or the install aborts. After install, pool
# reachability is tested and the HashVault failover host is written to
# config.toml if the primary pool host is blocked but failover works.
#
# Preconfigured install (many computers, no wizard typing): set
# TENAX_WALLET (public address only, never seed/private key) and
# optionally TENAX_POOL / TENAX_PROFILE / TENAX_MODE before running:
#   $env:TENAX_WALLET='4...'; irm .../install.ps1 | iex
# The installer writes config.toml from those values; an existing
# config.toml is never overwritten.
$ErrorActionPreference = 'Stop'
# Old PowerShell defaults to TLS 1.0; GitHub requires TLS 1.2+.
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repo = 'rivadmorin/tenax-xmr'
$Asset = 'tenax-windows-x64.zip'
$Base = "https://github.com/$Repo/releases/latest/download"
$InstallDir = Join-Path $env:LOCALAPPDATA 'Tenax'
$Tmp = Join-Path $env:TEMP "tenax-install-$PID"
New-Item -ItemType Directory -Force $Tmp | Out-Null

# Resolve a hostname through DNS-over-HTTPS, bypassing the ISP resolver.
function Resolve-DoH([string]$Name) {
    foreach ($doh in @('https://cloudflare-dns.com/dns-query', 'https://dns.google/resolve')) {
        try {
            $r = Invoke-RestMethod -Uri "$doh`?name=$Name&type=A" `
                -Headers @{ Accept = 'application/dns-json' } -TimeoutSec 10
            $ip = ($r.Answer | Where-Object { $_.type -eq 1 } | Select-Object -First 1).data
            if ($ip) { return $ip }
        } catch { }
    }
    return $null
}

# Download $Url to $Out, trying direct, then DoH+curl --resolve, then mirrors.
function Get-File([string]$Url, [string]$Out) {
    # 1. Direct.
    try {
        Invoke-WebRequest -Uri $Url -OutFile $Out -UseBasicParsing -TimeoutSec 120
        if ((Get-Item $Out).Length -gt 0) { return $true }
    } catch { Write-Host "direct download failed, trying DNS-over-HTTPS..." }
    # 2. DoH resolution + curl pinned to the real IP (SNI/cert still verified).
    $uri = [Uri]$Url
    $ip = Resolve-DoH $uri.Host
    if ($ip -and (Get-Command curl.exe -ErrorAction SilentlyContinue)) {
        & curl.exe -fsSL --connect-timeout 15 --max-time 300 `
            --resolve "$($uri.Host):443:$ip" -o $Out $Url
        if ($LASTEXITCODE -eq 0 -and (Test-Path $Out) -and (Get-Item $Out).Length -gt 0) {
            return $true
        }
        Write-Host "DoH download failed, trying mirrors..."
    }
    # 3. Public GitHub mirrors (untrusted; checksum verification decides).
    foreach ($mirror in @('https://ghfast.top/', 'https://gh-proxy.com/', 'https://mirror.ghproxy.com/')) {
        try {
            Invoke-WebRequest -Uri "$mirror$Url" -OutFile $Out -UseBasicParsing -TimeoutSec 180
            if ((Get-Item $Out).Length -gt 0) { return $true }
        } catch { }
    }
    return $false
}

try {
    $zip = Join-Path $Tmp $Asset
    $sums = Join-Path $Tmp 'SHA256SUMS'
    Write-Host "Downloading Tenax..."
    if (-not (Get-File "$Base/$Asset" $zip)) { throw 'download failed on every route (direct/DoH/mirrors)' }
    if (-not (Get-File "$Base/SHA256SUMS" $sums)) { throw 'SHA256SUMS download failed; refusing unverified install' }

    # Verify the zip hash against the release checksums before extracting.
    $expected = (Get-Content $sums | Where-Object { $_ -match [regex]::Escape($Asset) } |
        Select-Object -First 1) -split '\s+' | Select-Object -First 1
    $actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    if (-not $expected -or $actual -ne $expected.ToLower()) {
        throw "SHA-256 mismatch (expected $expected, got $actual); aborting"
    }
    Write-Host "SHA-256 verified: $actual"

    # Extract to staging, then copy over the install dir, preserving
    # an existing config.toml and tenax.state (wallet/lock/desire).
    $stage = Join-Path $Tmp 'stage'
    Expand-Archive $zip -DestinationPath $stage -Force
    New-Item -ItemType Directory -Force $InstallDir | Out-Null
    Get-ChildItem $stage -Recurse -File | ForEach-Object {
        $rel = $_.FullName.Substring($stage.Length + 1)
        if ($rel -in @('config.toml', 'tenax.state') -and (Test-Path (Join-Path $InstallDir $rel))) {
            return
        }
        $dest = Join-Path $InstallDir $rel
        New-Item -ItemType Directory -Force (Split-Path $dest) | Out-Null
        Copy-Item $_.FullName $dest -Force
    }
    Write-Host "Installed to $InstallDir"

    # ISP-block pool check: primary HashVault host, then the official
    # failover. If only failover answers, point config.toml at it.
    function Test-Pool([string]$HostName) {
        try {
            $client = New-Object Net.Sockets.TcpClient
            $ok = $client.ConnectAsync($HostName, 443).Wait(5000)
            $client.Close()
            return $ok
        } catch { return $false }
    }
    $config = Join-Path $InstallDir 'config.toml'
    # Preconfigured config from environment, first install only.
    if ($env:TENAX_WALLET -and -not (Test-Path $config)) {
        $pool = if ($env:TENAX_POOL) { $env:TENAX_POOL } else { 'pool.hashvault.pro:443' }
        $profile = if ($env:TENAX_PROFILE) { $env:TENAX_PROFILE } else { 'balanced' }
        $mode = if ($env:TENAX_MODE) { $env:TENAX_MODE } else { 'idle' }
        @(
            "wallet = `"$env:TENAX_WALLET`""
            "worker = `"$env:COMPUTERNAME`""
            "pool = `"$pool`""
            'pool_backup = "pool.hashvault.sh:443"'
            'tls = true'
            "profile = `"$profile`""
            "mode = `"$mode`""
            'idle_seconds = 300'
            'pause_on_battery = true'
            'autostart = true'
        ) | Set-Content $config -Encoding ascii
        Write-Host 'config.toml written from TENAX_WALLET; tray starts mining; set a lock password later in config via wizard edit.'
    }
    if (-not (Test-Pool 'pool.hashvault.pro')) {
        if (Test-Pool 'pool.hashvault.sh') {
            Write-Host 'pool.hashvault.pro unreachable (possible ISP block); failover pool.hashvault.sh works.'
            if (Test-Path $config) {
                (Get-Content $config) -replace 'pool\.hashvault\.pro', 'pool.hashvault.sh' |
                    Set-Content $config -Encoding ascii
                Write-Host 'config.toml pool switched to pool.hashvault.sh'
            } else {
                Write-Host 'In the setup wizard, set the pool to pool.hashvault.sh:443'
            }
        } else {
            Write-Host 'Both HashVault hosts unreachable on port 443 (possible ISP block).'
            Write-Host 'Try: enable DNS-over-HTTPS in Windows Settings > Network > DNS, or use a VPN.'
        }
    }

    # Launch the tray; first run opens the setup wizard.
    Start-Process (Join-Path $InstallDir 'tenax.exe')
    Write-Host 'Tenax launched. Look for the tray icon.'
} finally {
    Remove-Item $Tmp -Recurse -Force -ErrorAction SilentlyContinue
}
