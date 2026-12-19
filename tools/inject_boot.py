#!/usr/bin/env python3
"""Inject the haydn SK recovery payload into a stock 192 MiB boot.img.

The injector keeps the target boot's kernel, boot header fields and existing
ramdisk files, then adds the SK runtime files extracted from a donor SK image.
It adapts the boot init files and generates a module loader that follows the
module layout of the target image (including optional vendor_boot modules).

This tool does not and cannot forge the optional R13 Ed25519 model record.
Images produced here are unsigned by SK's status marker, but are still valid
Android boot images and can be flashed with tools/flash_sk.py.
"""
from __future__ import annotations

import argparse
import gzip
import hashlib
import re
import stat
import struct
import sys
import zlib
from dataclasses import dataclass
from pathlib import Path

PAGE = 4096
BOOT_SIZE = 192 * 1024 * 1024
HEADER_VERSION = 3
HEADER_SIZE = 1580
RC_NAME = "init.recovery.service.rc"
PREP_NAME = "system/bin/sk-prepare.sh"
CONFIG_NAME = "system/etc/skyward-haydn.toml"
SKY_BIN = "system/bin/skyward"
SKY_HELPER = "system/bin/sk-decrypt"
FONT_NAMES = ("MiSansVF.ttf", "KirkMono-Regular.ttf", "KirkMono-OFL.txt")
INJECTED_TAG = b"haydn-sk/injected-haydn/1"
REQUIRED_PAYLOAD = (SKY_BIN, SKY_HELPER, CONFIG_NAME) + tuple(
    "system/etc/" + name for name in FONT_NAMES
)

CORE_MODULES = (
    "msm_drm",
    "xiaomi_touch",
    "focaltech_touch",
    "q6_pdr_dlkm",
    "q6_notifier_dlkm",
    "snd_event_dlkm",
    "apr_dlkm",
    "adsp_loader_dlkm",
    "qti_battery_charger_main",
    "qti_battery_charger",
)
OPTIONAL_MODULES = ("exfat",)
# Modules qcom recovery loads very early, before user space fallback.
EARLY_MODULES = (
    "q6_pdr_dlkm",
    "q6_notifier_dlkm",
    "snd_event_dlkm",
    "mmhardware_dlkm",
    "mmhardware_sysfs_dlkm",
    "apr_dlkm",
    "adsp_loader_dlkm",
)


class InjectError(RuntimeError):
    pass


@dataclass
class CpioEntry:
    name: str
    fields: list[int]
    data: bytes
    raw: bytes


def align4(value: int) -> int:
    return (value + 3) & ~3


def align_page(value: int) -> int:
    return (value + PAGE - 1) & ~(PAGE - 1)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def parse_cpio(raw: bytes) -> list[CpioEntry]:
    entries: list[CpioEntry] = []
    pos = 0
    view = memoryview(raw)
    while pos + 110 <= len(raw):
        header = raw[pos:pos + 110]
        if not re.fullmatch(rb"07070[12][0-9a-fA-F]{104}", header):
            raise InjectError(f"invalid cpio header at {pos}")
        fields = [int(header[i:i + 8], 16) for i in range(6, 110, 8)]
        size, namesize = fields[6], fields[11]
        name_end = pos + 110 + namesize
        start = align4(name_end)
        end = align4(start + size)
        if namesize < 2 or end > len(raw) or raw[name_end - 1] != 0:
            raise InjectError(f"invalid or truncated cpio entry at {pos}")
        name = raw[pos + 110:name_end - 1].decode("utf-8", "surrogateescape")
        if name == "TRAILER!!!":
            if size or any(view[end:]):
                raise InjectError("unexpected data after cpio trailer")
            entries.append(CpioEntry(name, fields, b"", raw[pos:end]))
            return entries
        if header[:6] == b"070702" and (sum(view[start:start + size]) & 0xFFFFFFFF) != fields[12]:
            raise InjectError(f"bad cpio checksum for {name}")
        data = raw[start:start + size]
        entries.append(CpioEntry(name.removeprefix("./"), fields, data, raw[pos:end]))
        pos = end
    raise InjectError("missing cpio trailer")


