# Haydn SK — Skyward recovery for Redmi K40 Pro / Mi 11i (haydn)

[简体中文](README.md) | English

<p align="center">
  <img src="docs/showcase.png" alt="Haydn SK UI preview: boot animation, PIN, password, pattern, home" width="100%">
</p>

A Skyward SK recovery project for **haydn (Redmi K40 Pro / Mi 11i, M2012K11C)**, focused on:

- K40 Pro uses **Virtual A/B** and has no standalone `recovery` partition, so recovery can only boot from `boot_a/boot_b` (the boot image carries the recovery ramdisk).
- Decrypting **FBE + metadata encryption + lock-screen credentials** on official and modified ROMs.
- Automatically retaining and reflashing SK after flashing a ROM (`retain_sk`).
- Unified flashing: checks the device codename `haydn` only, without rejecting images based on OS version, base firmware, or hashes.
- Generic **K40 Pro boot injection tool**: inject SK into any 192 MiB boot v3 image without waiting for a device-specific build.
- Integrated momo54181's **Linux 6.18 haydn kernel** (R14).

## Versions

| Version | Kernel | Status | Notes |
|---|---|---|---|
| R13 | 5.4.302 (HoshinoNeko) | Verified on device (5.4 series; generally compatible with common systems, including HyperOS 4) | FBE auto-decryption without credentials on OS1.0.15 verified; retains SK after ROM flashing; Rust SKD5 helper and plaintext `/data` fallback |
| R14 | 6.18.65-android17 (momo54181) | SK verified on device; 6.18 has only been verified flashing on HyperOS 4 so far | SK UI, touch, display, ADSP/battery, KeyMint, and FBE decryption all verified; 6.18 currently only boots after flashing on HyperOS 4, other systems are untested, and it is not recommended as a daily boot on non-HyperOS 4 systems |
| Official-Boot | Official `OS1.0.15.0.UKKCNXM` boot (5.4.274) | Verified on device (5.4 series; generally compatible with common systems, including HyperOS 4) | Keeps the official 5.4.274 kernel and boot header; built with the full SK ramdisk and official 5.4.274 matching modules; touch, display, battery, KeyMint, and FBE decryption all verified |

### Root notes

- **R13 and R14 include root** and can be used directly with **ReSukiSU Manager** (for example, `ReSukiSU v4.2.0-rc1 arm64-v8a`).
- **OfficialBoot does not include a working root**; choose OfficialBoot if you want to repair or integrate root yourself.

### Note if decryption fails after the first flash

If the phone enters SK directly before completing the system boot wizard, you may be able to enter SK but unable to decrypt. **This does not mean the image is incompatible.** Let the phone complete one normal boot into the system home screen first, then reboot into SK and decryption should work normally.

### Stuck on the first boot screen / SK UI does not start

If R14 or OfficialBoot gets stuck on the first boot screen while ADB still reports `recovery` but the SK UI never starts, the `misc` partition usually still contains a stale `bootonce-bootloader` request left by `adb reboot bootloader` or a fastboot reboot. Older `sk-prepare.sh` used `skyward handoff --check`, which leaves that request to TWRP and prevents SK from starting. The script now uses the direct-mode `skyward --sk-menu-check`, which accepts and takes over that state normally. R13 already used this check and needed no change; R14 and OfficialBoot have been rebuilt.

For an older image, back up `misc` and run this from recovery ADB:

```text
adb shell dd if=/dev/zero of=/dev/block/by-name/misc bs=32 count=1 conv=notrunc
```

### Which slot should I flash: A or B?

Check the current active slot and flash that slot:

```text
# In fastboot
fastboot getvar current-slot
# current-slot: a -> flash boot_a; current-slot: b -> flash boot_b

# In Android or SK recovery
adb shell getprop ro.boot.slot_suffix
# _a -> boot_a; _b -> boot_b
```

