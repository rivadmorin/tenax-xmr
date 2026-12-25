# Peer repos reflection — 25 December 2026

Studied similar projects to learn how Tenax should grow. Features
from hidden-miner builders are listed only to reject them: Tenax
stays transparent, own-computer only, easy to find and remove.

## Peers

### IdleRig (zkuba/idlerig, MIT, Python)
Closest legitimate peer. Activity-aware XMRig controller, tray,
local web UI, watchdog with back-off, no orphaned miners.
- Three activity states with thread levels: active 25%, idle 50%
  after 2 min, away 75% after 10 min or lock screen. Tenax today:
  binary pause-or-run. Gradual levels are the single biggest UX
  lesson.
- Thread/pool changes applied live through XMRig HTTP API
  (`PUT /2/config`), restart only if API change cannot confirm.
  Tenax restarts engine for profile changes.
- Guided setup downloads and verifies XMRig, then starts mining.
  Tenax bundles pinned XMRig in the zip; equivalent trust, simpler.
- Tray color encodes state (mining/dev-fee/paused). Tenax tooltip
  only; colored states are cheap and readable.
- Warns plainly Windows Security blocks XMRig download. Same
  honesty Tenax keeps.

### Gupax (gupax-io/gupax, Rust, egui)
Mature Rust GUI uniting P2Pool + XMRig, stable release, CI + audit
workflows, daemon mode, system tray, benchmarks tab, payout
calculator, process resource monitor.
- Lesson: simple/advanced split. Default surface tiny, advanced
  tabs hidden until enabled. Tenax wizard already simple; keep
  advanced config in file, not UI.
- Benchmarks and payout math answer "is this worth it" inside app.
  Tenax doctor could print expected XMR/day from hashrate.
- Heavy GUI framework cost: GPU/OpenGL requirement, large binary.
  Tenax native controls stay lighter; do not copy stack.

### XMRiGUI Windows (C# WinUI 3)
Profiles, session statistics, tray, log redaction, restart after
unexpected exit, one instance per session, CLI start/stop/open.
- Log redaction: wallet/token scrubbed from logs. Tenax logs avoid
  secrets by construction; redaction is belt-and-braces for
  xmrig.log which Tenax does not control.
- Session statistics: shares accepted/rejected, session earnings
  estimate. Tenax status shows hashrate/uptime only.

### Hidden-miner builders (SilentXMRMiner family, operationalguy)
Rejected as model; studied for what users of such tools expect
from persistence, translated to transparent equivalents:
- Idle mining at different CPU levels -> adopt as gradual states.
- Watchdog replacing removed miner/startup entry -> Tenax guardian
  Package C, transparent and logged.
- Battery stop, RAM-light mode, multiple pools by latency ->
  Tenax has battery pause + HashVault failover; light mode
  (`--randomx-mode=light`) worth a profile option for low-RAM.
- Injection, rootkit, Defender exclusions, process killer, remote
  config, delayed install -> never. These are why Defender flags
  the category; Tenax differentiation is refusing them.

## What Tenax already does better
- Zero runtime dependencies, ~0.5 MB, native UI, no webview/Python.
- Password lock on Pause/Exit/autostart-off; peers have none.
- Desired-state persistence honoring legitimate Exit/Pause.
- Pinned XMRig SHA-256 in release CI, cargo-deny + fuzz gates.
- ISP-block installer fallbacks with mandatory checksum.

## Adoption order (ponytail, after Windows proof)
1. Gradual activity states: active Eco / idle Balanced / away Max,
   live thread change via XMRig API, fallback restart.
2. Tray icon color per state.
3. Status shares accepted/rejected + XMR/day estimate in doctor.
4. Log redaction for xmrig.log tail shown anywhere.
5. Light RandomX mode profile for low-RAM machines.
6. Guardian Package C as transparent watchdog (already planned).

Not adopting: web UI, P2Pool bundle, GPU mining, remote config,
dev-fee, multi-coin. Each breaks lightweight/one-click scope.
