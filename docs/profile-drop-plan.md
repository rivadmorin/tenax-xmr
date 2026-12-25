# Profile drop plan

Owner request, Friday, 25 December 2026: create a profile on the
main computer, drop one file on a second computer, Tenax detects it
automatically, config applies, and the Iroh mesh connects without
manual pairing.

## Goal

- One profile file carries public settings only: wallet (public
  address), pool, CPU profile, mode, worker name pattern.
- Dropping the file into the Tenax folder (or opening it with
  `tenax.exe`) applies it on next start; no wizard typing.
- The same file carries a one-time, short-lived Iroh pairing
  ticket; the new device exchanges it for its own identity and
  joins the owner's mesh automatically.
- The profile file is deleted after successful import.

## Non-goals

- No seed phrase, private key, or lock password in the file, ever.
  The lock password is created on the destination computer.
- No silent install: the user still runs the installer or exe.
- No public swarm: mesh membership stays owner-paired devices only.

## Format

`tenax-profile.toml`, versioned, plain text, human-readable:

```toml
version = 1
wallet = "PUBLIC_XMR_ADDRESS"
pool = "pool.hashvault.pro:443"
pool_backup = "pool.hashvault.sh:443"
profile = "balanced"   # eco | balanced | max
mode = "idle"          # always | idle
worker = "auto"        # auto = computer name
mesh_name = "owner-mesh"
pairing_ticket = ""    # one-time, expires; empty until Iroh lands
pairing_expires = 0    # unix seconds
```

Unknown keys are rejected, same strictness as `config.toml`.
Pool stays on the HashVault allowlist; a profile cannot redirect
mining to another pool.

## Phases

### Phase 1 — profile export/import (now, no Iroh)

1. `src/profile.rs`: parse/serialize profile, strict validation,
   reuse `config` validators (wallet shape, pool allowlist).
2. Tray menu **Export profile...**: writes `tenax-profile.toml`
   beside the exe from current config, pairing fields empty.
3. Import on start: if `tenax-profile.toml` exists in the base
   folder and no `config.toml` yet, validate, write `config.toml`,
   delete the profile file, log to health log. If `config.toml`
   already exists, leave the profile untouched and warn in doctor
   (never overwrite a working config silently).
4. CLI `tenax export-profile` / `tenax import-profile <file>` for
   scripting; same code path as tray/startup.
5. Unit tests: round-trip, bad pool rejected, unknown key
   rejected, import refuses overwrite, expired ticket rejected.
6. README + architecture doc updated; CI green gate.

### Phase 2 — Iroh pairing ticket (with mesh build)

1. Main computer mints a one-time ticket (random, hashed at rest,
   expiry minutes, single use) and embeds it in the exported
   profile.
2. New device presents the ticket over the Iroh control ALPN,
   proves possession, receives its own device identity; ticket is
   burned on first use, replay fails.
3. Mesh membership list updates on all paired devices; repair
   packages still verify hash/signature before execution.
4. Profile file deleted after import, ticket included.
5. Chaos cases: expired ticket, reused ticket, profile dropped on
   already-configured machine, two devices racing one ticket.

## Security notes

- A leaked profile before Phase 2 exposes only a public wallet
  address and settings. After Phase 2 it also holds a live ticket
  until expiry or first use: treat the file like a pairing code,
  short expiry, delete after import, never commit it to git.
- Import is fail-closed: any validation error leaves config
  untouched and keeps the profile file for inspection.
- Doctor reports: profile present/imported/refused, ticket state
  (never the ticket value).

## Definition of done

- Phase 1: export on machine A, drop file on clean machine B,
  Tenax starts mining with A's settings, no wizard, profile file
  gone, CI green, Windows spot-check recorded.
- Phase 2: same flow additionally joins the mesh with no manual
  pairing, ticket replay proven rejected.

## Master / worker roles (owner, Friday, 25 December 2026)

- The computer that creates the profile is the **master**. A
  computer that receives a copy of the profile is a **worker**.