`python tools/flash_sk.py --flash` uses the current slot automatically. The SK image itself is slot-agnostic, but **do not flash both slots or randomly switch slots with `fastboot --set-active`**: the inactive slot may not contain a complete system, `vendor_boot`, `dtbo`, or `vbmeta`, and switching to it can drop straight into fastboot. Reports of slot A getting stuck in fastboot while slot B works usually mean the device's active slot is actually B (A is an incomplete spare slot), or A's companion partitions do not match the image; flash the active slot reported by `current-slot`.

### System compatibility notes

- **R14 6.18**: the SK recovery environment itself is verified; **the 6.18 kernel has only been verified flashing successfully on HyperOS 4 so far, and other systems remain untested**. On non-HyperOS 4 systems, it is not recommended as a daily boot image.
- **R13 5.4.302 and OfficialBoot 5.4.274**: both are 5.4-based and generally compatible with common systems, **including HyperOS 4**; on official HyperOS 1 (OS1.0.15), prefer **OfficialBoot 5.4.274**, which boots normally and keeps SK; R13 can be used with the normal flow.
- Back up the original boot before flashing a non-matching system; **if the phone does not boot after flashing, flash the original boot back**.

Current flashable images:

- R13: `release/R13-stable-5.4.302/SK-haydn-R13-SK.img` (SHA-256 `269492f0a448cc23a3e1124e6e2bf55a0cd7de2943eb79b450a661cc94de0d80`)
- R14: `release/R14-candidate-6.18.65/SK-haydn-R14-SK.img` (SHA-256 `f83bb61ae677e8a3893a6a9d44b839fb892e0983a5cac81d0cee1c8d82e3473a`)
- OfficialBoot: `release/OfficialBoot-candidate-5.4.274/SK-haydn-official-5.4.274-SK.img` (SHA-256 `1c2ad52c8173ad738a08f5d149d8b72f06df24fe6ab9c9c3a7557814aedf5944`)

GitHub Release direct links (192 MiB image + `.sha256`):

- R13 stable: <https://github.com/WestBuilder/haydn-sk/releases/download/r13-stable-5.4.302/SK-haydn-R13-SK.img>
- R14 6.18 candidate: <https://github.com/WestBuilder/haydn-sk/releases/download/r14-candidate-6.18.65/SK-haydn-R14-SK.img>
- OfficialBoot candidate: <https://github.com/WestBuilder/haydn-sk/releases/download/officialboot-candidate-5.4.274/SK-haydn-official-5.4.274-SK.img>

## Generic boot injection (one-click script)

> **⚠️👉 If none of the three prebuilt images (R13, R14, OfficialBoot) fits your system, do not flash them blindly!**
> **Use `tools/make_sk.py` below to build an adapted image yourself, or send `AI_WORKFLOW.md` directly to an AI that can execute commands and let it generate a matching SK image through the workflow.**

```text
# Simplest: automatically search the ROM directory, vendor_boot next to the boot image, or a connected device with the same kernel
python tools/make_sk.py --boot stock-boot.img --rom-dir <ROM-unpack-directory> -o SK-haydn-myboot-SK.img
# If a matching module directory is already available:
python tools/make_sk.py --boot stock-boot.img --module-dir my-modules -o SK-haydn-myboot-SK.img
```

`make_sk.py` automatically supplies the SK/TWRP runtime environment, locates matching modules, validates key modules and `vermagic`, and writes a `.sha256`; it stops with an explanation if something is missing. Optional `--flash` calls `flash_sk.py` after a successful build. The lower-level `tools/inject_boot.py` and `tools/pull_modules.py` remain available; see `docs/BOOT_INJECT.md`.

### Adapting with an AI model

> **👉 Do not want to run the tools manually? Use the AI workflow: send the root `AI_WORKFLOW.md` to an AI that can execute commands, and let it call `make_sk.py` to generate and verify an adapted image.**

Send the root `AI_WORKFLOW.md` to an AI that can execute commands, or copy its "prompt to paste directly into an AI"; the AI will call `make_sk.py` through the fixed workflow to generate and verify the image.

## Flashing

```text
python tools/flash_sk.py --check
python tools/flash_sk.py --flash
python tools/flash_sk.py --flash --both-slots
```

