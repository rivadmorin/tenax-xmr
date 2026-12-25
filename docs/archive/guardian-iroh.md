# Tenax Guardian + Iroh Network — Complete Design

Status: design, not yet implemented. Date: Friday, December 25, 2026.
Inspiration: DashBeam (AGPL-3.0, its code is not copied) on top of Iroh.
Previously locked decisions still apply: Windows only, tray mandatory,
HashVault pool only, no OV certificate, light and fast, password lock,
persistence after login, Defender must not false-alarm.

## 1. Goals and non-goals

Goals:

1. The user's own Tenax instances connect to each other without a central server.
2. A computer whose Tenax is broken/deleted is rescued automatically by
   another healthy computer.
3. Updates and repairs spread between the user's own devices, verified.
4. Cross-device status is visible: online, version, mining/pause, hashrate.

Non-goals:

1. Not a public swarm. Only the user's paired devices.
2. Not remote control. A peer cannot run any command.
3. Not secret synchronization. Wallet, lock password, seed, and private key
   never enter the network.
4. Not a backup replacement. A guardian that was also deleted cannot
   rescue itself; that is manual installer territory.
5. Not distributed mining. Each computer still mines on its own to
   HashVault with its own wallet.

## 2. The rescue paradox and its answer

A deleted app means there is no agent to receive and run a repair. Automatic
rescue therefore needs a guard that survives Tenax damage:

- `tenax-guardian.exe`: a small separate binary with one job: make sure
  Tenax exists, is intact, and runs according to the desired state.
- The guardian is installed once during first setup, in a different folder
  from Tenax, with its own Scheduled Task.
- The guardian does not mine and has no UI beyond notifications and logs.
- The guardian is the only component allowed to reinstall Tenax, and only
  packages that pass signature + hash verification (chapter 7).

Three layers of defense, ordered by how often they do the work:

1. Tenax healthy: updates/repairs through Tenax's own network.
2. Tenax broken/missing, guardian alive: the guardian requests a package
   from a peer, verifies it, reinstalls, and launches it.
3. Guardian also missing: the user installs manually from the release zip.
   There is no honest automatic path at this layer.

## 3. Components

```text
Computer A (healthy)                   Computer B (broken)
+------------------+                   +------------------+
| tenax.exe        |                   | tenax-guardian   |
|  tray, mining    |                   |  check, request, |
|  mesh node       |<--- Iroh QUIC --->|  verify,         |
| tenax-guardian   |    encrypted      |  reinstall       |
|  health check    |                   | tenax.exe (new)  |
+------------------+                   +------------------+
        ^                                       ^
        | Iroh relay only if the direct path fails (ciphertext only)
```

### 3.1 tenax.exe (existing + mesh)

- All current functions stay: wizard, tray, status, lock, persistence.
- Optional `mesh` addition: Iroh node, pairing, presence, seeding repair
  packages, receiving verified updates.
- Mesh is off by default until the user turns it on and pairs the first
  device. Mining does not depend on mesh.

### 3.2 tenax-guardian.exe (new)

- Rust std + Iroh only. No tray, no wizard, no mining.
- Runs as a user Scheduled Task (not a service, no admin),
  trigger logon + every 30 minutes, restart-on-failure.
- Check cycle: Tenax files exist, hashes match the local manifest, the
  process runs if the desired state is Running, the version is not far
  behind peers.
- If healthy: stay quiet and exit. The guardian does not stay in memory.
- If broken: enter repair mode (chapter 8), then exit.
- Append-only `guardian.log`, rotating at max 1 MB, readable by the user.
- Guardian uninstall: an explicit command from Tenax (lock password
  required) or manually deleting the task + folder. The user can always
  turn it off.

### 3.3 Repair package (repair bundle)

One Iroh blob containing the same zip as the official release:

```text
tenax-windows-x64.zip
  tenax.exe
  engine/xmrig.exe
  config.example.toml
  README.md
  SHA256SUMS
  manifest.toml        <- new
  manifest.toml.sig    <- new
```