def cpio_record(name: str, data: bytes, fields: list[int], mode: int | None = None) -> bytes:
    encoded = name.encode("utf-8") + b"\0"
    f = list(fields)
    f[6], f[11], f[12] = len(data), len(encoded), 0
    if mode is not None:
        f[1] = mode
    header = b"070701" + "".join(f"{v:08x}" for v in f).encode() + encoded
    return header + bytes(-len(header) % 4) + data + bytes(-len(data) % 4)


def read_boot_file(path: Path) -> tuple[bytes, bytearray, int, int, int, list[CpioEntry]]:
    raw = path.read_bytes()
    if len(raw) != BOOT_SIZE:
        raise InjectError(f"{path}: expected 192 MiB boot image, got {len(raw)} bytes")
    if raw[:8] != b"ANDROID!":
        raise InjectError(f"{path}: invalid Android boot magic")
    kernel_size, ramdisk_size, header_size, version = struct.unpack_from("<II4xI16xI", raw, 8)
    if version != HEADER_VERSION or header_size != HEADER_SIZE:
        raise InjectError(f"{path}: expected boot header v3/{HEADER_SIZE}, got v{version}/{header_size}")
    offset = PAGE + align_page(kernel_size)
    if kernel_size == 0 or ramdisk_size == 0 or offset + ramdisk_size > len(raw):
        raise InjectError(f"{path}: invalid kernel/ramdisk bounds")
    packed = raw[offset:offset + ramdisk_size]
    if packed[:2] != b"\x1f\x8b":
        raise InjectError(f"{path}: only gzip-compressed ramdisks are supported")
    try:
        ramdisk = gzip.decompress(packed)
    except Exception as exc:
        raise InjectError(f"{path}: failed to decompress ramdisk: {exc}") from exc
    return raw, bytearray(raw[:offset]), kernel_size, ramdisk_size, offset, parse_cpio(ramdisk)


def read_vendor_boot(path: Path) -> tuple[list[CpioEntry], str]:
    raw = path.read_bytes()
    if raw[:8] != b"VNDRBOOT":
        raise InjectError(f"{path}: invalid vendor_boot magic")
    if len(raw) < PAGE * 2:
        raise InjectError(f"{path}: vendor_boot too small")
    # Header version 3/4: find the first gzip stream at the first page boundary.
    pos = PAGE
    while pos + 2 < len(raw):
        if raw[pos:pos + 2] == b"\x1f\x8b":
            break
        pos += PAGE
    else:
        raise InjectError(f"{path}: no gzip vendor ramdisk found")
    try:
        dec = zlib.decompressobj(16 + zlib.MAX_WBITS)
        data = dec.decompress(raw[pos:])
    except Exception as exc:
        raise InjectError(f"{path}: failed to decompress vendor ramdisk: {exc}") from exc
    if not dec.eof:
        raise InjectError(f"{path}: truncated vendor ramdisk")
    return parse_cpio(data), sha256_bytes(raw)


def extract_donor_payload(path: Path) -> dict[str, tuple[bytes, int]]:
    _, _, _, _, _, entries = read_boot_file(path)
    by_name = {entry.name: entry for entry in entries}
    payload: dict[str, tuple[bytes, int]] = {}
    for name in REQUIRED_PAYLOAD:
        if name not in by_name:
            raise InjectError(f"donor image is missing {name}")
        payload[name] = (by_name[name].data, 0o100755 if name.endswith("skyward") or name.endswith("sk-decrypt") else 0o100644)
    # Keep the donor's recovery binary only when present; SK does not execute it,
    # but some TWRP-derived init scripts reference it.
    for name in ("system/bin/recovery",):
        if name in by_name:
            payload[name] = (by_name[name].data, 0o100755)
    return payload


def module_entries(entries: list[CpioEntry]) -> dict[str, str]:
    found: dict[str, str] = {}
    for entry in entries:
        if entry.name.endswith(".ko") and stat.S_ISREG(entry.fields[1]):
            found[Path(entry.name).stem] = entry.name
    return found


