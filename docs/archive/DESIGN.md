# Tenax Design (`tenax-xmr`)

Status: public repo, v0.1 integrated (engine + wizard + tray +
packaging), Windows CI green (fmt/clippy/test/build, artifact ~218 KB),
XMRig 6.27.0 pin filled from official SHA256SUMS (asset
`xmrig-6.27.0-windows-x64.zip`), release workflow present. Not ready to
mine: clean-Windows Defender/SmartScreen/PUA tests + visual tests have
not passed yet.
Date: Thursday, 24 December 2026.

The name **Tenax** comes from Latin: tenacious, holding fast, not
easily letting go.

## Goal

Use idle personal computers and laptops to mine Monero (XMR), with the
philosophy:

- fast;
- simple;
- portable on Windows;
- installation and use as easy as one click;
- visible, stoppable, and cleanly removable.

The functional inspiration is the easy configuration and resource
limiting of `silent-XMR-miner`.

## Main decisions

### Rust as manager, XMRig as engine

`tenax` does not rewrite RandomX. The Rust app is responsible for:

1. running the first wizard;
2. creating the XMRig configuration;
3. running and supervising the XMRig process;
4. showing status and hashrate;
5. managing autostart if the user chooses it;
6. checking for updates;
7. providing a clean uninstall.

The reason is simple: mining speed is determined by RandomX, CPU cache,
RAM, huge pages, and XMRig. A thin Rust layer adds little overhead
without sacrificing hashrate. Writing a new RandomX miner would be big,
slow to build, and risky to make slower.

The process, folder, configuration, and mining status must be easy for
the user to find. The app is installed only on the user's own computer
or with the owner's permission.

## User experience

### Installation

v0.1 is Windows 10/11 x64 only. The release is one portable archive:

```text
tenax-windows-x64.zip
SHA256SUMS
```

The project focuses only on Windows. Other platforms are out of scope
for this design.

Archive contents:

```text
tenax.exe
engine/xmrig.exe
engine/LICENSE-XMRig
config.example.toml
README.md
```

The user extracts the archive and clicks `tenax`. No Rust, Python,
extra Visual C++ runtime, or system service is needed for the basic
mode.

XMRig is not stored as a binary in the repo. Release CI fetches the
pinned official XMRig version, verifies the pinned SHA-256, then
packages it together with its license and source link. This keeps the
repo clean and the release one-click, including when the target
computer is offline after the archive is moved.

### First wizard

The wizard asks only what is truly needed:

1. public XMR wallet address;
2. pool prefilled with HashVault; the user can still change the
   endpoint themselves;
3. CPU profile: Eco, Balanced, or Max;
4. run mode: always, or only while the computer is idle;
5. autostart at login: yes or no, default yes (persistent).

Seed phrases and private keys are never asked for.

After the wizard finishes, mining starts immediately and the app lives
in the Windows system tray. Settings are stored in one human-readable
file.

### Windows tray

The tray is mandatory since v0.1 and is the main interface:

- left-click icon: small status window;
- right-click icon: Start/Pause/Resume menu, CPU profile, idle/always
  mode, Settings, Logs, autostart, Check update, Exit;
- tooltip: status, hashrate, profile, and pool;
- different icons for mining, pause, and error;
- closing the status window returns the app to the tray;
- Exit from the menu stops XMRig cleanly, then closes the app;
- running `tenax.exe` a second time opens the status of the already
  running instance, not a second miner;
- the icon is re-added after Windows Explorer restarts;
- notifications only for important status changes and errors, not
  periodic reports.

Setup and status windows use native Windows controls, black-and-white
monochrome, short labels, and only important information on the
surface. Detail goes to Logs. No Electron, Tauri, webview, or large
GUI framework.

### Daily use

Minimum commands:

```text
tenax          # wizard if no config yet, then start
tenax status   # status, hashrate, pool, uptime
tenax stop     # clean stop
tenax config   # change wallet, pool, profile, mode
tenax doctor   # check CPU, RAM, huge pages, engine, pool
tenax update   # check and install updates after confirmation
tenax uninstall
```