`manifest.toml`: version, date, BLAKE3 + SHA-256 hash of each file,
minimum guardian version, short release notes.
`manifest.toml.sig`: Ed25519 signature from the owner's release key.

## 4. Identity and trust

Three different keys, never mixed:

1. **Device key** (Ed25519, created by Iroh): each computer's endpoint
   identity. The private key is stored in the Tenax data folder, user ACL
   only. This is a network identity, not a person's identity.
2. **Pairing key**: the list of trusted endpoint ids, stored locally in
   `peers.toml`. Entries join the list only through pairing in chapter 5.
3. **Release key** (Ed25519, offline): signs package manifests.
   The public key is embedded in the guardian and Tenax. The private key
   never exists on a mining computer and never enters the network.

Golden rule: a peer is an untrusted courier. Trust comes from the release
key signature + manifest hashes, not from who sent it. A malicious peer can
at most send a package that fails verification.

## 5. Device pairing

Pairing once per device pair, following the DashBeam pattern:

1. On computer A: the tray menu "Add device" shows a pairing code
   (endpoint id + a 6-digit verification code derived from both public keys).
2. On computer B: enter the code; both screens show the same verification
   code. The user confirms they match and presses Approve on both.
3. Each side stores the other's endpoint id + the user-chosen device name
   + pairing date in `peers.toml`.
4. A persistent control channel (ALPN `tenax/control/1`) maintains presence:
   online/offline, version, mining status, compact hashrate.
5. Revoking pairing: delete it from the list on one side; the other side
   sees the device disappear and stops accepting anything from it.

Limit: max 16 paired devices. Without pairing, the node accepts no control
connections and serves no blobs at all.

LAN discovery (mDNS) only eases initial pairing on the same network, is off
by default, and never auto-pairs.

## 6. Iroh network

### 6.1 Transport

- Iroh Endpoint, QUIC + TLS 1.3, dial by public key.
- Public Iroh relays as NAT fallback; a relay only sees ciphertext.
  Self-hosted relay is an option later if needed.
- Address discovery: Iroh's built-in pkarr/DNS; records are signed by the
  device key, and the lookup service is trusted for availability, not integrity.
- Roaming: connections are bound to the key, so switching Wi-Fi does not
  drop the session.

### 6.2 Protocols (ALPN)

| ALPN | Contents | Who |
| --- | --- | --- |
| `iroh-blobs` | Repair package, BLAKE3 blob verified per chunk, resume | Tenax + guardian |
| `tenax/control/1` | Presence, status, update invitation, repair request | Tenax + guardian |
| `tenax/gossip/1` (later) | New-version announcement to all peers | Tenax only |

Gossip is deferred: with <=16 devices, direct control is enough.
Add `iroh-gossip` only if the device count balloons.

### 6.3 Control messages

Small length-framed binary format, version in the first byte.
Allowed messages, a closed list:

- `hello { version, name, status, hashrate }`
- `update-available { version, manifest_hash }`
- `repair-request { versi_diminta_minimum }`
- `repair-offer { version, ticket_blob }`
- `pair-request`, `pair-accept`, `pair-revoke`
- `ping` / `pong`

There is no command message, no shell, no free-form file path.
Unknown messages are dropped and logged. Rate limit per peer: 60 control
messages per minute, 1 active package transfer per peer.

### 6.4 What is never sent

Wallet, lock password/hash, the whole config.toml, seed, private key,
user folder contents, screenshots, keystrokes. The only status sent is
what the status window shows: mining/pause, hashrate, profile, version.

## 7. Package verification (security gate)

The guardian/Tenax installs a package only if everything passes, in order:

1. Blob download complete, BLAKE3 hash matches the ticket.
2. `manifest.toml.sig` valid against the embedded release public key.
3. Manifest version newer than installed, or exactly the same for repairing
   damaged files. Downgrades are rejected unless the user forces manually.
