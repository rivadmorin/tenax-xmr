![Tenax](assets/tenax-hero.png)

# Tenax (tenax-xmr)

Latin for tenacious, holding fast. Monero (XMR) miner for Windows 10/11
x64: a thin Rust tray manager around official pinned XMRig, pool HashVault
(pool.hashvault.pro:443, backup pool.hashvault.sh:443, TLS).

## Status: v0.1, not ready to mine

Do not mine with this build until the Defender/SmartScreen test gate
passes (docs/defender-test-checklist.md). Unsigned binary, no OV
certificate: SmartScreen will warn, that is expected. A Defender
malware/PUA detection blocks release; Tenax never changes Defender
settings or adds exclusions.

Done: dependency-free config.toml parser, HashVault preset, CPU profiles
Eco/Balanced/Max, XMRig JSON generator, doctor + config-example,
first-run setup wizard (native Win32), native tray supervising XMRig
(Start/Pause/Resume, left-click/Status menu opens the status+hashrate
window, idle/battery pause, limited restart, live hashrate
label, single instance, job object), Windows CI green (fmt/clippy/test/
build, 5MB exe budget, tenax.exe about 0.52 MB, zip about 3.1 MB), release packaging workflow
with pinned XMRig 6.27.0 (`xmrig-6.27.0-windows-x64.zip`, SHA-256
verified from official SHA256SUMS), autostart/update-check/uninstall
commands, Windows version resource + icon.

Not yet: Defender/SmartScreen/PUA test pass on clean Windows 10/11,
visual test of wizard/tray on real Windows, TLS fingerprint pin
(optional config, empty = XMRig certificate validation only).
Architecture: docs/architecture.md. Build/test plan:
docs/build-prep-plan.md.

## Install

Tray menu **Copy PowerShell installer** copies a preconfigured
one-liner (wallet, pool, profile, mode from your config) for
installing on another computer without typing anything. (PowerShell one-liner)

```powershell
irm https://raw.githubusercontent.com/rivadmorin/tenax-xmr/main/install.ps1 | iex
```

Downloads the latest release, verifies SHA-256, installs to
`%LOCALAPPDATA%\Tenax` (existing config/state preserved), launches the
tray. ISP-block support built in: direct download, then
DNS-over-HTTPS resolution, then GitHub mirrors (checksum still
decides), plus a HashVault pool reachability test that switches to
the `pool.hashvault.sh` failover when the primary host is blocked.

## Use

Commands: `doctor`, `config-example`, `tray`, `autostart-on`,
`autostart-off`, `update` (report only), `uninstall` (asks about config).
Verify the archive against SHA256SUMS before extracting. First run opens
the setup wizard and writes config.toml next to tenax.exe (public wallet
only, never a seed/private key).

Own computer only, or with the owner's permission. Tenax never asks for
a seed or private key. No WinRing0, no MSR mod, no installer/packer.

## Password lock

The first setup wizard requires a lock password (min 6 characters). Only
`lock = "salt:hash"` is stored (SHA-256, random salt, 100k iterations)
in config.toml; plaintext is never stored or printed. Protected: tray
Pause, Exit, and turning Autostart off (password dialog), CLI
`autostart-off` and `uninstall` (stdin prompt; echo is visible in the
terminal, that is the limit). Start/Resume/status are free.
Old configs without a lock still run; `doctor` warns it is not set.
Forgot the password = delete config.toml and set up again.

Honest limit: the lock only prevents casual clicks/commands. Someone
with admin access or config-file access can still kill the Tenax/XMRig
processes or delete the config. This is not encryption and not
anti-tamper.

## Persistence (restart/shutdown/sleep)

The wizard defaults autostart **on** (can be turned off; turning it off
requires the lock). Main mechanism: user Scheduled Task `Tenax`: logon
trigger + 30-second delay (network ready), restart-on-failure 3x every
1 minute (a crashed tray comes back; a clean Exit is not revived),
battery does not stop the task, no admin/service. If the task cannot be
installed -> fallback registry Run HKCU. A tray starting with autostart
on in config reinstalls a missing task (self-heal). `doctor` shows the
desired state + the autostart actually installed.

