# Tenax Ponytail Ultra Audit — Friday, 25 December 2026

Scope: `DESIGN.md`, `docs/guardian-iroh.md`,
`docs/package-c-plan.md`, `src/` code (5,322 lines), CI/release,
packaging, fuzz. Read-only audit; this audit changed no code.
Package A commit `e351d9f` CI was still running when the audit started,
so code findings are source findings, not claims about the latest CI result.

## Verdict

Tenax's core is right and lean: thin Rust, official XMRig, zero runtime
dependencies, native tray, locked pool, desired state, Job Object.
What is not ponytail is the order and breadth: the design is already 982
lines across three documents, and Package C/guardian/Iroh were discussed
before the cheapest evidence was obtained, namely Tenax running on real
Windows and passing Defender.
Resilience features are being added on top of a foundation that still has
basic persistence holes. Fix those holes first; guardian after that.

## P0 — basic persistence can still fail

1. **A stale lock blocks revival.** `SingleInstance` is a `create_new`
   file only deleted on Drop (`src/runner.rs:278`).
   Kill the tray hard or crash it: `tenax.lock` is left behind, and the
   5-minute periodic trigger and the next logon fail to start forever
   until the file is deleted manually. This cancels Package A's
   persistence promise.
   Smallest fix: a Win32 named mutex or OS file lock released by the
   kernel when the process dies; the PID in the file is only diagnostic.
2. **The periodic trigger fights a legitimate Exit.** The task runs
   `tenax tray` every 5 minutes without distinguishing scheduled and
   manual launches.
   Desired `stopped` keeps mining off, but the tray process still comes
   back to life after a password-protected Exit. Smallest fix:
   a `tray --scheduled` argument; scheduled mode exits immediately when
   desired is `stopped` or autostart is off.
3. **Failed is a dead end.** Once `max_restarts` is exhausted, the
   supervisor enters `Failed`; the tick only revives `Stopped` and
   `Paused`, so there is no half-open/retry after a long cooldown.
   A circuit breaker without recovery is not persistence.
   Smallest fix: `Failed` may retry after a long cooldown
   (e.g. 30 minutes) or when conditions change.
4. **The Job Object collides with engine adoption.** The
   `KILL_ON_JOB_CLOSE` job kills XMRig when the tray dies. That is
   correct for anti-orphan behavior now, but impossible to combine with
   live-engine adoption/Package C handover without moving job ownership
   to the supervisor/guardian. The architecture decision must be explicit
   before supervisor code is written.

## P1 — design and code are out of sync

5. **Design promises not yet in code.** Profile/mode/Settings/Logs/
   Check update menus, distinct status icons, notifications, CLI
   `status`/`stop`/`config`, second instance opening status, config ACL,
   fail-closed pinned TLS fingerprint: written in `DESIGN.md`, not yet
   proven in code. An empty fingerprint is currently accepted, contrary
   to the design wording. Ponytail: strike the promise from the design
   or implement it; do not let both live.
6. **Stale document architecture.** The `DESIGN.md` module list still
   names `tray.rs`/`update.rs` and does not name runner/state/health/lock/
   doctor_security/tray_glue. Three overlapping documents
   (DESIGN, guardian-iroh, package-c-plan) will keep drifting.
   Smallest fix: one source of truth per topic, other documents only
   point to it.
7. **Local CI does not match GitHub CI.** `.github/workflows/ci.yml`
   in the workspace does not yet contain the deny/fuzz jobs added via
   the browser. The local snapshot is not a mirror of the repo; the next
   audit/push could overwrite the workflow unknowingly.
8. **The update check is almost certain to fail.** Private repo + curl
   without a token to the GitHub API latest release
   (`src/release.rs:194`). This feature gives the feeling of updates
   without a real update path. Ponytail: remove it until there is a
   release channel users can actually access.

## P1 — unclosed security and resilience gaps

9. **Secrets in files without ACLs.** `config.toml` (wallet + lock hash)
   and `engine/runtime.json` (wallet + API token) are written without
   user ACLs, even though the design promises them. The API port is
   fixed at 18080.