def has_recovery_stack(entries: list[CpioEntry]) -> bool:
    names = {entry.name for entry in entries if stat.S_ISREG(entry.fields[1])}
    has_qseecom = any(name == "qseecomd" or name.endswith("/qseecomd") for name in names)
    has_keymaster = any("keymaster@4.1-service-qti" in name for name in names)
    has_gatekeeper = any("gatekeeper@1.0-service-qti" in name for name in names)
    return has_qseecom and has_keymaster and has_gatekeeper


def kernel_release(kernel: bytes) -> str | None:
    match = re.search(rb"Linux version ([^\s\x00]+)", kernel)
    if not match:
        return None
    return match.group(1).decode("ascii", "replace")


def module_vermagic(data: bytes) -> str | None:
    match = re.search(rb"vermagic=([^\s\x00]+)", data)
    if not match:
        return None
    return match.group(1).decode("ascii", "replace")


def parse_modules_dep(entries: list[CpioEntry]) -> dict[str, list[str]]:
    deps: dict[str, list[str]] = {}
    for entry in entries:
        if Path(entry.name).name != "modules.dep" or not stat.S_ISREG(entry.fields[1]):
            continue
        text = entry.data.decode("utf-8", "replace")
        for line in text.splitlines():
            if ":" not in line:
                continue
            left, right = line.split(":", 1)
            left = left.strip()
            if not left.endswith(".ko"):
                continue
            name = Path(left).stem
            dep_names = []
            for item in right.split():
                if item.endswith(".ko"):
                    dep_names.append(Path(item).stem)
            deps[name] = dep_names
    return deps


def topo_order(targets: list[str], available: dict[str, str], deps: dict[str, list[str]]) -> tuple[list[str], list[str]]:
    ordered: list[str] = []
    seen: set[str] = set()
    missing: list[str] = []
    visiting: set[str] = set()

    def visit(name: str) -> None:
        if name in seen:
            return
        if name not in available:
            if name not in missing:
                missing.append(name)
            return
        if name in visiting:
            return
        visiting.add(name)
        for dep in deps.get(name, []):
            visit(dep)
        visiting.remove(name)
        seen.add(name)
        ordered.append(name)

    for target in targets:
        visit(target)
    return ordered, missing


def vendor_module_dir(entries: list[CpioEntry]) -> str:
    dirs: dict[str, int] = {}
    for entry in entries:
        if entry.name.endswith(".ko") and stat.S_ISREG(entry.fields[1]) and entry.name.startswith("vendor/lib/modules/"):
            parent = str(Path(entry.name).parent).replace("\\", "/")
            dirs[parent] = dirs.get(parent, 0) + 1
    if dirs:
        return max(dirs, key=dirs.get)
    return "vendor/lib/modules/vendor"


def read_module_dir(path: Path) -> list[CpioEntry]:
    entries: list[CpioEntry] = []
    for file in sorted(path.iterdir()):
        if file.is_file() and (file.name.endswith(".ko") or file.name == "modules.dep"):
            data = file.read_bytes()
            entries.append(CpioEntry(f"lib/modules/{file.name}", [0, 0o100644, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0], data, b""))
    return entries


def merge_vendor_modules(entries: list[CpioEntry], vendor_path: Path | None, module_dir: Path | None = None) -> list[tuple[str, bytes, int]]:
    result: list[tuple[str, bytes, int]] = []
    if module_dir is not None:
        vendor_entries = read_module_dir(module_dir)
    elif vendor_path is not None:
        vendor_entries, _ = read_vendor_boot(vendor_path)
    else:
        return result
    vendor_available: dict[str, CpioEntry] = {}
    for entry in vendor_entries:
        if entry.name.endswith(".ko") and stat.S_ISREG(entry.fields[1]):
            name = Path(entry.name).stem
            if name not in vendor_available or entry.name.count("/") > vendor_available[name].name.count("/"):
                vendor_available[name] = entry
    vendor_deps = parse_modules_dep(vendor_entries)
    targets = list(CORE_MODULES) + ["mmhardware_dlkm", "mmhardware_sysfs_dlkm"] + list(OPTIONAL_MODULES)
    closure, _ = topo_order(targets, {k: v.name for k, v in vendor_available.items()}, vendor_deps)
    module_dir = vendor_module_dir(entries)
    for name in closure:
        entry = vendor_available[name]
        result.append((f"{module_dir}/{Path(entry.name).name}", entry.data, 0o100644))
    # init.recovery.qcom.rc asks init to load /lib/modules/msm_drm.ko with the
    # panel module parameters taken from the kernel command line. Replace that
    # stock module too when a new kernel is supplied.
    if "msm_drm" in closure and any(entry.name == "lib/modules/msm_drm.ko" for entry in entries):
        result.append(("lib/modules/msm_drm.ko", vendor_available["msm_drm"].data, 0o100644))
    dep_entry = None
    for entry in vendor_entries:
        if Path(entry.name).name == "modules.dep" and stat.S_ISREG(entry.fields[1]):
            if dep_entry is None or entry.name.count("/") > dep_entry.name.count("/"):
                dep_entry = entry
    if dep_entry is not None:
        result.append((f"{module_dir}/modules.dep", dep_entry.data, 0o100644))
    return result