User intent is stored atomically in `tenax.state` next to the config:
`running` (Start/Resume), `paused` (manual Pause), `stopped` (deliberate
Exit through the lock). Windows shutdown/restart without Exit: the
engine stops cleanly, desired state is unchanged, mining resumes at the
next login (subject to idle/battery mode). Deliberate Exit: stays
stopped until a manual Start. Manual Pause: stays paused after reboot.
Tray crash/kill: the last state applies, the task revives the tray.
Waking from sleep/hibernate: stale status is dropped, the engine is
checked/revived immediately. Explorer restart: the tray icon is
reinstalled.

Honest limit: mining resumes **after user login**, not before login
(that needs an admin service; deliberately not used, Defender risk). A
fully powered-off laptop obviously stops. The user/admin can still
disable the task/process/state file manually; the lock only prevents
casual clicks/commands through Tenax.

## Module map

One binary, zero runtime dependencies (winres is build-dependency only).
Dependency direction rule: leaf modules do not import modules above
them; `main` is the only one that knows everything. Each file's `//!`
header is its module contract (responsibility, non-responsibility,
extension points).

| Module | Job | Dependencies |
|---|---|---|
| `config` | config.toml types/defaults/parser, validation, pool allowlist | lock |
| `lock` | pure SHA-256, iterated password+salt hash, verification | std |
| `engine` | Config -> XMRig JSON (pure, no I/O) | config |
| `runner` | supervisor policy, spawn/stop XMRig, local status API | config |
| `platform` | idle/battery signals, job object, pure menu_state | runner (types) |
| `wizard` | setup form logic (Win32-free) | config, lock |
| `window` | native Win32 wizard window + password dialog | config, wizard, runner, winutil |
| `tray_glue` | tray + App runtime, Event -> Supervisor -> Action | config, engine, platform, release, runner, state, winutil |
| `winutil` | shared FFI string helpers (Windows) | std |
| `doctor` | basic diagnostic report | config, engine |
| `doctor_security` | install-file security checks (read-only) | config |
| `state` | persistent desired state running/paused/stopped | std |
| `release` | autostart task/registry, update check, uninstall | std + schtasks/reg/curl |
| `main` | CLI routing, base folder | all |

Data flow:

```text
config.toml --config::parse/validate--> Config
Config + random token --engine::xmrig_config_json--> engine/runtime.json
tray_glue: menu clicks + platform signals --Event--> runner::Supervisor
Supervisor --Action--> spawn/stop xmrig.exe (platform job object)
xmrig HTTP API 127.0.0.1+token --runner::fetch_status--> tray label
```

Spawn/kill only from an `Action` produced by `Supervisor::decide`; never
start/stop the engine directly from the UI.

## Developing

- New module: file `src/<name>.rs` + `//!` header (responsibility,
  non-responsibility, dependencies, extension points) + `mod` in main +
  a row in the table above. Separate pure logic from I/O/FFI so it is
  testable.
- New CLI command: match arm in `main`, implementation in the owning
  module, help line, README documentation.
- New config field: field + parser key + `to_toml` + validation +
  `config.example.toml` + round-trip test. New profile: `Profile`
  variant + hint + wizard label. New pool: a security decision; change
  the allowlist in `config::validate_pools` + test + DESIGN.
- New tray menu item: ID + Event handler in tray_glue + `menu_state`.
- Unsafe/FFI: `SAFETY` invariant comment at the site; `repr(C)` structs
  exactly match the Win32 layout, `winutil::wide` strings must live as
  long as the pointer is used.

Build/test (Windows or CI): `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings`, `cargo test`,
`cargo build --release`. CI `.github/workflows/ci.yml` runs everything
+ the tenax.exe size gate, max 5MB. Release:
`.github/workflows/release.yml` (workflow_dispatch / tag `v*`) fetches
pinned official XMRig from `packaging/xmrig.pin`, verifies SHA-256
(fails closed on mismatch), packages `tenax-windows-x64.zip` +
`SHA256SUMS`. Raise the pin only from official release SHA256SUMS.

Release gate: the Defender checklist in
`docs/defender-test-checklist.md` must pass on clean Windows 10/11
before a build is called ready to mine. CoinMiner/PUA detection =
release held, submit the exact file to Microsoft, never disguise the
binary.

## License

Tenax: MIT, see LICENSE. XMRig: GPL-3.0, own license in engine/.
XMRig binary is never stored in this repo; it is fetched from the
official release at packaging time and checksum-verified.