10. **A backup checksum is not authentication.** `config.toml.bak` +
    `.sha256` can be changed together by a local attacker; the backup is
    also overwritten on every tray start from the currently active
    config, so a wallet-redirected config becomes the legitimate backup.
    State is backed up but never restored.
11. **The watchdog can kill wrongly.** Zero hashrate/empty API for
    5 minutes triggers a restart with no RandomX initialization grace
    period on slow laptops and no distinction for a dropped pool.
    Watchdog restarts also consume the `max_restarts` budget toward a
    permanent `Failed`.
12. **Uninstall is too aggressive.** It deletes the entire exe folder
    recursively except config, then a delayed `cmd /C del` with a
    string-formatted path (`src/release.rs:245`). A portable folder mixed
    with other user files is lost too. Safe ponytail: delete only the
    known list of Tenax files.
13. **The engine log does not rotate.** `logs/xmrig.log` appends forever;
    the health log already rotates, the largest log does not yet.

## P2 — complexity that has not paid off yet

14. **Manual parsers and crypto.** The TOML/JSON parsers, SHA-256,
    iterated password hashing, and Win32 FFI are hand-written for zero
    dependencies. That made sense for a scaffold, but parsers/crypto/
    OS bindings are the classic ponytail exception: one mature crate
    (`serde`/`toml`, `argon2`, `windows-sys`) is lower risk than hundreds
    of manual lines. Still needs the owner's install permission and size
    measurement; do not adopt all of them at once.
15. **UI FFI dominates.** `window.rs` 973 + `tray_glue.rs` 999 lines,
    a global `Mutex` with `unwrap()` on the Windows message path. A
    poisoned mutex can turn a small error into cascading panics.
16. **Comments are 19% of lines.** Inline documentation is the owner's
    instruction and stays, but some comments repeat the code directly
    below them. Comments that add no reasoning are maintenance burden;
    trim only restatements, not those explaining why/invariants/security.
17. **`doctor_security.rs` gives a false sense of security.** 294 lines
    of string checks over its own files pass falsely with ease and do not
    replace real Defender/ACL/TLS testing. Keep what catches real drift,
    delete what only checks text Tenax itself just wrote.
18. **Fuzzing on every push is expensive.** 60 seconds of fuzzing +
    installing cargo-fuzz makes CI ±3 minutes for parsers that rarely
    change. Ponytail: scheduled/manual fuzz + regression corpus in unit
    tests; deny stays on every push.
19. **Tests do not touch Windows yet.** 39 pure unit tests are good, but
    zero evidence for wizard/tray/task XML/Explorer/sleep/Defender. The
    new task XML (principal without UserId, periodic CalendarTrigger)
    has not been validated on real Windows. This is the biggest risk,
    not missing features.
20. **Iroh has not passed the need test.** A mesh adds tokio, relay,
    pairing, keys, and Defender surface for a problem not yet proven to
    happen often. A local guardian + offline cache answers most of the
    need without a network. Iroh only if device count and breakage
    incidents prove it.

## What to keep

- Official pinned XMRig + SHA-256, no WinRing0/MSR/packer.
- Zero runtime dependencies and a ±0.5 MB binary.
- Desired state, password lock, HashVault pool allowlist.
- Anti-orphan Job Object for the current single-process architecture.
- Pure tested supervisor, Package A health/watchdog/backup.
- cargo-deny, parser fuzzing, CI size gate.
- Honest limits: after logon, no admin/service, Defender not yet proven.

## Recommended fix order

1. Named mutex/OS file lock + `tray --scheduled` honoring Exit.
2. `Failed` half-open after cooldown + initial watchdog grace period.
3. Real Windows testing: wizard, tray, periodic task, kill tray/engine,
   restart, sleep, Defender. Record results as they are.
4. Config/runtime ACLs, xmrig.log rotation, uninstall known-file list.
5. Sync the design with the code; delete promises not being done.
6. Only then continue Package B, then local guardian. Iroh last.

## Decisions for the owner

- Guardian stays full Package C, or local guardian first without Iroh?
- Mature dependencies may enter one at a time (windows-sys/argon2/serde)
  if size stays within the gate, or is zero dependencies non-negotiable?
- Unbuilt design promises: implement them or strike them from the design?
