#!/usr/bin/env python3
"""Tenax UI wireframe PNG: aligned grid, labeled fields, all surfaces."""
from PIL import Image, ImageDraw, ImageFont

W, H = 1680, 2040
BG, FG, MUT, LINE = (0, 0, 0), (255, 255, 255), (175, 175, 175), (100, 100, 100)
F = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
FB = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
t34, t21, t17, t15 = (ImageFont.truetype(FB, 34), ImageFont.truetype(FB, 21),
                      ImageFont.truetype(F, 17), ImageFont.truetype(F, 15))
img = Image.new("RGB", (W, H), BG)
d = ImageDraw.Draw(img)


def win(x, y, w, h, title, note):
    d.rounded_rectangle([x, y, x + w, y + h], 12, outline=LINE, width=2)
    d.line([x, y + 46, x + w, y + 46], fill=LINE)
    d.text((x + 18, y + 11), title, font=t21, fill=FG)
    d.text((x + w - d.textlength(note, font=t15) - 18, y + 14), note, font=t15, fill=MUT)
    return x + 18, y + 64, w - 36


def field(x, y, w, label, value):
    d.text((x, y), label, font=t15, fill=MUT)
    d.rounded_rectangle([x, y + 22, x + w, y + 58], 7, outline=LINE)
    d.text((x + 12, y + 30), value, font=t17, fill=FG)
    return y + 72


def row(x, y, label, value):
    d.text((x, y), label, font=t15, fill=MUT)
    d.text((x + 190, y), value, font=t17, fill=FG)
    return y + 30


def radios(x, y, label, options, chosen):
    d.text((x, y), label, font=t15, fill=MUT)
    cx = x + 190
    for opt in options:
        d.ellipse([cx, y + 3, cx + 16, y + 19], outline=LINE)
        if opt == chosen:
            d.ellipse([cx + 4, y + 7, cx + 12, y + 15], fill=FG)
        d.text((cx + 24, y), opt, font=t17, fill=FG)
        cx += 24 + d.textlength(opt, font=t17) + 26
    return y + 36


def check(x, y, label, on=True):
    d.rectangle([x, y + 2, x + 18, y + 20], outline=LINE)
    if on:
        d.line([x + 3, y + 11, x + 8, y + 17], fill=FG, width=2)
        d.line([x + 8, y + 17, x + 16, y + 4], fill=FG, width=2)
    d.text((x + 28, y), label, font=t17, fill=FG)
    return y + 36


def btn(x, y, label, primary=False):
    w = d.textlength(label, font=t15) + 28
    d.rounded_rectangle([x, y, x + w, y + 36], 8, outline=FG if primary else LINE,
                        width=2 if primary else 1)
    d.text((x + 14, y + 8), label, font=t15, fill=FG if primary else MUT)
    return x + w + 12


def note(x, y, text):
    d.text((x, y), text, font=t15, fill=MUT)
    return y + 26


d.text((40, 32), "Tenax — UI wireframe", font=t34, fill=FG)
d.text((40, 82), "All surfaces, aligned. Mockup, not a screenshot. "
       "1-3 + 6 exist in code; 4, 5, 7 planned.", font=t15, fill=MUT)

# 1 Setup
x, y, w = win(40, 124, 520, 520, "1 · Tenax Setup", "first run")
y = field(x, y, w, "Wallet — public address only", "4...")
y = field(x, y, w, "Pool — HashVault allowlist", "pool.hashvault.pro:443")
y = radios(x, y, "Profile", ["Eco", "Balanced", "Max"], "Balanced")
y = radios(x, y, "Mode", ["Always", "When idle"], "When idle")
y = check(x, y, "Autostart after login")
y = field(x, y, w, "Lock password — minimum 6", "******")
y = note(x, y, "Validation error appears here, plain English.")
btn(x, y + 6, "Start mining", True); btn(x + 180, y + 6, "Cancel")

# 2 Status
x, y, w = win(590, 124, 520, 520, "2 · Tenax Status", "tray left-click")
d.text((x, y), "Mining", font=t21, fill=FG)
d.text((x + 300, y), "2.41 kH/s", font=t21, fill=FG); y += 44
for label, value in [("Profile / Mode", "Balanced / When idle"),
                     ("Pool", "pool.hashvault.pro:443"),
                     ("Uptime / Shares", "03:12:44 / 128 accepted, 1 rejected"),
                     ("Worker / Role", "laptop-kamar / worker"),
                     ("Master / Mesh", "pc-utama / connected"),
                     ("Desired / Autostart", "running / on"),
                     ("Last error", "none")]:
    y = row(x, y, label, value)
y += 8
bx = btn(x, y, "Pause", True); btn(bx, y, "Copy PowerShell installer")
btn(x, y + 50, "Close to tray")

# 3 Tray menu
x, y, w = win(1140, 124, 500, 520, "3 · Tray menu", "right-click")
items = [("Mining 2.41 kH/s", "label"), ("Status...", ""),
         ("Start", "grayed while mining"), ("Pause", "lock"),
         ("Resume", "grayed while mining"),
         ("Autostart after login", "checked, lock to turn off"),
         ("Copy PowerShell installer", "one click"),
         ("Export profile...", "master only"),
         ("Worker dashboard...", "master only"),
         ("Exit", "lock password")]