def normalize_rc_text(data: bytes) -> bytes:
    text = data.decode("utf-8", "surrogateescape")
    lines = text.splitlines(keepends=True)
    out: list[str] = []
    skipping = False
    for line in lines:
        if not skipping and re.match(r"^\s*service\s+recovery(?:\s|$)", line):
            skipping = True
            continue
        if skipping:
            if line.strip() == "" or not line[:1].isspace():
                skipping = False
                if line.strip() != "":
                    out.append(line)
            continue
        if re.match(r"^\s*write\s+/sys/kernel/boot_adsp/boot\s+1\s*$", line):
            indent = line[:len(line) - len(line.lstrip())]
            out.append(f"{indent}setenforce 0\n")
            out.append(line)
            continue
        if re.match(r"^\s*wait\s+/sys/class/power_supply/battery\s*$", line):
            indent = line[:len(line) - len(line.lstrip())]
            out.append(f"{indent}wait /sys/class/power_supply/battery 15\n")
            continue
        out.append(line)
    result = "".join(out)
    if "import /init.recovery.service.rc" not in result:
        result = "import /init.recovery.service.rc\n" + result
    if not result.endswith("\n"):
        result += "\n"
    return result.encode("utf-8", "surrogateescape")


def make_service_rc() -> bytes:
    return b"""# haydn SK recovery service. Injected by tools/inject_boot.py.
service recovery /system/bin/skyward --sk-direct
    socket recovery stream 422 system system
    seclabel u:r:recovery:s0
    disabled
    oneshot

service sk_prepare /system/bin/sh /system/bin/sk-prepare.sh
    seclabel u:r:recovery:s0
    disabled
    oneshot

on boot
    start sk_prepare
"""