- Role is explicit in the profile (`role = "worker"` on copies;
  the master's own config carries `role = "master"`). A worker
  cannot mint profiles or pairing tickets; only the master can.
- The master gets a **worker dashboard**: one window listing every
  paired worker with online/offline, version, hashrate, profile,
  mode, desired state, last heartbeat. Data comes over the Iroh
  mesh control channel; before mesh lands, the dashboard shows
  only the master itself and says so.
- Dashboard actions stay narrow: view status, request pause/resume
  (worker still honors its own lock and desired state), request
  repair/update. No remote shell, no arbitrary commands, no wallet
  change from the dashboard.
- Workers show their master and mesh state in the status window,
  so a worker is never silently controlled: membership is visible
  and removable locally (leave mesh, lock required).
- One master per mesh in v1. Master loss = workers keep mining
  with last config; a new master requires re-pairing, by design.

## Master remote start/stop (owner, Friday, 25 December 2026)

- The master dashboard can start and stop mining on a worker, and
  restart the worker app, over the mesh control channel. Commands
  are a closed list only: `start`, `pause`, `resume`, `stop`,
  `restart-app`, `repair`, `update`. No shell, no arbitrary
  process control, no wallet/pool change, no file access.
- Every command is signed by the master identity, carries a
  nonce + expiry, and is rejected on replay or expiry. The worker
  logs every received command and its result in its health log.
- The worker's local lock still wins for local actions; remote
  stop sets desired state to stopped, remote start sets running.
  A worker in receive-only mode ignores control commands and only
  reports status.
- Stopping the app remotely never deletes files, never disables
  autostart, and never fights a later local Start. The guardian
  respects desired state exactly as with local Exit/Pause.
- Dashboard shows command state per worker: sent, acknowledged,
  applied, failed, with the worker's reported desired state after.

## Dashboard suggestions (assistant, accepted Friday, 25 December 2026)

1. Total hashrate + estimated XMR/day + HashVault payout ETA on
   the master dashboard: one number for what all machines earn.
2. Worker-lost warning: heartbeat silent past a threshold raises a
   tray notification on the master.
3. Per-worker profile at export time: laptop worker eco, desktop
   worker max, not one uniform profile for all.
4. Automatic worker name plus free label, e.g. "laptop-kamar",
   "pc-gudang", so the dashboard reads like an inventory.
5. Short dashboard history: last-24h hashrate summary per worker,
   no heavy charts.
6. Repair button on the dashboard for old/broken workers; package
   hash verification still applies, local lock can still refuse.
7. Receive-only worker mode: status reporting only, master control
   commands ignored.
8. Export worker list from the dashboard to a file for machine
   inventory records.

## More suggestions (assistant, accepted Friday, 25 December 2026)

1. Per-worker mining schedule from the master (office worker nights
   only, home worker always); local override still wins.
2. Per-worker temperature/battery limits reported on the dashboard,
   automatic pause past the limit.
3. Staged updates: master updates one worker first, the rest only
   after it proves healthy; one bad version cannot drop all machines.
4. Standby master: one worker designated deputy shows a read-only
   dashboard if the master is gone for long.
5. Master audit log: every remote command recorded with who, when,
   which worker, and result.
6. Temporary guest profile: expires by itself after X days, for
   borrowed computers.
7. Duplicate worker detection: same name/identity twice warns on
   the dashboard.
8. Daily master tray summary: total hashrate, workers online,
   estimated XMR for the day, once a day.

## Maturity checklist (assistant, accepted Friday, 25 December 2026)

1. Mesh chaos tests: master dies, worker loses network, expired
   ticket, two workers race one ticket. All fail safe; local
   mining never dies with the mesh.
2. Control message size cap + protocol version: old workers reject
   new commands clearly instead of crashing.
3. Identity rotation: master/worker keys rotate periodically; a
   lost device is revoked from the mesh immediately.
4. Dashboard useful before mesh: master shows itself plus last
   known workers labeled stale.
5. Visual import confirmation on the destination computer:
   "Profile from master X, wallet ...abc, accept?" One click,
   never silent.
6. Profile checksum: a damaged/truncated profile file is rejected
   before import.
7. Mesh bandwidth saving: rare heartbeat, compact status, repair
   transfers only while idle.
8. Operator documentation: one page for adding a worker, revoking
   a worker, replacing the master, recovering from master loss.

With this chapter the plan is mature. Remaining owner decision:
build Phase 1 profile now, or real Windows test first.

## Perfection pass (assistant, accepted Friday, 25 December 2026)

1. Master key loss: written recovery procedure, workers never
   locked forever, new master re-pairs with physical proof.
2. Worker count limit and full-mesh behavior, dashboard never
   degrades silently.
3. Clock skew: ticket expiry and command nonce tolerate wrong
   computer clocks.
4. Old profile versions: new master exports, old worker imports,
   clear rejection or migration, never half-applied.
5. Dashboard privacy: computer names and worker labels limited in
   what reaches Iroh relays.
6. Worker on office/campus network: strict proxy/firewall, mesh
   failure reason clear on dashboard, local mining keeps running.
7. Dashboard load test: 50 fake workers, dashboard stays light,
   master memory does not leak.
8. UI language stays English per repo rule; worker labels free in
   any language.

## Network resilience and future-proofing (owner, Friday, 25 December 2026)

- Local mining never depends on the mesh: every network failure
  degrades to standalone mining with last config, never a crash,
  never a stop.
- Reconnect with bounded exponential backoff + jitter; no reconnect
  storms when the master or relay returns.
- Relay fallback chain: direct hole-punch, public Iroh relay,
  optional self-hosted relay; dashboard shows which path is live.
- Every control message: versioned, size-capped, schema-validated,
  unknown fields ignored, unknown commands rejected with reason.
  A future master cannot crash an old worker, and vice versa.
- Idempotent commands: duplicate delivery applies once; desired
  state is the source of truth, commands only move it.
- Circuit breaker per subsystem (mesh, repair transfer, dashboard
  refresh): repeated failures open the breaker, half-open probe
  later, mining unaffected.
- Fuzz the control-message parser in CI like the config parser;
  property: no input panics or hangs the worker.
- Deterministic simulation tests: packet loss, delay, reorder,
  duplicate, partition, master restart mid-command.
- Soak test: mesh connected 7 days, memory/handle counts flat,
  heartbeat cost measured and budgeted.
- Dependency pinning: exact Iroh crate versions, cargo-deny gate,
  upgrade only with changelog review + chaos suite green.
- Graceful degradation matrix documented per failure: relay down,
  master down, DNS down, captive portal, IPv6-only, clock skew.

## Error handling (owner, Friday, 25 December 2026)

- Error taxonomy shared master/worker: `profile_invalid`,
  `ticket_expired`, `ticket_reused`, `mesh_unreachable`,
  `command_rejected`, `command_expired`, `version_mismatch`,
  `repair_hash_mismatch`, `worker_receive_only`. Every error has
  a stable code, a plain-English message, and a next action.
- Fail closed on identity and repair; fail open on mining: a mesh
  or dashboard error never stops local mining.
- No panic path in network code: parser, transport, and command
  handlers return Result; panic hook logs and the supervisor
  restarts the mesh task, not the miner.
- Bounded everything: message size, queue length, retry count,
  reconnect rate, log size. Overflow drops oldest status, never
  commands, and says so in the health log.
- Every remote command result is acknowledged with applied state
  or error code; master dashboard shows it, nothing fails silently.
- Health log records network errors with code + peer label, never
  ticket values, keys, or wallet beyond the public address.
- Doctor gains mesh checks: identity present, master reachable,
  last heartbeat age, last command result, breaker state.
- Error-path unit tests per taxonomy code plus fuzz corpus seeds
  for malformed control messages.

## UI framework decision (owner, Friday, 25 December 2026)

- Dashboard and future rich UI use **egui** (mature, immediate
  mode), OLED black + white monochrome theme matching the wireframe
  and mockup. Owner accepted the size cost after comparison with
  iced/Slint/native.
- Tray, wizard, status, and lock prompt stay native Win32: the
  always-running surface stays light and persistent; egui loads
  only when the dashboard opens.
- Expected cost: binary grows from ~0.5 MB toward egui example
  scale (~11 MB unoptimized; measure real Tenax build), GPU
  rendering, ~170 crates through cargo-deny gate.
- Gates before merge: size measured in CI, Defender re-test,
  dashboard opens/closes without leaking, mining unaffected while
  dashboard is open, DPI 125-150% checked.
- Fallback if gates fail: native dashboard, same wireframe.

## Auto profile (owner, Friday, 25 December 2026)

- New profile choice **Auto** beside Eco/Balanced/Max, in wizard,
  export profile, and dashboard per worker.
- Auto decides thread count from measured hardware: physical
  cores, L3 cache per thread (~2 MB RandomX), free RAM for the
  dataset, laptop vs desktop, battery state.
- Auto also follows activity: user active = Eco level, idle =
  Balanced, away/locked = Max within the hardware ceiling.
  Thread changes go through the XMRig API live, no restart;
  unconfirmed change falls back to restart.
- Thermal guard: sustained high temperature steps Auto down one
  level; recovery steps back up slowly, never oscillates fast.
- Dashboard shows Auto's current effective level per worker, so
  the choice is never a black box. Manual profiles unchanged.
