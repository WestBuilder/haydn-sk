#!/usr/bin/env python3
"""One-click haydn SK image builder.

Given a haydn 192 MiB boot.img, this script finds matching kernel modules
explicitly or automatically (from --module-dir, --vendor-boot, --rom-dir, or an
authorized ADB device running the same kernel), builds the SK-injected image
with tools/inject_boot.py, verifies the result, and writes the .sha256 sidecar.
"""
from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
sys.path.insert(0, str(HERE))
import flash_sk
import inject_boot as ib

DEFAULT_SK = REPO / "release/R13-stable-5.4.302/SK-haydn-R13-SK.img"


def candidate_module_dirs(rom_dir: Path) -> list[Path]:
    candidates: list[Path] = []
    seen: set[str] = set()

    def add(path: Path) -> None:
        try:
            key = str(path.resolve())
        except OSError:
            key = str(path)
        if key not in seen and path.is_dir() and any(path.glob("*.ko")):
            seen.add(key)
            candidates.append(path)

    for rel in (
        "vendor/lib/modules",
        "vendor/lib/modules/1.1",
        "lib/modules",
        "modules",
        "vendor_dlkm/lib/modules",
        "vendor_dlkm",
    ):
        add(rom_dir / rel)
    if (rom_dir / "modules.dep").is_file():
        add(rom_dir)
    try:
        for dep in sorted(rom_dir.rglob("modules.dep"))[:12]:
            add(dep.parent)
    except OSError:
        pass
    return candidates


def candidate_vendor_boots(rom_dir: Path) -> list[Path]:
    out: list[Path] = []
    for name in ("vendor_boot.img", "vendor_boot.raw.img"):
        p = rom_dir / name
        if p.is_file():
            out.append(p)
    for p in sorted(rom_dir.glob("vendor_boot*.img"))[:6]:
        if p not in out:
            out.append(p)
    return out


def target_kernel_release(boot: Path) -> str | None:
    try:
        raw, prefix, kernel_size, _, _, _ = ib.read_boot_file(boot)
    except Exception:
        return None
    try:
        return ib.kernel_release(prefix[4096:4096 + kernel_size])
    except Exception:
        return None


def adb_kernel_release(adb: str, serial: str | None) -> str | None:
    cmd = [adb] + (["-s", serial] if serial else []) + ["shell", "uname", "-r"]
    try:
        proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=15)
    except Exception:
        return None
    if proc.returncode != 0:
        return None
    value = proc.stdout.decode("utf-8", "replace").strip().splitlines()
    return value[0].strip() if value else None


def try_adb_modules(adb: str, serial: str | None, boot: Path, log) -> Path | None:
    if not adb:
        return None
    adb_path = shutil.which(adb) or adb
    if not (Path(adb_path).is_file() or shutil.which(adb_path)):
        log(f"skip ADB module pull: adb not found ({adb})")
        return None
    want = target_kernel_release(boot)
    have = adb_kernel_release(adb_path, serial)
    if not have:
        log("skip ADB module pull: no authorized ADB device")
        return None
    if want and have != want:
        log(f"skip ADB module pull: device kernel {have} != target boot kernel {want}")
        return None
    temp = Path(tempfile.mkdtemp(prefix="haydn-sk-modules-"))
    cmd = [
        sys.executable,
        str(HERE / "pull_modules.py"),
        "--adb",
        adb_path,
        "--output",
        str(temp),
    ]
    if serial:
        cmd += ["--serial", serial]
    log("try ADB module pull from connected device...")
    proc = subprocess.run(cmd, text=True)
    if proc.returncode == 0 and (temp / "modules.dep").is_file():
        return temp
    shutil.rmtree(temp, ignore_errors=True)
    log("ADB module pull did not produce usable modules")
    return None


def run_inject(boot: Path, sk: Path, kernel: Path | None, module_dir: Path | None,
               vendor_boot: Path | None, allow_missing: bool, allow_vermagic: bool, log):
    log(
        "try inject: "
        + (f"module-dir={module_dir}" if module_dir is not None else f"vendor-boot={vendor_boot}" if vendor_boot is not None else "ramdisk modules only")
    )
    return ib.build_injected(
        boot,
        sk,
        vendor_boot,
        kernel,
        None,
        module_dir,
        allow_missing,
        allow_vermagic,
    )