The CLI remains available for diagnosis and automation, but normal use
needs no console.

## Resource profiles

| Profile | Thread target | Behavior |
| --- | ---: | --- |
| Eco | around 25% | low priority, suits laptops |
| Balanced | around 50% | default |
| Max | up to 100% | for dedicated mining computers |

The percentages are thread-count targets, not a promise of exact CPU
percentage. RandomX is also cache-bound: XMRig's reference need is
2 MB L3 per thread, fast-mode dataset around 2,080 MB per NUMA node,
and an initial 256 MB cache. So a CPU with many threads cannot
necessarily use all of them efficiently.

RAM modes:

- Enough RAM: RandomX fast mode.
- Tight RAM: light mode, with a warning that hashrate drops a lot.
- Huge pages are enabled when the system allows. XMRig cites typical
  hashrate gains of 20-30%, and RandomX can gain up to 50%.
- MSR mod is not used. `WinRing0x64.sys` is not packaged. Huge pages
  are used only when Windows allows them without an extra driver.

## Run and stop rules

Safe defaults:

- pause while the laptop is on battery;
- idle mode uses XMRig's built-in `pause-on-active`, default resume
  after 300 seconds without activity;
- one instance per user;
- if XMRig crashes, limited restart with growing delay, then stop and
  show an error;
- Ctrl+C or `tenax stop` stops XMRig cleanly;
- autostart defaults on from the wizard; turning it off requires the
  lock password;
- uninstall removes autostart and app files, then asks whether the
  configuration/wallet address should also be deleted.

A temperature limiter is not in v0.1. CPU temperature on Windows is not
always available without a driver or special rights. A false promise
is worse than a deferred feature. v0.1 protection is the CPU profile,
battery pause, and idle mode. A temperature limiter is a later
candidate after testing on user devices.

## Pool

The v0.1 preset pool is HashVault:

```text
primary:  pool.hashvault.pro:443
backup:   pool.hashvault.sh:443
TLS:      on, certificate pinned by fingerprint
pool fee: 0.9% per the HashVault page when this design was made
payout:   minimum configurable from 0.001 XMR; wallet default 0.11 XMR
```

HashVault picks a server by geographic position from the primary
hostname. The `.sh` domain is the official backup mirror for the same
pool, account, balance, statistics, and API; HashVault recommends
adding that domain as failover.

The wizard must remind the user to lower the payout threshold in the
HashVault dashboard when hashrate is small. The 0.001 XMR minimum is
not the default; unchanged, payout waits for 0.11 XMR.

The TLS fingerprint is not written from memory. At implementation
time, the fingerprint is taken from the current official HashVault
configuration, tested against both endpoints, then pinned in code and
recorded in the release notes. If the fingerprint changes, the app
fails closed and shows a clear error.

P2Pool is not in the MVP. P2Pool is attractive because it is
decentralized and has no pool fee, but it needs `monerod` and a synced
P2Pool process. That conflicts with the portable one-click goal on old
laptops. P2Pool can be a later mode for one main computer, not
installed on every laptop.

## Configuration

One `config.toml` file in the app folder for portable mode:

```toml
wallet = "PUBLIC_XMR_ADDRESS"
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

`donate_level` is XMRig's built-in donation and must be shown openly
in the wizard.

The XMRig configuration is generated from this file. The user does not
need to edit XMRig JSON manually.

## Code architecture

One Rust crate, no workspace and no plugins:

```text
src/
  main.rs       # CLI and main flow
  config.rs     # read, validate, write config.toml
  engine.rs     # build XMRig config, run, supervise, stop
  doctor.rs     # check device and engine
  platform.rs   # autostart and Windows paths
  tray.rs       # tray icon, menu, tooltip, notifications
  window.rs     # native Windows setup and status windows
  update.rs     # check releases and verify checksums
