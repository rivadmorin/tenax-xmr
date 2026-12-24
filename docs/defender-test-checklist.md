# Defender / SmartScreen test gate (release blocker)

Unsigned private binary: SmartScreen warning is expected, not a defect.
Goal: no Defender malware/PUA detection of tenax.exe or the archive.
No evasion tricks: no packer, obfuscator, dropper, installer script, MSR driver.

## Clean VM matrix (snapshot before each run)
- [ ] Windows 10 x64, Defender cloud protection ON, definitions updated, date recorded
- [ ] Windows 11 x64, same
- [ ] Tamper protection ON, PUA protection ON (Block)

## Per VM
- [ ] Download zip, verify SHA256SUMS before extracting
- [ ] Extract to Desktop folder; record any Defender toast/quarantine
- [ ] Full scan of extracted folder: `MpCmdRun -Scan -ScanType 3 -File <folder>`
- [ ] Run tenax.exe: record SmartScreen dialog text/screenshot
- [ ] Start mining 10 min to HashVault test wallet; record detections during run
- [ ] Stop, exit tray, confirm xmrig.exe process gone
- [ ] Autostart on/off, reboot, confirm behavior; uninstall, confirm clean
- [ ] Record: Windows build, Defender engine/definition versions, result per step

## If detected
1. Hold release. Do not rename/repack to dodge detection.
2. Submit false positive to Microsoft WDSI (software developer submission)
   with the exact zip + SHA-256, product name Tenax, unsigned private build.
3. Retest same hash after Microsoft determination; new hash = new submission.

## Release criteria
- [ ] 0 malware/PUA detections on both VMs, scan + run
- [ ] SmartScreen behavior documented in README honestly
- [ ] SHA256SUMS published with archive; XMRig pin verified in CI log
- [ ] README states: not ready to mine until this gate passes