Only blocks: non-`haydn` devices, locked bootloaders, boot partitions other than 192 MiB, and images with an invalid size or signature footer.
`.sha256` only verifies image file integrity; it is not a base-firmware hash allowlist.

## Decryption pipeline

- The UI (`sk_direct`) talks to `/system/bin/skyward sk-helper` over the SKD5 pipe protocol (`sk_protocol.rs` / `sk_client.rs`).
- `sk-helper` reuses `skyward-crypto::data`:
  - First runs `ensure_installed_version_for_keys()`: reads the installed slot's `build.prop` Android release / security patch / vendor security patch, and if needed uses `resetprop` and restarts `keymaster-4-1` so KeyMint matches the installed ROM's build version.
  - `open_without_credential()`: reads the metadata key, unlocks the DE/CE keys, and with no lock-screen credential directly unlocks user 0 CE and binds `/sdcard`.
  - With a lock-screen credential, maps PIN/Password/Pattern via `Closed.lock`, waits for input, and calls `data::unlock()` for verification through Gatekeeper/KeyMint; a wrong credential only returns `Retry` and never wipes data.
  - Compatible with old official keyblobs: automatically strips the `pKMblob\0` prefix (`keystore.rs` / `keystore2.rs` / `data.rs`).
  - Plaintext F2FS `/data` (such as older OS4.0 packages) is mounted directly as a fallback and bound to `/sdcard`.

## Upstream contributions

- **SK foundation**: the upstream [`kirklin`](https://github.com/kirklin) Skyward / SK project provides the recovery front end, UI, modules, and base architecture. This project adds the complete adaptation for haydn's **Virtual A/B device without a standalone recovery partition** (see `docs/UPSTREAM_KIRKLIN.md`).
- **R13 5.4 kernel**: the `5.4.302-HoshinoNeko` kernel used by R13 stable comes from **HoshinoNeko**; this project handles the haydn adaptation, FBE decryption, SK retention/reflashing, and packaging around that kernel and SK runtime.
- **6.18 kernel**: R14 uses the Linux 6.18 haydn kernel and modular drivers from [`momo54181/android_kernel_xiaomi_sm8350_haydn-6.18`](https://github.com/momo54181/android_kernel_xiaomi_sm8350_haydn-6.18); this project only takes its kernel capabilities and performs the SK recovery-side module packaging and adaptation (see `docs/KERNEL_6.18.md`).

## Directory

- `release/README.md`: notes for the three release folders and how to restore the original boot
- `README.en.md`: English README
- `README.md`: Chinese README
- `release/R13-stable-5.4.302/`: stable release (5.4.302, verified on device)
- `release/R14-candidate-6.18.65/`: 6.18 kernel release (verified on device for SK recovery)
- `release/OfficialBoot-candidate-5.4.274/`: official OS1.0.15 boot injection release (verified on device)
- `tools/make_sk.py`: one-click build + automatic module discovery + validation + optional flashing
- `tools/inject_boot.py`: generic K40 Pro boot injector (auto-completes SK/TWRP environment, module and vermagic checks)
- `tools/pull_modules.py`: pulls a recovery module directory matching the running kernel from an ADB device
- `tools/flash_sk.py`: flashing script
- `AI_WORKFLOW.md`: adaptation workflow and prompt ready to send to an AI model
- `reference/skyward-r13/`: reference snapshot of R13 Rust source
- `docs/`: upstream contribution plan, 6.18 kernel notes, boot injection and build documentation

> **Warning: every file whose name ends with `-SK.img` is a recovery image with SK injected, not the original stock boot image, and cannot be used to restore the stock boot. Back up the original boot before flashing; if the phone does not boot after flashing, flash the original boot back.**

## License and acknowledgements

- Skyward/SK foundation: © kirklin and upstream contributors, under their original licenses.
- R13 5.4.302 kernel: © HoshinoNeko and upstream contributors, under their original licenses and GPL obligations.
- Linux 6.18 haydn kernel: © momo54181 and Linux/Android kernel contributors, GPL-2.0.
- This project only distributes self-built recovery images, patches, and scripts; kernel source code is available from the respective upstream repositories under GPL-2.0.