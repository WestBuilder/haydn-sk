#!/usr/bin/env python3
"""Pull matching haydn recovery kernel modules from a connected ADB device.

Run while the phone is booted into the same system/kernel that the target
boot.img uses. The script reads /vendor/lib/modules/modules.dep, resolves the
dependency closure needed by SK recovery, and pulls only those modules plus
modules.dep into the output directory. That directory can be passed directly
to tools/inject_boot.py --module-dir.
"""
from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import inject_boot as ib


def adb_cmd(adb: str, serial: str | None, *args: str) -> list[str]:
    cmd = [adb]
    if serial:
        cmd += ["-s", serial]
    cmd += list(args)
    return cmd


def run_adb(adb: str, serial: str | None, *args: str, binary: bool = False, check: bool = True):
    cmd = adb_cmd(adb, serial, *args)
    try:
        result = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False)
    except FileNotFoundError as exc:
        raise SystemExit(f"adb not found: {adb}; pass --adb /path/to/adb") from exc
    if check and result.returncode != 0:
        raise SystemExit(f"command failed: {' '.join(cmd)}\n{result.stderr.decode('utf-8', 'replace')}")
    if binary:
        return result.stdout
    return result.stdout.decode("utf-8", "replace")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--adb", default=os.environ.get("ADB", "adb"), help="path to adb executable (default: adb)")
    parser.add_argument("--serial", help="adb device serial (optional when only one device is connected)")
    parser.add_argument("--device-module-dir", default="/vendor/lib/modules", help="module directory on device")
    parser.add_argument("--output", "-o", required=True, type=Path, help="output directory for pulled modules")
    args = parser.parse_args()

    if shutil.which(args.adb) is None and not Path(args.adb).exists():
        raise SystemExit(f"adb not found: {args.adb}; pass --adb /path/to/adb")

    state = run_adb(args.adb, args.serial, "get-state", check=False).strip()
    if state not in ("device", "recovery"):
        raise SystemExit(
            "phone must be booted into Android or SK recovery with ADB authorized (adb state != device/recovery). "
            "Boot the system that matches the target boot.img first."
        )
    device = run_adb(args.adb, args.serial, "shell", "getprop", "ro.product.device").strip()
    if device and device != "haydn":
        print(f"warning: ro.product.device is {device!r}, expected 'haydn'", file=sys.stderr)

    args.output.mkdir(parents=True, exist_ok=True)
    modules_dep = f"{args.device_module_dir.rstrip('/')}/modules.dep"
    local_dep = args.output / "modules.dep"
    dep_proc = subprocess.run(
        adb_cmd(args.adb, args.serial, "shell", "cat", modules_dep),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if dep_proc.returncode != 0:
        err = dep_proc.stderr.decode("utf-8", "replace").strip()
        if "Permission denied" in err:
            raise SystemExit(
                f"permission denied reading {modules_dep}. Unrooted Android usually restricts /vendor/lib/modules; "
                "boot R13/R14 SK recovery (permissive/root ADB), root the system, or extract matching modules from "
                "the ROM's vendor_dlkm/vendor image and pass that directory to --module-dir instead."
            )
        raise SystemExit(f"failed to read {modules_dep}: {err}")
    dep_text = dep_proc.stdout.decode("utf-8", "replace")
    if not dep_text.strip():
        raise SystemExit(f"{modules_dep} is missing or empty on device")
    local_dep.write_text(dep_text, encoding="utf-8")

    deps: dict[str, list[str]] = {}
    paths: dict[str, str] = {}
    for line in dep_text.splitlines():
        if ":" not in line:
            continue
        left, right = line.split(":", 1)
        left = left.strip()
        if not left.endswith(".ko"):
            continue
        stem = Path(left).stem
        paths[stem] = left
        deps[stem] = [Path(item).stem for item in right.split() if item.endswith(".ko")]

    targets = list(ib.CORE_MODULES) + list(ib.EARLY_MODULES) + list(ib.OPTIONAL_MODULES)
    closure, missing = ib.topo_order(targets, paths, deps)
    critical_missing: list[str] = []
    stems = set(closure)
    if "msm_drm" not in stems:
        critical_missing.append("msm_drm")
    if not ({"focaltech_touch", "xiaomi_touch"} & stems):
        critical_missing.append("focaltech_touch/xiaomi_touch")
    if not ({"qti_battery_charger", "qti_battery_charger_main"} & stems):
        critical_missing.append("qti_battery_charger(_main)")

    pulled = []
    for name in closure:
        rel = paths[name]
        remote = f"{args.device_module_dir.rstrip('/')}/{rel}"
        local = args.output / Path(rel).name
        data = run_adb(args.adb, args.serial, "exec-out", "cat", remote, binary=True)
        local.write_bytes(data)
        pulled.append((local.name, len(data)))
        print(f"pulled {local.name} ({len(data)} bytes)")

    print(f"wrote {len(pulled)} modules + modules.dep to {args.output}")
    if missing:
        print("optional/other targets not present:", " ".join(missing))
    if critical_missing:
        print("error: critical modules missing:", " ".join(critical_missing), file=sys.stderr)
        return 2
    print("critical module closure: OK")
    print("next:")
    print(f"  python tools/inject_boot.py --stock <your-boot.img> --module-dir {args.output} -o SK-haydn-yourboot-SK.img")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())