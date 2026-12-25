# Untangle + prune-tests audit — 25 December 2026

Lens: `untangle-codebase` + `prune-tests` (caldoai/skills, MIT),
under ponytail ultra. Audit only; no refactor in this pass.
Question per piece: should these change together?

## Verdict

Core is already untangled: pure modules (`lock`, `state`, `config`,
`health`, `engine`) depend downward only, `main` routes, zero runtime
dependencies. The tangle is concentrated in two files and one
string-based checker. No big-bang refactor justified.

## Hidden links (must change together, code hides it)

- File names `config.toml`, `tenax.state`, `tenax.heartbeat`,
  `tenax.lock`, `logs/health.log` are string literals repeated in
  `main`, `tray_glue`, `doctor`, `doctor_security`, `release`,
  `health`, `state`. Rename one place, others silently break.
  Fix: one `paths` module owning every file name.
- `doctor_security` (297 lines) re-checks config/runtime by substring
  matching text other modules produce. Change a wording in `engine`
  or `config`, doctor gives false Ok/Warn. Fix: doctor calls the same
  typed validators (`config::validate_pools`, fingerprint, lock
  format) instead of matching strings; delete substring checks.
- Scheduled-task XML in `release.rs` hardcodes `tray --scheduled`;
  `main.rs` parses `--scheduled`. Change the flag, task breaks
  silently. Fix: shared constant for the argument.
- `install.ps1` knows install folder, pool hostnames, config key
  `pool` shape. Change config format, installer pool-switch breaks.
  Acceptable across repo boundary; keep installer tolerant.

## Needless links (tied, change for different reasons)

- `tray_glue.rs` (1,067 lines) imports 10 modules: UI events,
  supervisor driving, autostart heal, backup, heartbeat, watchdog,
  lock prompts. Any policy change lands here. Fix when guardian
  lands: split `app` (policy/state) from `tray_glue` (Win32 glue).
- `window.rs` (1,011 lines) mixes wizard form, password prompt,
  status window, DPI/layout, modal guard. Fix when UI grows: split
  per dialog, shared controls stay.
- `platform.rs` depends on `runner::{State, EngineStatus}` for menu
  state; stable menu code tied to volatile supervisor types. Fix:
  move `State`/`EngineStatus` to a small `types` or `state` home.
- `window` depends on `runner` only for hashrate/uptime formatting.
  Move formatters to `health` or `types`, drop the link.

## Surplus

- `doctor.rs` + `doctor_security.rs`: two report modules, second
  mostly substring theater. After typed-validator fix, merge into one.
- 32 `let _ =` swallowed results. Most are best-effort logging,
  legitimate; the ones swallowing autostart delete and state-save
  errors are special cases hiding real failure. Log those.
- Comment volume ~19% of src lines, much restating implementation.
  Owner ordered inline documentation; keep, trim only restatements
  when touching a file anyway.

## Special cases worth naming

- Corrupt config/state scheduled-launch path in `main.rs`: three
  branches for one situation. Follows from fail-closed design; keep,
  it is the requirement, not an accident.
- Registry autostart fallback beside Scheduled Task: two mechanisms
  for one job. Keep until task XML is proven on real Windows, then
  consider deleting fallback.
- `winutil.rs` 11 lines: one `wide()` helper. Fine, not surplus;
  it killed a real duplication.

## Prune-tests verdict (43 tests)

Keep almost all: tests anchor behavior (supervisor transitions,
strict state, lock verify, pool allowlist, watchdog samples,
error-path no-panic, log rotation). Candidates:

- `doctor_security` tests asserting exact wording/levels of substring
  checks: tied to implementation, break on rewording without
  behavior change. Rewrite against typed validators, or delete with
  the substring checks above.
- `engine` test asserting JSON contains `"pause-on-active": 300`:
  guards behavior (idle pause) but through serialization text.
  Acceptable until a typed config exists; keep.
- No test mocks the unit under test, none asserts removed code,
  none duplicates another's behavior. Fuzz corpus covers parsers
  beyond unit tests; keep both.

## Fix order (small verified commits, ponytail)

1. `paths` module for file names + `--scheduled` constant.
2. Doctor typed validators, delete substring checks, merge doctors.
3. Move `State`/`EngineStatus`/formatters out of `runner`.
4. Log swallowed autostart/state errors.
5. Split `tray_glue`/`window` only when guardian/UI work touches them.