```

The initial scaffold uses zero external dependencies: a small config
parser, an XMRig JSON generator, and a Win32 tray directly through
`std` FFI. Dependencies are added only when a real need proves it,
for example update checksum verification or an HTTPS client.

No large async runtime just to supervise one child process. Standard
threads and light polling are enough.

Status comes from the XMRig HTTP API bound only to `127.0.0.1`, using
a random per-install token. The API is not opened to the LAN in the
MVP.

## Windows focus and release

Target is Windows 10/11 x64 only. The repo was made private first,
then published as a clean squash under MIT.

GitHub Actions CI:

- `cargo fmt --check`;
- `cargo clippy -- -D warnings`;
- `cargo test`;
- Windows x64 release build;
- fetch the pinned official XMRig version;
- verify the XMRig SHA-256;
- package the portable archive;
- produce `SHA256SUMS`;
- upload artifacts only for release tags.

### Windows Defender and SmartScreen gate

The release target is a `tenax.exe` clean of malware/PUA detection on
updated Windows 10/11. No OV certificate is used. Because the binary
is unsigned, a SmartScreen warning may still appear and is accepted
as a v0.1 limit. The Defender target is a test gate, not a promise
that design alone can give: Microsoft provides no known-list program
or false-positive prevention for developers.

The biggest risk is not the Rust app, but the mining engine. Official
XMRig can be recognized by Defender as CoinMiner/PUA because the
mining category is watched. Renaming files, repackaging, or disguising
the binary is not a solution and is not done.

Design requirements to suppress false alarms:

1. The binary is unsigned and uses no OV certificate. Self-signed
   signatures are also not used, because they build no public trust.
2. Complete, consistent Windows metadata: product name,
   company/publisher, description, version, and icon.
3. No packer, obfuscator, UPX, dropper, installer script, or modified
   binary of unclear origin.
4. `WinRing0x64.sys` is not packaged and MSR mod is off.
5. XMRig is fetched only from the official release, version and
   SHA-256 pinned, then verified in CI.
6. The app does not change Defender settings and does not create its
   own exclusions.
7. Every release candidate is tested on clean Windows 10 and Windows
   11 VMs with the latest Defender and intelligence: download,
   extract/install, run the wizard, mine, pause, autostart, update,
   and uninstall.
8. Testing covers PUA protection in audit and block modes,
   SmartScreen, and Smart App Control when available.
9. If `tenax.exe` or the installer is detected, the exact released
   file is submitted as a software developer to Microsoft Security
   Intelligence and the release is held until a final decision.
10. Checksums, release notes, and XMRig origin are published with the
    artifact.

If XMRig is still detected as CoinMiner/PUA after testing and
submission to Microsoft, v0.1 must not be claimed free of false
alarms. The remaining choices must be decided before release: the
user manually allows the file on their own computer, the mining
engine strategy changes, or the release is postponed.

## Security and privacy

- Only the public wallet address is stored.
- No `tenax` telemetry.
- No outbound connections besides the pool, requested/approved update
  checks, and release downloads.
- The pool uses TLS when the endpoint supports it.
- Updates are installed only after confirmation; checksums are
  verified and the old version is kept for rollback.
- The config file uses the current user's ACL on Windows.
- Logs do not record the API token.
- The default worker name does not use the user's real name or device
  serial number.

## Economic feasibility test

Before mining 24 hours, `doctor` and a trial period must answer:

```text
stable hashrate (H/s)
extra wall consumption (W)
electricity tariff (Rp/kWh)
estimated XMR per day
value of output per day
electricity cost per day
```

Cost formula:

```text
cost/day = extra_watts / 1000 x 24 x tariff_Rp_per_kWh
```

An old laptop can produce XMR yet still lose money once electricity,
heat, fan noise, and battery wear are counted. The fastest profile is
not necessarily the most sensible; what matters is comfortable H/s
per watt.

## Stages

### v0.1 - proof it runs

- Windows x64;
- native Windows wizard window;
- tray with status, control menu, tooltip, and error notifications;
- TOML configuration;
- pinned XMRig in the release archive;
- Eco/Balanced/Max profiles;
- battery pause and idle mode;
- status, stop, doctor, uninstall;
- persistent autostart (Scheduled Task logon + registry fallback);
- config and XMRig-config generation tests.

### v0.2 - Windows maturation

- verified updates;
- more detailed pool failure reports;
- Defender test results monitored on every release.

### v0.3 - only if proven necessary

- per-device tested temperature limiter;
- specific-hours schedule;
- authenticated LAN dashboard;
- P2Pool mode for a main computer.

## Deliberately skipped

- Rewriting RandomX in Rust.
- Large GUI, Electron, webview, database, user accounts, cloud
  dashboard.
- Managing many computers from one server in the MVP.
- GPU mining.
- Coins other than XMR.

## Still-open decisions

1. If XMRig is still detected as CoinMiner/PUA, is manual user
   allowance accepted, or does the engine strategy change?

Decisions locked Thursday, 24 December 2026: the name Tenax
(`tenax-xmr`), Windows focus, private repo first, HashVault preset
pool, tray mandatory since v0.1, and no OV certificate.

## Design sources

- Inspiration repository: <https://github.com/operationalguy/silent-XMR-miner>
- XMRig CPU documentation: <https://xmrig.com/docs/miner/config/cpu>
- RandomX optimization guide: <https://xmrig.com/docs/miner/randomx-optimization-guide>
- Huge pages documentation: <https://xmrig.com/docs/miner/hugepages>
- XMRig command-line options: <https://xmrig.com/docs/miner/command-line-options>
- HashVault Monero: <https://hashvault.pro/monero>
- Microsoft, software developer FAQ: <https://learn.microsoft.com/en-us/defender-xdr/developer-faq>

## Password lock

First setup requires a password (min 6); config stores only
`lock = "salt:hash"` (pure-std SHA-256, random OS-RNG salt, 100k
iterations, `lock` module). Tray Pause/Exit/turning Autostart off and
CLI autostart-off/uninstall require the correct password when a lock
is set; Start/Resume are free. Old configs without a lock are
allowed, doctor WARN. Forgot it = delete config.toml. Limit: prevents
casual clicks only; admin/config-file access can still kill the
process/delete the config. Not encryption.

## Persistence

Owner decision Thursday, 24 December 2026: Tenax must not die because
the computer/laptop restarts or shuts down. Mechanism without
admin/service (service rejected: needs admin, Defender risk):

- User Scheduled Task `Tenax`: logon trigger, 30-second delay,
  restart-on-failure 3x/1 minute (a crashed tray revives, a clean Exit
  does not), battery does not stop it, StartWhenAvailable. Install
  failure (policy) -> fallback registry Run HKCU. Autostart on in
  config + missing task = the tray reinstalls it at start (self-heal).
- Atomic desired state in `tenax.state`: running/paused/stopped.
  Start/Resume=running, Pause=paused, deliberate Exit=stopped.
  Shutdown/restart (WM_ENDSESSION) stops the engine cleanly without
  changing desired: mining resumes as before at next login. Manual
  Pause stays paused; Exit stays stopped until a manual Start. A
  corrupt/missing state file reads as running (persistent is the
  default).
- Engine crash: limited supervisor restart (already present). Tray
  crash: task restart-on-failure. Wake from sleep/hibernate
  (WM_POWERBROADCAST): stale status dropped, immediate tick. Explorer
  restart (TaskbarCreated): tray icon reinstalled. Single-instance
  stays: a second instance is rejected.
- Limit: resumes after user login, not before login; a fully
  powered-off laptop stops; admin/user can still disable the
  task/process/files manually. The password lock only prevents
  stopping through Tenax.

### Persistence hardening plan

Status: design approved by the owner Friday, 25 December 2026 to be
recorded first; not yet implemented. Existing baseline: login
autostart, restart-on-failure, registry fallback, task self-heal,
desired state, resume after shutdown/sleep, and HashVault failover.

Recommended work order:

#### Core package

1. **5-minute periodic trigger.** The `Tenax` Scheduled Task gains a
   periodic trigger besides logon, with `IgnoreNew` so it never
   creates a second instance. If the tray process is force-killed
   while autostart is on and desired state is not `stopped`, Tenax
   revives by the next trigger at the latest. Desired `paused`
   revives the tray in a paused state, not forced mining. A lawful
   Exit with password (`stopped`), autostart off, and uninstall are
   not fought.
2. **Heartbeat + watchdog.** Tenax writes an atomic heartbeat every
   60 seconds: time, version, desired state, engine status, pool,
   hashrate, and restart count. The supervisor treats the engine as
   hung if the local API is stale or hashrate is continuously zero
   for a set threshold (initial: 5 minutes) while conditions say it
   should be mining. Idle mode, battery pause, manual pause, and a
   detected pool outage do not count as hung. A future guardian uses
   a heartbeat stale by >5 minutes as a sign the tray is unhealthy.
3. **Config + state backup.** After config/state is successfully read
   or changed, save the last valid copy atomically with a checksum.
   If the main file is corrupt, restore only from a backup whose
   checksum and parse are valid; a still-valid main file is never
   overwritten by an old backup. Local backups follow the user ACL
   and are not sent to peers. Guardian encrypted backup remains a
   separate plan in `docs/guardian-iroh.md`.
4. **Crash-loop backoff.** Failed engine restarts/repairs use a
   growing delay (initial: 1, 2, 4, 8, 16, then max 30 minutes). The
   counter resets after 30 stable minutes. A circuit breaker stops a
   restart loop from eating CPU and writing logs, and gives a clear
   status in `doctor`; recovery is still tried at the next delay.
5. **Compact health log.** Rotating event log, max 1 MB: start,
   lawful stop, crash, restart, hung heartbeat, config recovery,
   desired-state changes, and the last stop reason. `doctor`
   summarizes uptime, restart count, last failure, and trigger/task
   health. The log contains no wallet, password, lock hash, or API
   token.

#### Next stage

6. **Guardian + offline repair cache.** A separate guardian stores a
   signed repair package in a different folder. If `tenax.exe` or
   `engine/xmrig.exe` is missing/corrupt, the guardian verifies the
   manifest + hash, then reinstalls without waiting for a peer/Iroh.
   Config, state, and the lock password are not overwritten.
7. **A/B rollback.** Keep the last healthy version as a backup slot.
   A new version must pass the heartbeat and engine-status gates; if
   it fails within the trial period, return automatically to the
   healthy slot and record the reason. Manual downgrade remains a
   user decision.
8. **Path self-heal.** When Tenax starts from a new location and
   autostart is indeed on, update the Scheduled Task action to the
   running `tenax.exe` path. The guardian stores the canonical
   install location so a moved folder does not leave the task
   pointing at a missing file.
9. **Session triggers.** Unlock, RDP connect/disconnect, and waking
   from sleep/hibernate trigger a re-check of desired state, battery,
   idle, tray icon, and engine health. Session triggers do not turn
   a lawful Pause/Exit into mining.
10. **Thermal + battery guard.** Pause before temperature/battery
    reaches a critical limit and resume with hysteresis once safe.
    An unreliable Windows temperature sensor must not be the sole
    decider; readings must be tested per device and sensor failure
    recorded, not silently stopping mining forever.

#### Limits and acceptance

- Still no Windows Service/admin and no running before login.
- All triggers, guardian, cache, and logs are visible to the user;
  uninstall removes trigger/guardian and asks about config/cache.
  Tenax does not change Defender settings.
- Persistence does not fight a lawful Exit, manual Pause, autostart
  off, uninstall, or an admin deliberately removing components.
- Minimum acceptance tests: force-kill the tray, kill/simulate a
  hung engine, corrupt config/state, repeated crashes, move the
  folder, unlock, RDP, sleep/resume, restart/shutdown, lawful Exit,
  autostart off, and uninstall. Every scenario must prove the
  desired state is honored.

### Resilience design

Status: approved by the owner Friday, 25 December 2026 to be recorded
in the design first; not yet implemented. Focus: persistence and
resilience against crashes, power loss, corrupt files, hung
processes, interrupted updates, and partial failures.

Principles:

- Separate processes and responsibilities so one failure does not
  bring everything down.
- All Start/Pause/Resume/Exit/repair/update operations are
  idempotent: safe to repeat after a crash.
- Transactional, verified state; no half-written file is trusted.
- Graceful degradation: a failing feature is disabled/limited,
  healthy functions keep running, and the cause is visible in
  status/log/doctor.
- Persistence does not fight a lawful Exit, manual Pause, autostart
  off, uninstall, or an admin deliberately removing components.

Design:

1. **Three separate processes.** Tray/UI, mining supervisor, and
   guardian are split. A hung UI does not stop mining; a dead
   supervisor is revived by the guardian; a dead guardian is revived
   by the Scheduled Task. Local communication uses a user-ACL channel
   and versioned messages.
2. **Windows Job Object for XMRig.** The engine goes into a job so it
   never becomes an orphan process, child processes are cleaned up
   too, and CPU/RAM limits can be enforced. Process identity uses
   PID + process creation time so a reused PID is never killed by
   mistake.
3. **Intent journal.** Before an important action, Tenax records the
   intent, generation, and action stage. A crash mid
   Start/Pause/Exit/update/repair is reconciled on revival: finish
   the safe stage or roll back to the last valid state.
4. **A/B state + checksum + fsync.** Config/state alternate between
   two slots with a generation number and checksum, written
   atomically and fsynced at the commit point. A corrupt slot is
   rejected; the newest valid slot is used. Power loss while writing
   does not corrupt both.
5. **File + registry state mirror.** A desired-state and generation
   summary is mirrored to the user registry as a backup if the file
   is corrupt, the disk is full, or the folder is unwritable.
   Reconciliation picks the newest valid generation; the mirror is
   not a place for wallet, password, lock hash, or token.
6. **Mutual watchdog + fencing.** Tenax and the guardian check each
   other's heartbeat. Ownership leases and generation numbers stop a
   late-waking old process from disturbing a new instance or running
   two miners at once.
7. **RegisterApplicationRestart.** Tenax registers Windows app
   restart for crashes/Windows Update as an extra layer besides the
   Scheduled Task and registry fallback. Desired `stopped`,
   autostart off, and uninstall are still not fought.
8. **Startup self-test + degraded mode.** At start, check config,
   state, binary/engine hashes, folder permissions, disk space,
   Scheduled Task, local API, pool DNS/TLS, and the old heartbeat.
   Failure produces a safe/limited mode with a clear cause, not total
   death or a restart loop.
9. **Update/repair transactions.** Download, manifest/hash
   verification, staging, install, heartbeat test, commit, and
   rollback stages are recorded in the journal. Files locked by
   antivirus/other processes are retried with backoff. Interruption
   midway leaves no half-finished install.
10. **XMRig isolation.** The engine runs with minimum rights, data
    folder separate from the binary, user ACL only. A stricter
    sandbox/restricted token is used only if Windows testing proves
    huge pages, pool networking, and the local API still work.
11. **Resource-pressure resilience.** Below-normal process priority,
    threads ramped gradually after resume/start, and RAM/handle/GDI
    leak monitoring. Resource pressure lowers load gradually before
    the engine is forced to restart.
12. **Local black box.** Ring buffer of recent events, rotating
    health log, Windows Event Log for important events, and an
    optional local minidump. `doctor` shows the last death cause,
    restart count, recovery MTTR, and currently degraded components.
    Secrets never enter shared logs/dumps.
13. **Chaos tests + soak test.** Mandatory test matrix: kill
    tray/supervisor/guardian/engine, hung process, corrupt
    config/state, full disk/read-only folder, system clock jumps,
    network/pool outage, Explorer death, lock/unlock, RDP,
    sleep/hibernate/resume, Windows Update restart, interrupted
    update/repair, locked files, and a 72-hour soak test. Every
    scenario proves desired state, single-instance, rollback, and no
    orphan processes.

Recommended implementation order:

1. Job Object + process identity.
2. Intent journal + A/B state/checksum/fsync.
3. Startup self-test + degraded mode.
4. Chaos tests for the core package.
5. Split supervisor/guardian + mutual watchdog/fencing.
6. Update/repair transactions + full black box.
