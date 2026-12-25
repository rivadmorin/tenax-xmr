# Tenax Architecture

Single source of truth for structure. DESIGN.md holds product decisions,
docs/guardian-iroh.md the future network design, docs/package-c-plan.md
the guardian stages, docs/build-prep-plan.md the build/test phases.
If documents conflict, this file wins for structure and the newest
owner decision wins for behavior.

## 1. System context

- User: owner of the Windows computer, or someone with owner permission.
- Tenax tray manager (Rust, zero runtime dependencies) supervises
  official pinned XMRig; RandomX mining is never reimplemented.
- Pool: HashVault only, `pool.hashvault.pro:443` primary,
  `pool.hashvault.sh:443` failover, TLS. Wallet is public address only;
  seed/private key are never requested, stored, or transmitted.
- Distribution: public MIT GitHub repo, GitHub Release zip +
  SHA256SUMS, PowerShell one-line installer with ISP-block fallbacks
  (direct, DNS-over-HTTPS, mirrors; checksum always decides).
- No telemetry, no account, no cloud service, no admin, no Windows
  Service, no Defender changes or exclusions, no WinRing0/MSR.

## 2. Components (current, single process)

| Module | Responsibility | Depends on |
|---|---|---|
| `main` | CLI dispatch, scheduled-launch gate | all |
| `config` | config.toml parse/validate/serialize, pool allowlist, fingerprint format | lock |
| `wizard` | first-run form model and validation | config |
| `window` | native Win32 setup/status/password dialogs, modal guard | config, wizard, winutil |
| `tray_glue` | tray icon/menu, tick loop, desired-state application, watchdog, heartbeat | config, engine, platform, runner, health, state |
| `platform` | menu/tooltip state mapping, power/idle helpers | runner types |
| `runner` | supervisor state machine, spawn/stop XMRig, status API fetch, single instance | config |
| `engine` | XMRig runtime JSON generation | config |
| `state` | desired state running/paused/stopped, strict parse | health backup |
| `health` | atomic write, backup+checksum, heartbeat, rotating log, watchdog | lock |
| `lock` | SHA-256, salted iterated password hash, verify | std |
| `release` | autostart task/registry, update check, uninstall | std + schtasks/reg/curl |
| `doctor`, `doctor_security` | read-only diagnostics | config, engine, health |
| `winutil` | wide-string FFI helper | std |

Rules: leaf modules never depend upward; FFI stays in
window/tray_glue/runner/platform; pure decision logic (supervisor,
watchdog, scheduled gate) is unit-tested without Win32.

## 3. Future components (Package B/C, not yet built)

- `journal`: intent journal for Start/Pause/Resume/Exit/update/repair.
- State A/B slots with generation + checksum + fsync, registry mirror.
- Split processes: tray/UI, mining supervisor (sole XMRig and Job
  Object owner), guardian (repair/rollback, never owns engine).
- Local IPC: closed message list, no free-form/shell/secrets, frame
  cap 4096 bytes, per-role send rights, lease TTL 15 s with generation
  fencing against split-brain.
- Offline repair cache: signed manifest + hash verified before execute.
- Iroh mesh: design only; no dependency or code until owner orders it.

## 4. Data and file formats

All files live next to tenax.exe (portable) or %LOCALAPPDATA%\Tenax
(installer). Formats are versioned by content, tolerant to unknown
fields, strict where safety matters:

- `config.toml`: wallet, pool, profile, mode, autostart, lock
  `salt:hash`, optional TLS fingerprint. Unknown keys ignored;
  invalid values fail closed with a named error.
- `tenax.state`: one line `desired=running|paused|stopped`. Missing =
  running (new install); corrupt = stopped (never invent desire).
- `tenax.heartbeat`: epoch, version, desired, state, hashrate,
  restarts. No wallet, token, or lock material.
- `logs/health.log` rotating 1 MB, `logs/xmrig.log` rotating 5 MB.
- `engine/runtime.json`: generated XMRig config incl. local API token;
  regenerated, never hand-edited, never logged.
- Backups: `<file>.bak` + `<file>.bak.sha256`; restore only when the
  main file is corrupt and backup checksum + validation pass.
- Migration: old configs keep working; new fields default safely;
  explicit user choices (autostart off, paused, stopped) never reset.

## 5. State machines

- Desired: running / paused / stopped. Source of truth; Pause and
  legitimate Exit are never fought by triggers, watchdog, or guardian.
- Supervisor: Idle, Running, Paused, Backoff, Failed, Stopped.
  Bounded exponential backoff (5 s base, 5 min cap), stable run resets
  restarts, Failed half-open retry after 30 min, watchdog restart only
  after 10 min grace and 5 min of bad samples while desired=running.