4. SHA-256 hash of every file in the zip matches the manifest.
5. Zip contents are only allowed paths: `tenax.exe`, `engine/xmrig.exe`,
   `config.example.toml`, `README.md`, `SHA256SUMS`, `manifest.*`.
   Absolute paths, `..`, symlinks, other files: reject the whole package.
6. Total size under a sane limit (e.g. 32 MB).

Fail any one: the package is discarded, a log is written, the user is
notified, and nothing executes. There is no "trusted peer" exception.

Release key lost/leaked: a new release with a new key can only enter via
manual install. That is intentional.

## 8. Automatic repair flow

```text
Guardian wakes (logon / every 30 minutes)
  |
  v
Tenax present + hashes match + process matches desired state?
  |-- yes --> log healthy, exit
  |
  no
  v
Request repair-offer from online paired peers (max 3, rotating)
  |
  v
Download blob (resume if interrupted) --> verify chapter 7
  |-- fail --> log + notification, try next peer, max 3 rounds
  |
  pass
  v
Back up the old Tenax folder (tenax.bak-<date>, keep 1)
Install new files, config.toml + peers.toml + state NOT overwritten
Launch Tenax, wait for the status heartbeat file for 60 seconds
  |-- healthy --> delete the backup after 7 days, log, exit
  |
  fail
  v
Roll back from the backup, log + notification, stop trying
until the next scheduled check (backoff, not a hot loop)
```

Additional rules:

- Repair does not run when the laptop battery is below 20% or the user is
  presenting/fullscreen; it is deferred.
- One automatic repair per computer per day; more than that needs a user
  click. This prevents a break-repair-break loop.
- Paused/Stopped desired state is respected: the guardian repairs files,
  it does not start mining the user turned off.
- The lock password still applies after repair; config does not change.

## 9. Spreading updates

1. The owner releases a new version: the zip + signed manifest is installed
   manually on one computer (or downloaded from the GitHub release).
2. That computer announces `update-available` to paired peers.
3. Peers download the blob from whichever computer has it (multi-peer,
   verified chunks), verify per chapter 7, and install when Tenax pauses
   or at the next restart. It never forces a running mining session to
   restart unless the user approves.
4. The guardian is updated only through a healthy Tenax + lock password,
   never directly by a peer. The guard is not replaced by a stranger.

## 10. Size, performance, Defender

- Iroh + tokio + iroh-blobs adds several MB and async dependencies.
  Rough estimate: `tenax.exe` grows from 0.5 MB to 4-8 MB; guardian 3-6 MB.
  Exact numbers only come from a real build, and the CI size gate is
  adjusted deliberately, not silently.
- Mesh idle: a persistent control connection + frugal keepalive. Target
  idle CPU near zero, extra RAM in the tens of MB. Measured before release.
- The mesh feature sits behind the Cargo feature `mesh`; a build without
  mesh stays as small as today for computers that need no network.
- Defender: miner + P2P + auto-reinstall is a watched pattern.
  Mitigations stay: no packer/obfuscator, complete metadata, pinned
  official XMRig, never touching Defender settings, a transparent guardian
  that is easy to uninstall, open logs.
- Clean Windows 10/11 VM testing must be repeated for the mesh + guardian
  build before any claim about false alarms.

## 11. New dependencies required

All need the owner's explicit install permission before entering Cargo.toml:

- `iroh` (transport, endpoint, relay, discovery)
- `iroh-blobs` (BLAKE3 blob, resume, ticket)
- `tokio` (async runtime, minimal features)
- `ed25519-dalek` or Iroh's built-in verification for manifest signatures
- `serde` + a small binary format for control messages (or a manual parser
  like today, decided at prototype time)

Iroh/iroh-blobs licenses are MIT/Apache-2.0, compatible with deny.toml.
DashBeam's AGPL-3.0 code is not copied; only its idea.

## 12. Implementation stages

1. **Manifest + signature**: manifest format, offline signing tool,
   verification in Tenax. No network yet.
2. **Local guardian**: health checks, backup, rollback, install from a
   verified local zip. No Iroh yet.
