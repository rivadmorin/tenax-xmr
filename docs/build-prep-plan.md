# Tenax Build Preparation Plan

Status at plan time: public MIT repo, English-only writing, CI green
(windows/deny/fuzz), release v0.1.0 published, PowerShell one-line
installer with ISP-block fallbacks, Root logo banner on repo front page.
Not yet proven: real Windows run, Defender/SmartScreen/PUA behavior,
wizard/tray visuals, HashVault connection, real hashrate.

Rule: ponytail ultra first. No new dependency or install without the
owner's explicit permission. Reviewers 2-4 review only; the lead
maintainer writes code and handles GitHub/CI. Every stage ends with
green CI before the next stage is claimed.

## Phase 0 — Freeze and baseline

- Freeze feature scope for the test build: tray, wizard, lock,
  persistence, installer. No guardian/Iroh code yet.
- Record baseline: commit, tenax.exe bytes (542,720 at c0f8f50),
  zip bytes, SHA-256 of release assets.
- Sync README/DESIGN with actual code; remove promises not implemented
  or mark them planned.
- Gate: docs match code, CI green on the frozen commit.

## Phase 1 — Release build

- Run release workflow on the frozen commit.
- Verify artifact: tenax.exe, engine/xmrig.exe (pinned 6.27.0,
  SHA-256 verified), license, config.example.toml, README, SHA256SUMS.
- Verify no forbidden files (.sys/.bat/.ps1 inside zip), no WinRing0.
- Publish/refresh GitHub Release with honest notes: unsigned,
  SmartScreen warning expected, not Defender-tested yet.
- Gate: zip + SHA256SUMS downloadable, hashes match.

## Phase 2 — Installer verification

- Test one-liner on a clean Windows user profile:
  irm https://raw.githubusercontent.com/rivadmorin/tenax-xmr/main/install.ps1 | iex
- Check: download, SHA-256 verify, install to %LOCALAPPDATA%\Tenax,
  existing config/state preserved on reinstall, tray launches.
- ISP-block paths: direct, DNS-over-HTTPS, mirror fallback; pool test
  switches to pool.hashvault.sh when primary is blocked.
- Gate: install succeeds from PowerShell alone; checksum failure aborts.

## Phase 3 — Real Windows functional test

Matrix, each item pass/fail recorded:

- Wizard: wallet validation, pool preset, profile, mode, autostart,
  lock password minimum, wrong input errors.
- Tray: icon appears, left-click status, right-click menu,
  Pause/Resume/Exit password gate, wrong password denied.
- Status window: hashrate, profile, mode, pool, uptime, refresh.
- Mining: XMRig connects HashVault TLS, shares accepted, hashrate sane
  for the CPU, Eco/Balanced/Max thread behavior.
- Idle/battery: pause-on-active, pause-on-battery, resume.
- Persistence: reboot + login resumes, sleep/resume, Explorer restart
  re-adds icon, kill tray revives via 5-minute trigger, legitimate
  Exit stays stopped, Pause stays paused, autostart off respected.
- Uninstall: known files only, config question, task/registry removed,
  unknown files untouched.
- Gate: no crash, no orphan XMRig, desired state always honored.

## Phase 4 — Defender / SmartScreen gate

- Clean Windows 10 and 11, latest Defender intelligence.
- Download, extract, install, wizard, mine, pause, autostart, update
  check, uninstall; PUA audit and block modes; SmartScreen;
  Smart App Control if available.
- If tenax.exe is flagged: submit exact file to Microsoft as software
  developer, hold release until decision.
- If XMRig is flagged CoinMiner/PUA: owner decision — manual allow on
  own computer, change engine strategy, or delay release. Never add
  Defender exclusions or change Defender settings from the app.
- Gate: documented result per Windows version; no "false-alarm-free"
  claim without evidence.

## Phase 5 — Fix loop

- Triage findings P0/P1/P2 with reviewers 2-4 on the public repo.
- Small verified commits by lead maintainer; CI green each round.
- Re-run only the failed matrix rows plus persistence rows.
- Gate: P0/P1 closed, CI green, new release build published.

## Phase 6 — Package B, then C

Only after Phases 3-4 pass:

- Package B: intent journal, state A/B generation/checksum/fsync,
  registry mirror, startup self-test/degraded mode, lock wallet/pool
  changes, per-subsystem circuit breaker, chaos tests.
- Package C: tray/supervisor/guardian split, mutual watchdog + lease,
  adopt healthy XMRig, handover, offline repair cache, A/B rollback,
  transactional repair/update, guardian packaging.
- Iroh/mesh stays out unless the owner orders it again.
- Gate per stage: CI green, binary sizes reported, Windows matrix
  spot-check, reviewers sign off findings.

## Release gate for "ready to mine"

All must hold: CI green, release hashes verified, installer verified,
Windows matrix passed, Defender result documented, real HashVault
shares accepted, persistence honored after reboot. Until then the
status stays: beta test build, not ready to mine.

## Skill flow mapping (addyosmani 26, under ponytail ultra)

Define: interview-me, idea-refine, spec-driven-development,
constraint-driven-development. Plan: planning-and-task-breakdown,
context-engineering, source-driven-development. Build:
incremental-implementation, test-driven-development,
api-and-interface-design, frontend-ui-engineering,
accessibility-engineering, security-and-hardening,
observability-and-instrumentation, performance-optimization,
code-simplification, doubt-driven-development,
debugging-and-error-recovery. Verify: ci-cd-and-automation,
code-review-and-quality; browser-testing-with-devtools does not apply
(native Windows app, manual matrix instead). Ship:
git-workflow-and-versioning, documentation-and-adrs,
shipping-and-launch, deprecation-and-migration, using-agent-skills.
Irrelevant skills are skipped, never forced; ponytail ultra wins any
conflict with process ceremony.

Architecture completeness: docs/architecture.md is the structural
source of truth (components, future split, file formats, state
machines, error taxonomy, threat model, budgets, compatibility,
release/versioning, testing, open owner decisions, definition of
done). Remaining unknowns are owner decisions listed there, not
missing design.