- Scheduled launch (`tray --scheduled`): exits silently when autostart
  off, desired stopped, config unreadable after restore attempt, or a
  tray already runs. Manual launch always may open.

## 6. Error taxonomy

- User error: invalid wallet/pool/password; message names the field,
  nothing is written.
- Environment error: engine missing, pool unreachable, disk full,
  task creation denied; tray shows state + doctor explains; registry
  fallback covers task denial.
- Corruption: config/state/backup checksum mismatch; restore from
  valid backup or fail closed (stopped), never guess.
- Security refusal: checksum mismatch in installer/repair, lock
  password wrong/cancelled, pool outside allowlist; action denied.
- Every error path is logged to health log without secrets.
- Panics are caught by a hook that writes `panic: ...` to the health
  log before the default hook; a crash leaves evidence.
- Poisoned UI mutexes recover via `into_inner` instead of panicking
  repeatedly in the Windows message path.
- Engine API connect and read both time out at 3 s; response size is
  capped at 64 KB; corrupt chunked bodies stop, never panic.
- Tray top-level errors are logged with reason; scheduled launches
  stay silent in UI but never silent in the log.

## 7. Security and privacy

- Threat model: casual local user (lock gate), ISP DNS blocking
  (DoH/mirror/failover), tampered download (SHA-256), other local
  processes (named mutex, API token on 127.0.0.1), pool MITM (TLS,
  optional pinned fingerprint).
- Out of scope: Windows admin attacker, kernel malware, physical
  access; lock is a casual gate, not encryption.
- Secrets never in logs, heartbeat, IPC, network, or repo.
- Unsigned binary, no OV certificate (owner decision); SmartScreen
  warning expected; Defender result is a release gate, not a claim.
- XMRig is GPL-3.0, fetched pinned from official release, license and
  source link shipped in the archive; Tenax itself is MIT.

## 8. Resource and performance budget

- tenax.exe under 5 MB gate (about 0.52 MB today); zip about 3.1 MB.
- Zero runtime dependencies; native Win32 UI; no webview/framework.
- Polling: status tick about 5 s, heartbeat 60 s, status window
  refresh 2 s only while open; no busy loop.
- Hashrate is XMRig/CPU/RAM bound; profiles Eco/Balanced/Max are
  thread targets, not CPU percentage promises.
- Thermal limiting deferred: Windows CPU sensors unreliable without
  driver; battery pause and idle pause are the safety defaults.

## 9. Compatibility

- Windows 10/11 x64 only. Per-user install, no admin.
- DPI awareness and 125-150% scaling are a known gap to close in the
  Windows maturation stage; fixed-pixel dialogs must be verified.
- Multi-session/RDP: named mutex is per-session (`Local\`); duplicate
  tray across sessions is a known limitation, documented, not hidden.
- English-only repo writing and UI; chat with owner stays Indonesian.

## 10. Build, release, versioning

- CI every push: windows (fmt, clippy -D warnings, test, release
  build, size gate), cargo-deny, parser fuzz 60 s.
- Release workflow packages pinned XMRig, SHA256SUMS, publishes
  GitHub Release; installer always fetches latest release and
  verifies checksum before extracting.
- Versioning: semver tags; update check reports only, never
  auto-replaces the running binary.
- Rollback: previous release zip remains downloadable; config/state
  preserved across reinstall and rollback.

## 11. Testing strategy

- Unit: pure logic (supervisor, state, lock, config, watchdog,
  scheduled gate, formatting).
- Fuzz: config/state/summary/lock parsers must never panic or hang.
- CI: compile/clippy/test/deny/fuzz on clean runners.
- Manual matrix: docs/build-prep-plan.md Phase 3-4 on real Windows,
  including Defender/SmartScreen/PUA and persistence rows.
- Chaos (Package B): kill tray/engine, corrupt files, disk full,
  clock skew, pool disconnect vs stuck engine distinction.

## 12. Open decisions (owner)

- Guardian scope: full Package C vs local guardian first, Iroh later.
- Mature dependencies (windows-sys, argon2, serde) one by one under
  size gate, or zero dependencies non-negotiable.
- Unimplemented design promises: build or cut (menus, icons,
  notifications, CLI status/stop).
- Release signing key custody if repair packages get signed.
- XMRig Defender PUA outcome: manual allow, engine change, or delay.

## 13. Definition of done

A stage is done when code, tests, docs, and CI agree; binary sizes are
reported; reviewers' P0/P1 findings are closed; and any claim about
Windows/Defender/mining is backed by the manual matrix, not by CI.