3. **Pairing + presence**: Iroh node in Tenax, code pairing, cross-device
   status in the status window.
4. **Repair via peer**: package blob, repair-request/offer, the guardian
   downloads and installs.
5. **Spreading updates**: version announcement, multi-peer download,
   scheduled install.
6. **Hardening**: rate limits, control-message fuzzing, Defender VM tests,
   NAT/relay tests, roaming tests, uninstall documentation.

Every stage: green CI, size reported, real Windows testing before moving
on. Ponytail ultra stays the priority; a stage stops if the previous stage
has not proven it works.

## 13. Decisions still with the owner

1. Mesh off by default until the first pairing (my proposal: yes).
2. Public Iroh relays first, self-hosted relay later (my proposal: yes).
3. Guardian checks every 30 minutes + logon (my proposal: yes).
4. New size limit only after the first mesh build is measured.
5. Where the release key is stored (offline, not on a mining computer).

## 14. Additional suggestions (approved by the owner, Friday, December 25, 2026)

1. **Heartbeat file**: Tenax writes a status file every minute (time,
   version, mining status, hashrate). The guardian distinguishes "files
   present but process stuck" from healthy. A heartbeat older than 5 minutes
   while the desired state is Running = unhealthy.
2. **LAN repair first**: peers on the same local network are prioritized
   as package sources, internet peers are the fallback. Fast, saves quota.
3. **Bandwidth limit + quiet hours**: package downloads are rate-limited
   at a configurable speed, pause during fullscreen/presentation apps,
   and resume automatically afterwards (blob resume).
4. **Offline recovery code**: one recovery code printed/stored by the owner
   outside the computer for re-pairing if every device is replaced. The code
   only opens new pairing; it does not open the wallet or lock password.
5. **Peer health score**: peers that repeatedly fail or send packages that
   do not pass verification are deprioritized as repair sources and logged,
   never permanently blocked without a user decision.
6. **Encrypted local config backup**: the guardian backs up
   config.toml + peers.toml + state encrypted with the device's local key;
   the lock password remains only a hash. Restore without refilling the
   wizard. The backup is never sent to a peer.
7. **Device key rotation**: the endpoint identity can be replaced
   periodically or when suspected leaked; old pairing is revoked, new
   pairing requires the verification code again.
8. **Receive-only mode**: a weak device can choose not to serve packages
   to peers, only to receive repairs/updates.
9. **Single-door notifications**: repair success/failure gets one compact
   notification; full detail lives in guardian.log.
10. **Scheduled chaos test**: once a month, only with the owner's
    permission, simulate damaged Tenax files on one computer to prove the
    guardian + peer really rescue it. Test results are recorded; a failed
    test means the feature may not yet be claimed to work.

## 15. Persistence hardening related to the guardian

Approved by the owner on Friday, December 25, 2026, to be recorded in the
design first; not yet implemented. Details and work order are in
`DESIGN.md`, section "Rencana penguatan persistensi".

Core package before the guardian: 5-minute periodic trigger, heartbeat +
watchdog, backup of the last valid config/state, crash-loop backoff, and a
compact health log. The guardian stage adds a signed offline repair cache,
A/B rollback, path self-heal, session triggers, and tested thermal/battery
guards.

Every mechanism respects the desired state: Pause stays paused, a
legitimate Exit stays stopped, autostart off and uninstall are never fought.

## 16. Guardian resilience

Approved by the owner on Friday, December 25, 2026, to be recorded in the
design first; not yet implemented. Details are in `DESIGN.md`, section
"Desain tahan banting".

The guardian is one of three separate processes (tray/UI, mining
supervisor, guardian) with mutual watchdog, leases, and generation numbers
against split-brain. Repair/update runs as a journaled transaction with
staging, verification, heartbeat testing, commit, or rollback.
State A/B + checksum + fsync and a registry mirror keep the desired state
valid after a crash/power loss. Every recovery respects Pause, legitimate
Exit, autostart off, and uninstall.