for label, hint in items:
    d.text((x, y), label, font=t17, fill=FG)
    if hint:
        d.text((x + w - d.textlength(hint, font=t15), y + 2), hint, font=t15, fill=MUT)
    y += 38
    if label in ("Status...", "Worker dashboard..."):
        d.line([x, y - 8, x + w, y - 8], fill=LINE)

# 4 Export
x, y, w = win(40, 674, 520, 430, "4 · Export profile", "master only")
y = field(x, y, w, "Worker label", "laptop-kamar")
y = radios(x, y, "Profile", ["Eco", "Balanced", "Max"], "Eco")
y = radios(x, y, "Mode", ["Always", "When idle"], "When idle")
y = check(x, y, "Include one-time pairing ticket")
y = note(x, y, "Ticket expires in 15 minutes, single use.")
y = note(x, y, "Saves tenax-profile.toml with checksum.")
y = note(x, y, "No password, seed, or private key in the file.")
btn(x, y + 6, "Export", True); btn(x + 140, y + 6, "Cancel")

# 5 Import
x, y, w = win(590, 674, 520, 430, "5 · Import profile", "file dropped")
d.text((x, y), "Profile from master pc-utama", font=t21, fill=FG); y += 44
for label, value in [("Wallet", "4...abc"), ("Pool", "HashVault"),
                     ("Profile / Mode", "Eco / When idle"),
                     ("Mesh / Ticket", "owner-mesh / valid 12 min"),
                     ("Checksum", "verified")]:
    y = row(x, y, label, value)
y = note(x, y + 4, "Existing config is never overwritten.")
y = note(x, y, "Profile file deletes itself after import.")
btn(x, y + 6, "Accept", True); btn(x + 140, y + 6, "Reject")

# 6 Lock
x, y, w = win(1140, 674, 500, 430, "6 · Lock prompt", "pause / exit / off")
y = field(x, y, w, "Lock password", "******")
y = note(x, y, "Wrong password: action denied,")
y = note(x, y, "message shown, nothing changes.")
y = note(x, y, "Cancel fails closed.")
btn(x, y + 6, "Unlock", True); btn(x + 150, y + 6, "Cancel")

# 7 Dashboard
x, y, w = win(40, 1134, 1600, 560, "7 · Worker dashboard — master",
              "Total 7.83 kH/s · est 0.0041 XMR/day · payout ETA 6 days")
cols = [("Worker", 0), ("Status", 330), ("Hashrate", 580), ("Profile", 780),
        ("Mode", 950), ("Heartbeat", 1110), ("Version", 1280), ("Actions", 1420)]
for name, dx in cols:
    d.text((x + dx, y), name, font=t21, fill=FG)
y += 36; d.line([x, y, x + w, y], fill=LINE); y += 16
rows = [("● laptop-kamar", "Mining", "2.41 kH/s", "Balanced", "Idle", "12s", "0.1.0"),
        ("● pc-gudang", "Mining", "5.42 kH/s", "Max", "Always", "9s", "0.1.0"),
        ("○ pc-kantor", "Offline", "—", "Eco", "Idle", "2h", "0.1.0"),
        ("● pc-tamu", "Paused remote", "0 H/s", "Eco", "Idle", "20s", "0.1.0"),
        ("● laptop-2", "Receive-only", "1.10 kH/s", "Eco", "Idle", "15s", "0.0.9")]
for r in rows:
    for (name, dx), val in zip(cols[:-1], r):
        d.text((x + dx, y), val, font=t17, fill=FG if val.startswith("●") else MUT)
    bx = btn(x + 1420, y - 6, "Pause"); btn(bx, y - 6, "Stop")
    y += 52
y = note(x, y + 4, "Last command: pc-gudang resume → applied · pc-kantor repair → mesh_unreachable")
y = note(x, y, "Warnings: pc-kantor heartbeat silent 2h · laptop-2 old version, staged update ready")
y = note(x, y, "24h hashrate summary per worker · audit log of every remote command")
bx = btn(x, y + 8, "Export profile...", True)
bx = btn(bx, y + 8, "Export worker list"); btn(bx, y + 8, "Daily summary")

# 8 States
x, y, w = win(40, 1724, 1600, 276, "8 · States and errors — nothing fails silently", "")
for text in [
    "States: Mining · Paused · Stopped · Failed (half-open retry 30 min) · Offline · Receive-only · Stale pre-mesh",
    "Errors, code + next action: profile_invalid · ticket_expired · ticket_reused · mesh_unreachable",
    "command_rejected · command_expired · version_mismatch · repair_hash_mismatch · worker_receive_only",
    "Tray icon color per state · tooltip state + hashrate + profile + pool",
    "English UI · worker labels any language · DPI 125–150% · black/white monochrome, low distraction",
]:
    y = note(x, y, text) + 8

img.save("assets/tenax-wireframe.png")
print("saved", img.size)