def make_prepare_script(
    module_map: dict[str, str],
    deps: dict[str, list[str]],
    early: list[str],
    core: list[str],
    optional: list[str],
    missing: list[str],
) -> bytes:
    def lines_for(names: list[str]) -> list[str]:
        return [f'"/{module_map[name].lstrip("/")}"' for name in names if name in module_map]

    def shell_group(names: list[str]) -> str:
        if not names:
            return "true"
        return "load_group " + " ".join(lines_for(names))

    missing_comment = "# modules not present in target ramdisk: " + (" ".join(missing) if missing else "none")
    text = f"""#!/system/bin/sh
# Generated by tools/inject_boot.py. Loads the target boot's own kernel modules.
umask 077
PATH=/system/bin
export PATH
setenforce 0 >/dev/null 2>&1 || :
fail() {{ echo "SK prepare failed ($1)" >&2; exit 1; }}

recovery_environment() {{
    [ -f /init.recovery.service.rc ] && [ -f /system/etc/recovery.fstab ] || return 1
    case "$(stat -f -c %T /)" in ramfs|tmpfs) ;; *) return 1 ;; esac
    [ "$(getprop init.svc.sk_prepare)" = running ] || return 1
    [ "$(getprop ro.product.system.device)" = haydn ] || return 1
    [ "$(getprop ro.hardware)" = qcom ] || return 1
    case "$(getprop ro.boot.slot_suffix)" in _a|_b) ;; *) return 1 ;; esac
    normal=$(getprop ro.boot.force_normal_boot) || return 1
    case "$normal" in ''|0|false) ;; *) return 1 ;; esac
    mode=$(getprop ro.bootmode) || return 1
    case "$mode" in ''|recovery|unknown) ;; *) return 1 ;; esac
    completed=$(getprop sys.boot_completed) || return 1
    case "$completed" in ''|0) ;; *) return 1 ;; esac
    power=$(getprop sys.powerctl) || return 1
    [ -z "$power" ] || return 1
    for svc in recovery fastbootd; do
        status=$(getprop "init.svc.$svc") || return 1
        case "$status" in ''|stopped) ;; *) return 1 ;; esac
    done
    usb=$(getprop sys.usb.config) || return 1
    case "$usb" in ''|none|adb) ;; *) return 1 ;; esac
}}

menu_only() {{
    recovery_environment || return 1
    for job in /tmp/openrecoveryscript /cache/recovery/openrecoveryscript /cache/recovery/command; do
        [ ! -L "$job" ] && [ ! -s "$job" ] || return 1
    done
    timeout -s KILL 2 /system/bin/skyward handoff --check >/dev/null 2>&1
}}

load_one() {{
    file=$1
    [ -f "$file" ] && [ ! -L "$file" ] || return 0
    name=$(basename "$file" .ko | tr '-' '_')
    [ -d "/sys/module/$name" ] && return 0
    args=
    if [ "$name" = msm_drm ]; then
        for kv in $(tr ' ' '\\n' < /proc/cmdline 2>/dev/null | grep '^msm_drm\\.' 2>/dev/null); do
            args="$args ${{kv#msm_drm.}}"
        done
    fi
    if [ -n "$args" ]; then
        insmod "$file" $args || [ -d "/sys/module/$name" ] || return 1
    else
        insmod "$file" || [ -d "/sys/module/$name" ] || return 1
    fi
    [ -d "/sys/module/$name" ] || return 1
}}

load_group() {{
    for file in "$@"; do
        load_one "$file" || return 1
    done
}}

recovery_environment || fail environment
[ -f /system/bin/skyward ] && [ -x /system/bin/skyward ] || fail binary
i=0
while [ ! -r /dev/block/by-name/misc ]; do
    [ "$i" -lt 50 ] || fail misc
    sleep 0.1
    i=$((i+1))
done
menu_only || fail request
mkdir /skyward && chmod 755 /skyward || fail directory
mkdir /skyward/run /skyward/persist || fail runtime
ln -s /system/etc/skyward-haydn.toml /skyward/device.toml || fail profile
for file in MiSansVF.ttf KirkMono-Regular.ttf KirkMono-OFL.txt; do
    ln -s "/system/etc/$file" "/skyward/$file" || fail link
done
for file in device.toml MiSansVF.ttf KirkMono-Regular.ttf KirkMono-OFL.txt; do
    [ -r "/skyward/$file" ] && [ -s "/skyward/$file" ] || fail assets
done
{missing_comment}
{shell_group(early)} || fail early-modules
{shell_group(core)} || fail display-or-input
{shell_group(optional)} || echo 'SK optional modules unavailable' >&2
menu_only || fail changed
setprop twrp.modules.loaded true || fail hardware-services
i=0
while [ ! -e /dev/dri/card0 ] || [ ! -r /sys/class/backlight/panel0-backlight/brightness ] || [ ! -d /dev/input ]; do
    [ "$i" -lt 80 ] || fail panel
    sleep 0.1
    i=$((i+1))
done
menu_only || fail late-request
setprop ctl.start recovery || fail start
"""
    return text.encode("utf-8")


