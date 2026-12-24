# Tenax Package C — Maximum Guardian Implementation Plan

Owner decision: Friday, December 25, 2026, chose Package C.
Package C covers Package A + B + maximum guardian. It is built in small,
verified stages; each stage must have green CI before the next stage is
claimed. Ponytail ultra is the first priority, with the 26 addyosmani skills
as the process beneath it. Reviewers 2–4 only send files to the lead
maintainer; GitHub/push/PR/merge/CI are held by the lead maintainer. No new
dependencies without the owner's explicit permission. Iroh/mesh is not part
of this stage unless the owner orders it again.

## Shared contract

- Desired state remains the source of truth: running/paused/stopped.
  Pause stays paused, a legitimate Exit stays stopped, autostart off and
  uninstall are never fought.
- Every Start/Pause/Resume/Exit/repair/update action is idempotent.
- State/config/journal files use generations + checksums + atomic writes.
- Secrets never enter logs/heartbeat/IPC: full wallet, password, lock hash,
  and API token are never recorded.
- Guardian/supervisor are transparent, logged, easy to uninstall, without
  admin/service, and never change Defender.
- The existing XMRig Job Object is kept.

## Stage 1 — Package A

- Scheduled Task periodic trigger every 5 minutes + IgnoreNew.
- Atomic heartbeat every 60 seconds + watchdog for a stuck API/hashrate.
- Backup of the last valid config/state + checksum.
- Exponential backoff + circuit breaker.
- Rotating health log + doctor summary.

## Stage 2 — Package B

- Intent journal for Start/Pause/Resume/Exit/update/repair.
- State A/B with generation/checksum/fsync + a compact registry mirror.
- Startup self-test + degraded/safe mode.
- Lock on wallet/pool changes + redacted change audit.
- Circuit breaker per subsystem.
- Automated chaos tests for state/config/process/network.

## Stage 3 — Package C

- Split tray/UI, mining supervisor, and guardian.
- Mutual watchdog + lease/generation against split-brain.
- Adopt a healthy XMRig after a tray/supervisor restart.
- Supervisor handover without killing the engine.
- Offline repair cache with signature/manifest/hash.
- A/B rollback to the last healthy version.
- Journaled transactional repair/update.
- Release package includes the guardian + uninstall documentation.

## Completion gates

- Windows/deny/fuzz CI green.
- Every binary's size reported and under the agreed gate.
- Release artifact contents + checksums verified.
- Real Windows/Defender/visual testing remains a separate gate before any
  claim of being ready to mine.