def normalize_output(path: Path) -> Path:
    if path.name.endswith("-SK.img"):
        return path
    if path.suffix.lower() == ".img":
        return path.with_name(path.stem + "-SK.img")
    return path.with_name(path.name + "-SK.img")


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--boot", required=True, type=Path, help="target haydn 192 MiB boot.img")
    parser.add_argument("--output", "-o", type=Path, help="output path (default: <boot dir>/SK-haydn-<boot stem>-SK.img)")
    parser.add_argument("--sk-image", type=Path, default=DEFAULT_SK, help="donor SK runtime image")
    parser.add_argument("--kernel", type=Path, help="optional replacement uncompressed arm64 kernel Image")
    parser.add_argument("--module-dir", type=Path, help="directory with matching .ko files and modules.dep")
    parser.add_argument("--vendor-boot", type=Path, help="vendor_boot.img with matching modules")
    parser.add_argument("--rom-dir", type=Path, help="ROM/extracted folder to search for vendor_boot/modules")
    parser.add_argument("--adb", default=os.environ.get("ADB", "adb"), help="adb path for automatic module pull")
    parser.add_argument("--serial", help="ADB device serial")
    parser.add_argument("--no-adb", action="store_true", help="skip automatic ADB module pull")
    parser.add_argument("--allow-missing-modules", action="store_true", help="advanced: allow missing critical modules")
    parser.add_argument("--allow-vermagic-mismatch", action="store_true", help="advanced: allow vermagic mismatch")
    parser.add_argument("--flash", action="store_true", help="after building, flash with tools/flash_sk.py --flash")
    parser.add_argument("--slot", choices=("a", "b"), help="slot for --flash")
    parser.add_argument("--skip-adb", action="store_true", help="pass through to flash_sk when device is in fastboot")
    parser.add_argument("--force", action="store_true", help="overwrite existing output")
    args = parser.parse_args(argv)

    def log(msg: str) -> None:
        print(f"[make_sk] {msg}", flush=True)

    boot = args.boot
    if not boot.is_file():
        log(f"boot image not found: {boot}")
        return 2
    sk = args.sk_image
    if not sk.is_file():
        log(f"SK donor image not found: {sk}")
        return 2
    if args.output is not None:
        out = normalize_output(args.output)
    else:
        out = normalize_output(boot.parent / f"SK-haydn-{boot.stem}.img")
    if out.exists() and not args.force:
        log(f"output exists: {out} (use --force to overwrite)")
        return 2

    sources: list[tuple[str, Path | None, Path | None]] = []
    if args.module_dir is not None:
        sources.append(("module-dir", args.module_dir, None))
    if args.vendor_boot is not None:
        sources.append(("vendor-boot", None, args.vendor_boot))

    rom_dirs: list[Path] = []
    if args.rom_dir is not None:
        rom_dirs.append(args.rom_dir)
    if boot.parent not in rom_dirs:
        rom_dirs.append(boot.parent)
    explicit = args.module_dir is not None or args.vendor_boot is not None
    if not explicit:
        for rom in rom_dirs:
            if rom.is_dir():
                for v in candidate_vendor_boots(rom):
                    sources.append(("rom vendor-boot", None, v))
                for d in candidate_module_dirs(rom):
                    sources.append(("rom modules", d, None))
        sources.append(("ramdisk only", None, None))

    temp_dirs: list[Path] = []
    built = None
    report = None
    chosen = None
    last_error = None

    def attempt(label: str, mod_dir: Path | None, vendor: Path | None):
        nonlocal built, report, chosen, last_error
        try:
            image, rep = run_inject(
                boot, sk, args.kernel, mod_dir, vendor,
                args.allow_missing_modules, args.allow_vermagic_mismatch, log
            )
            built, report, chosen = image, rep, label
            return True
        except ib.InjectError as exc:
            last_error = str(exc)
            log(f"failed ({label}): {exc}")
            return False

    for label, mod_dir, vendor in sources:
        if attempt(label, mod_dir, vendor):
            break

    if built is None and not args.no_adb and not explicit:
        adb_dir = try_adb_modules(args.adb, args.serial, boot, log)
        if adb_dir is not None:
            temp_dirs.append(adb_dir)
            attempt("ADB pulled modules", adb_dir, None)

    for d in temp_dirs:
        shutil.rmtree(d, ignore_errors=True)

    if built is None:
        log("BUILD FAILED: no usable module source was found.")
        if last_error:
            log(f"last error: {last_error}")
        log("How to fix:")
        log("  1) Boot R13/R14 SK recovery (permissive/root ADB) or a rooted system matching this boot, then rerun.")
        log("  2) Or pass --module-dir with .ko + modules.dep matching this boot's kernel release.")
        log("  3) Or pass --vendor-boot vendor_boot.img if that image contains msm_drm, touch and battery modules.")
        return 1

    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(built)
    digest = ib.sha256_bytes(built)
    out.with_suffix(out.suffix + ".sha256").write_text(f"{digest}  {out.name}\n", encoding="ascii")

    # Verify using the same checks the flashing tool uses.
    try:
        checked = flash_sk.check_image(out)
    except Exception as exc:
        log(f"post-build validation failed: {exc}")
        return 1

    log(f"SUCCESS: wrote {out}")
    log(f"SHA-256: {checked}")
    log(f"boot kernel release: {report.get('kernel_release')}")
    log(f"ramdisk source: {report.get('ramdisk_source')}")
    log(f"modules source: {chosen}")
    log(f"modules loaded: {' '.join(report.get('modules_loaded', [])) or '(none)'}")
    if report.get("modules_missing"):
        log(f"note: optional/other modules missing: {' '.join(report['modules_missing'])}")
    log("offline verification: OK (boot header/kernel/ramdisk/stack/SK payload/module vermagic)")
    log("REMINDER: back up original boot. If the phone does not boot, flash back the original boot image.")

    if args.flash:
        env = os.environ.copy()
        adb_path = shutil.which(args.adb) or args.adb
        extra_dirs = [str(Path(adb_path).resolve().parent)]
        if shutil.which("fastboot") is None:
            for d in extra_dirs:
                if (Path(d) / ("fastboot.exe" if os.name == "nt" else "fastboot")).exists():
                    env["PATH"] = d + os.pathsep + env.get("PATH", "")
                    break
        cmd = [sys.executable, str(HERE / "flash_sk.py"), "--flash", "--image", str(out)]
        if args.serial:
            cmd += ["--serial", args.serial]
        if args.slot:
            cmd += ["--slot", args.slot]
        if args.skip_adb:
            cmd += ["--skip-adb"]
        log("flashing requested with flash_sk.py --flash ...")
        proc = subprocess.run(cmd, env=env)
        if proc.returncode != 0:
            log(f"flashing failed (exit {proc.returncode})")
            return proc.returncode
    return 0


if __name__ == "__main__":
    raise SystemExit(main())