def build_injected(
    stock_path: Path,
    donor_path: Path,
    vendor_path: Path | None,
    kernel_path: Path | None = None,
    ramdisk_donor_path: Path | None = None,
    module_dir: Path | None = None,
    allow_missing_modules: bool = False,
    allow_vermagic_mismatch: bool = False,
) -> tuple[bytes, dict]:
    raw, prefix, kernel_size, old_ramdisk_size, offset, entries = read_boot_file(stock_path)
    ramdisk_source = "stock"
    auto_ramdisk_donor = False
    if ramdisk_donor_path is not None:
        _, _, _, donor_ramdisk_size, _, entries = read_boot_file(ramdisk_donor_path)
        old_ramdisk_size = donor_ramdisk_size
        ramdisk_source = str(ramdisk_donor_path)
    elif not has_recovery_stack(entries):
        _, _, _, donor_ramdisk_size, _, entries = read_boot_file(donor_path)
        old_ramdisk_size = donor_ramdisk_size
        ramdisk_source = f"{donor_path} (auto: stock ramdisk lacks keymaster/TWRP stack)"
        auto_ramdisk_donor = True
    if kernel_path is not None:
        kernel = kernel_path.read_bytes()
        if len(kernel) < 4096 or kernel[:4] == b"\x1f\x8b\x08\x00":
            raise InjectError(f"{kernel_path}: expected an uncompressed arm64 kernel Image")
        header = bytearray(prefix[:PAGE])
        struct.pack_into("<I", header, 8, len(kernel))
        new_prefix = bytearray(PAGE + align_page(len(kernel)))
        new_prefix[:PAGE] = header
        new_prefix[PAGE:PAGE + len(kernel)] = kernel
        prefix = new_prefix
        kernel_size = len(kernel)
        offset = len(prefix)
    kernel_bytes = bytes(prefix[PAGE:PAGE + kernel_size])
    target_release = kernel_release(kernel_bytes)
    entries = list(entries)
    vendor_modules = merge_vendor_modules(entries, vendor_path, module_dir)
    vendor_map = {name: (data, mode) for name, data, mode in vendor_modules}
    vendor_stems = {Path(name).stem for name in vendor_map if name.endswith(".ko")}

    # Build the combined entry list with matched vendor modules replacing the
    # target ramdisk's stale modules in place (same path, new contents).
    virtual_entries: list[CpioEntry] = []
    virtual_seen: set[str] = set()
    for entry in entries:
        if entry.name in vendor_map:
            data, mode = vendor_map[entry.name]
            fields = list(entry.fields)
            fields[1] = mode
            virtual_entries.append(CpioEntry(entry.name, fields, data, b""))
            virtual_seen.add(entry.name)
        else:
            virtual_entries.append(entry)
    for name, data, mode in vendor_modules:
        if name not in virtual_seen:
            virtual_entries.append(CpioEntry(name, [0, mode, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0], data, b""))
            virtual_seen.add(name)
    available = {
        k: v for k, v in module_entries(virtual_entries).items()
        if v.startswith("vendor/lib/modules/")
    }
    if (kernel_path is not None or ramdisk_donor_path is not None or auto_ramdisk_donor) and (vendor_path is not None or module_dir is not None):
        # A new kernel or donor ramdisk cannot load modules built for the old kernel.
        # Use only the modules copied from the matching vendor_boot or module directory.
        available = {k: v for k, v in available.items() if k in vendor_stems}
    deps = parse_modules_dep(virtual_entries)

    early_order, early_missing = topo_order(list(EARLY_MODULES), available, deps)
    core_order, core_missing = topo_order(list(CORE_MODULES), available, deps)
    optional_order, optional_missing = topo_order(list(OPTIONAL_MODULES), available, deps)
    # Remove early modules from core group to avoid loading twice.
    core_only = [name for name in core_order if name not in set(early_order)]
    missing = sorted(set(early_missing + core_missing + optional_missing))
    selected = early_order + core_only + optional_order
    available_stems = set(available)
    missing_critical: list[str] = []
    if "msm_drm" not in available_stems:
        missing_critical.append("msm_drm")
    if not ({"focaltech_touch", "xiaomi_touch"} & available_stems):
        missing_critical.append("focaltech_touch/xiaomi_touch")
    if not ({"qti_battery_charger", "qti_battery_charger_main"} & available_stems):
        missing_critical.append("qti_battery_charger(_main)")
    if missing_critical and not allow_missing_modules:
        hint = "pass --vendor-boot vendor_boot.img or --module-dir DIR with .ko modules matching the target kernel (for example pulled from /vendor/lib/modules), or use --allow-missing-modules for an experimental image"
        raise InjectError(f"missing critical recovery modules: {', '.join(missing_critical)}; {hint}")

    by_name = {entry.name: entry for entry in virtual_entries}
    vermagic_mismatches: list[tuple[str, str, str]] = []
    if target_release:
        for name in selected:
            path = available.get(name)
            if not path or path not in by_name:
                continue
            vermagic = module_vermagic(by_name[path].data)
            if vermagic and vermagic != target_release:
                vermagic_mismatches.append((name, vermagic, target_release))
    if vermagic_mismatches and not allow_vermagic_mismatch:
        sample = ", ".join(f"{name}={vermagic} (kernel {release})" for name, vermagic, release in vermagic_mismatches[:4])
        raise InjectError(
            f"kernel module vermagic mismatch: {sample}; "
            "use modules from the target boot's matching vendor_boot or /vendor/lib/modules, "
            "or pass --allow-vermagic-mismatch only for kernels patched to ignore vermagic"
        )
    prepare = make_prepare_script(available, deps, early_order, core_only, optional_order, missing)

    payload = extract_donor_payload(donor_path)
    payload[PREP_NAME] = (prepare, 0o100755)
    payload[RC_NAME] = (make_service_rc(), 0o100644)

    # Merge payload into cpio entries. Existing files are replaced in place;
    # new files are appended before the trailer.
    new_entries: list[CpioEntry] = []
    seen: set[str] = set()
    for entry in entries:
        if entry.name == "TRAILER!!!":
            continue
        name = entry.name
        if name in payload:
            data, mode = payload[name]
            fields = list(entry.fields)
            fields[1] = mode
            new_entries.append(CpioEntry(name, fields, data, cpio_record(name, data, fields, mode)))
            seen.add(name)
        elif name in vendor_map:
            data, mode = vendor_map[name]
            fields = list(entry.fields)
            fields[1] = mode
            new_entries.append(CpioEntry(name, fields, data, cpio_record(name, data, fields, mode)))
            seen.add(name)
        else:
            new_entries.append(entry)

    for name, data, mode in vendor_modules:
        if name not in {e.name for e in new_entries}:
            fields = [0, mode, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]
            new_entries.append(CpioEntry(name, fields, data, cpio_record(name, data, fields, mode)))

    for name, (data, mode) in payload.items():
        if name in seen:
            continue
        fields = [0, mode, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]
        new_entries.append(CpioEntry(name, fields, data, cpio_record(name, data, fields, mode)))
        seen.add(name)

    # Patch all rc files except our canonical service file.
    patched = []
    for entry in new_entries:
        if entry.name.endswith(".rc") and entry.name != RC_NAME and stat.S_ISREG(entry.fields[1]):
            data = normalize_rc_text(entry.data)
            fields = list(entry.fields)
            patched.append(CpioEntry(entry.name, fields, data, cpio_record(entry.name, data, fields)))
        else:
            patched.append(entry)

    # Reassign inode numbers to avoid duplicates among newly added entries.
    next_ino = max((e.fields[0] for e in patched), default=0) + 1
    final_entries = []
    for entry in patched:
        fields = list(entry.fields)
        if fields[0] == 0:
            fields[0] = next_ino
            next_ino += 1
        final_entries.append(CpioEntry(entry.name, fields, entry.data, cpio_record(entry.name, entry.data, fields)))

    body = bytearray()
    for entry in final_entries:
        body.extend(entry.raw)
    body.extend(cpio_record("TRAILER!!!", b"", [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]))
    packed = gzip.compress(bytes(body), compresslevel=6, mtime=0)
    if offset + len(packed) + PAGE > BOOT_SIZE:
        raise InjectError(f"injected ramdisk too large: {len(packed)} bytes at offset {offset}")
    struct.pack_into("<I", prefix, 12, len(packed))
    image = bytearray(BOOT_SIZE)
    image[:offset] = prefix
    image[offset:offset + len(packed)] = packed
    # The last page carries an unsigned injection marker, not the R13 Ed25519
    # model record. flash_sk.py accepts both markers.
    image[-PAGE:-PAGE + len(INJECTED_TAG)] = INJECTED_TAG
    report = {
        "kernel_size": kernel_size,
        "old_ramdisk_size": old_ramdisk_size,
        "new_ramdisk_size": len(packed),
        "kernel_sha256": sha256_bytes(kernel_bytes),
        "kernel_release": target_release,
        "packed_ramdisk_sha256": sha256_bytes(packed),
        "unpacked_ramdisk_sha256": sha256_bytes(bytes(body)),
        "modules_available": sorted(available),
        "modules_loaded": selected,
        "modules_missing": missing,
        "missing_critical": missing_critical,
        "module_vermagic_mismatches": vermagic_mismatches,
        "vendor_modules_copied": len(vendor_modules),
        "ramdisk_source": ramdisk_source,
        "auto_ramdisk_donor": auto_ramdisk_donor,
        "module_source": str(module_dir) if module_dir is not None else (str(vendor_path) if vendor_path is not None else None),
    }
    return bytes(image), report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--stock", required=True, type=Path, help="target haydn boot.img (192 MiB, boot v3)")
    parser.add_argument("--sk-image", type=Path, default=Path(__file__).resolve().parent.parent / "release/R13-stable-5.4.302/SK-haydn-R13-SK.img",
                        help="donor SK image to extract runtime payload from")
    parser.add_argument("--vendor-boot", type=Path, help="optional vendor_boot.img to borrow matching .ko modules")
    parser.add_argument("--module-dir", type=Path, help="optional directory of matching .ko modules and modules.dep")
    parser.add_argument("--kernel", type=Path, help="optional uncompressed arm64 kernel Image to replace stock kernel")
    parser.add_argument("--ramdisk-donor", type=Path, help="optional SK boot image whose full ramdisk replaces the stock ramdisk (auto-used when stock ramdisk lacks TWRP/keymaster)")
    parser.add_argument("--output", "-o", required=True, type=Path, help="output SK boot image")
    parser.add_argument("--force", action="store_true", help="overwrite output if it exists")
    parser.add_argument("--allow-missing-modules", action="store_true", help="build even if display/touch/battery modules are missing (experimental)")
    parser.add_argument("--allow-vermagic-mismatch", action="store_true", help="build even if module vermagic differs from the target kernel")
    args = parser.parse_args()
    if args.output.exists() and not args.force:
        parser.error(f"refusing to overwrite existing output: {args.output}")
    image, report = build_injected(
        args.stock,
        args.sk_image,
        args.vendor_boot,
        args.kernel,
        args.ramdisk_donor,
        args.module_dir,
        args.allow_missing_modules,
        args.allow_vermagic_mismatch,
    )
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_bytes(image)
    digest = sha256_bytes(image)
    args.output.with_suffix(args.output.suffix + ".sha256").write_text(f"{digest}  {args.output.name}\n", encoding="ascii")
    print(f"wrote {args.output} ({len(image)} bytes)")
    print(f"sha256 {digest}")
    print(f"kernel {report['kernel_sha256']} ({report['kernel_size']} bytes, preserved)")
    if report["kernel_release"]:
        print(f"kernel release {report['kernel_release']}")
    print(f"ramdisk {report['old_ramdisk_size']} -> {report['new_ramdisk_size']} bytes compressed (source: {report['ramdisk_source']})")
    print("modules loaded:", " ".join(report["modules_loaded"]) or "(none)")
    if report["modules_missing"]:
        print("warning: modules missing:", " ".join(report["modules_missing"]))
    if report["missing_critical"]:
        print("warning: critical modules missing (allowed by flag):", " ".join(report["missing_critical"]))
    if report["module_vermagic_mismatches"]:
        print("warning: module vermagic mismatch (allowed by flag):")
        for name, vermagic, release in report["module_vermagic_mismatches"]:
            print(f"  {name}: module {vermagic} vs kernel {release}")
    if report["module_source"]:
        label = "module-dir" if not report["module_source"].endswith(".img") else "vendor_boot"
        print(f"copied {report['vendor_modules_copied']} modules from {label}: {report['module_source']}")
    if report["module_vermagic_mismatches"] == [] and report["modules_loaded"]:
        print("module vermagic check: OK")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except InjectError as exc:
        print(f"inject_boot: {exc}", file=sys.stderr)
        raise SystemExit(1)