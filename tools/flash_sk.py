"""Flash SK-haydn-R13-SK.img to any haydn device (Redmi K40 Pro / Mi 11i).

Only the model gates the write: no serial number, slot, ROM build or kernel
hash is hardcoded. Through ADB the script checks that the device is haydn and
prints the running system version as information; the version never blocks a
flash. In fastboot it checks product, unlock state, current slot and the
192 MiB boot partition before writing. Use --check to inspect without writing.
"""
import argparse
import hashlib
import re
import subprocess
import sys
import time
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULT_IMAGE = HERE / 'SK-haydn-R13-SK.img'
SIZE = 201326592
PAGE = 4096
MODEL_TAG = b'haydn-sk/model-haydn/1'
INJECTED_TAG = b'haydn-sk/injected-haydn/1'
REQUIRED_PARTITION_SIZE = 0xC000000
ADB_PROPS = ('ro.product.device', 'ro.product.vendor.device', 'ro.build.product',
             'ro.boot.slot_suffix', 'ro.mi.os.version.incremental')


class Refused(Exception):
    pass


def sha256_file(path):
    digest = hashlib.sha256()
    with open(path, 'rb') as stream:
        while chunk := stream.read(1024 * 1024):
            digest.update(chunk)
    return digest.hexdigest()


def check_image(image):
    image = Path(image)
    if not image.is_file():
        raise Refused(f'找不到镜像：{image}')
    if image.stat().st_size != SIZE:
        raise Refused(f'镜像大小不是 192 MiB（{image.stat().st_size} 字节）：{image}')
    sidecar = Path(str(image) + '.sha256')
    if not sidecar.is_file():
        raise Refused(f'缺少校验文件：{sidecar}')
    fields = sidecar.read_text('ascii', errors='replace').split()
    if not fields or not re.fullmatch(r'[0-9a-fA-F]{64}', fields[0]):
        raise Refused(f'校验文件格式不对：{sidecar}')
    digest = sha256_file(image)
    if fields[0].lower() != digest:
        raise Refused('镜像与 .sha256 不一致，文件可能损坏或被替换')
    with open(image, 'rb') as stream:
        stream.seek(SIZE - PAGE)
        tag = stream.read(max(len(MODEL_TAG), len(INJECTED_TAG)))
    if not tag.startswith((MODEL_TAG, INJECTED_TAG)):
        raise Refused('镜像尾部不是 haydn SK 签名或注入记录，已拒绝')
    return digest


def getvar_value(output, name):
    match = re.search(rf'(?im)^\s*(?:\(bootloader\)\s*)?{re.escape(name)}\s*:\s*(\S+)', output)
    if not match:
        return None
    return match.group(1).strip().strip('"')


class LocalRunner:
    def run(self, command, timeout=60):
        try:
            done = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                  text=True, errors='replace', timeout=timeout)
            return done.returncode, done.stdout or ''
        except FileNotFoundError:
            return 127, f'{command[0]} 未找到'
        except subprocess.TimeoutExpired:
            return 124, '命令超时'


class Device:
    def __init__(self, runner, serial=None, log=print, timeout=60, poll=1.0):
        self.runner = runner
        self.serial = serial
        self.log = log
        self.timeout = timeout
        self.poll = poll

    def adb(self, *args, timeout=30):
        prefix = ['adb'] + (['-s', self.serial] if self.serial else [])
        return self.runner.run(prefix + list(args), timeout)

    def fastboot(self, *args, timeout=120):
        prefix = ['fastboot'] + (['-s', self.serial] if self.serial else [])
        return self.runner.run(prefix + list(args), timeout)

    def prop(self, name):
        code, output = self.adb('shell', 'getprop', name)
        if code != 0:
            raise Refused(f'读取系统属性失败：{name}\n{output.strip()}')
        return output.strip()

    def wait_fastboot(self):
        deadline = time.monotonic() + self.timeout
        last = ''
        while True:
            code, output = self.fastboot('getvar', 'product', timeout=10)
            last = output.strip()
            if code == 0 and getvar_value(output, 'product'):
                return
            if time.monotonic() >= deadline:
                raise Refused(f'等待设备进入 fastboot 超时：{last}')
            time.sleep(self.poll)

    def getvar(self, name, required=True):
        code, output = self.fastboot('getvar', name, timeout=20)
        value = getvar_value(output, name) if code == 0 else None
        if value is None and required:
            raise Refused(f'无法从 fastboot 读取 {name}：{output.strip()}')
        return value


def inspect_android(device, allow_unknown_os):
    code, state = device.adb('get-state', timeout=15)
    if code != 0 or state.strip() not in ('device', 'recovery', 'sideload'):
        raise Refused('未找到处于 ADB 调试状态的设备。请在 Android 中打开 USB 调试并授权，'
                      '或已在 fastboot 时加 --skip-adb')
    props = {name: device.prop(name) for name in ADB_PROPS}
    if 'haydn' not in {props['ro.product.device'], props['ro.product.vendor.device'], props['ro.build.product']}:
        raise Refused(f"机型不是 haydn：{props['ro.product.device'] or '未知'}")
    version = props['ro.mi.os.version.incremental']
    if not version:
        print('提示：读不到系统版本号，仍按机型 haydn 继续。', flush=True)
    else:
        print(f'提示：当前系统 {version}；只按机型 haydn 判定，系统版本不阻止刷入。', flush=True)
    suffix = props['ro.boot.slot_suffix']
    if suffix not in ('_a', '_b'):
        raise Refused(f'无法确认当前槽位：{suffix or "未知"}')
    return version or '未知', suffix[1:]


def inspect_fastboot(device):
    product = device.getvar('product')
    if product.split('-')[0].strip() != 'haydn' and product.strip() != 'haydn':
        raise Refused(f'fastboot product 不是 haydn：{product}')
    if device.getvar('unlocked').lower() != 'yes':
        raise Refused('Bootloader 未解锁，不能刷入 boot')
    slot = device.getvar('current-slot')
    if slot not in ('a', 'b'):
        raise Refused(f'无法确认 fastboot 当前槽位：{slot}')
    return slot


def check_partition(device, slot):
    name = f'partition-size:boot_{slot}'
    raw = device.getvar(name)
    try:
        size = int(raw, 16) if raw.lower().startswith('0x') else int(raw)
    except ValueError:
        raise Refused(f'无法解析 boot_{slot} 分区大小：{raw}')
    if size != REQUIRED_PARTITION_SIZE:
        raise Refused(f'boot_{slot} 分区大小不是 192 MiB（{raw}），不是预期的 haydn 分区表')


def run_flow(runner, options, log=print, timeout=60, poll=1.0):
    sha = check_image(options.image)
    log(f'镜像校验通过：{Path(options.image).name}  SHA-256 {sha}', flush=True)
    device = Device(runner, options.serial, log, timeout, poll)
    if options.skip_adb:
        log('已跳过 ADB 检查（--skip-adb），机型改由 fastboot 的 product 判定。', flush=True)
    else:
        version, adb_slot = inspect_android(device, options.allow_unknown_os)
        log(f'设备检查通过：haydn  {version}  Android 槽位 {adb_slot}', flush=True)
        if options.mode == 'check':
            log('仅检查模式（--check）：未重启，也未写入任何分区。', flush=True)
            return dict(digest=sha, flashed=[], mode='check')
        code, output = device.adb('reboot', 'bootloader', timeout=30)
        if code != 0:
            raise Refused(f'adb reboot bootloader 失败：{output.strip()}')
        device.wait_fastboot()
    current = inspect_fastboot(device)
    log(f'Fastboot 检查通过：product haydn  unlocked yes  current-slot {current}', flush=True)
    if options.slot:
        slot = options.slot
        log(f'使用指定槽位 {slot}（当前槽位 {current}）', flush=True)
    else:
        slot = current
    targets = ['a', 'b'] if options.both_slots else [slot]
    for target in targets:
        check_partition(device, target)
        log(f'boot_{target} 分区大小 192 MiB，符合', flush=True)
    if options.mode == 'check':
        log('仅检查模式（--check）：未写入任何分区。', flush=True)
        return dict(digest=sha, flashed=[], mode='check')
    flashed = []
    for target in targets:
        code, output = device.fastboot('flash', f'boot_{target}', str(options.image), timeout=300)
        if code != 0:
            raise Refused(f'刷入 boot_{target} 失败：{output.strip()}')
        flashed.append(target)
        log(f'已刷入 boot_{target}', flush=True)
    log('刷入完成。请重启进入系统：fastboot reboot', flush=True)
    if options.reboot:
        code, output = device.fastboot('reboot', timeout=30)
        if code != 0:
            raise Refused(f'fastboot reboot 失败：{output.strip()}')
    return dict(digest=sha, flashed=flashed, mode='flash', slot=slot)


def parse_args(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument('--check', dest='mode', action='store_const', const='check',
                       help='Only check image, device, OS version and partition sizes (default)')
    group.add_argument('--flash', dest='mode', action='store_const', const='flash',
                       help='Check, reboot to fastboot and flash boot_a / boot_b')
    parser.add_argument('--both-slots', action='store_true', help='Flash both boot_a and boot_b')
    parser.add_argument('--slot', choices=('a', 'b'), help='Flash this slot instead of the current one')
    parser.add_argument('--serial', help='Device serial for adb/fastboot (optional)')
    parser.add_argument('--image', type=Path, default=DEFAULT_IMAGE, help='Path to SK-haydn-R13-SK.img')
    parser.add_argument('--skip-adb', action='store_true', help='Device is already in fastboot')
    parser.add_argument('--allow-unknown-os', action='store_true',
                        help='Accepted for compatibility; the system version never blocks a flash')
    parser.add_argument('--reboot', action='store_true', help='Run fastboot reboot after flashing')
    parser.add_argument('--timeout', type=int, default=60, help='Seconds to wait for fastboot')
    parser.add_argument('--self-test', action='store_true', help='Run offline unit tests with a fake device')
    options = parser.parse_args(argv)
    if options.mode is None:
        options.mode = 'check'
    return options


def main(argv=None):
    options = parse_args(sys.argv[1:] if argv is None else argv)
    if options.self_test:
        suite = unittest.defaultTestLoader.loadTestsFromTestCase(SelfTest)
        result = unittest.TextTestRunner(verbosity=2).run(suite)
        return 0 if result.wasSuccessful() else 1
    try:
        run_flow(LocalRunner(), options)
        return 0
    except Refused as error:
        print(f'已停止：{error}', flush=True)
        return 1


class FakeRunner:
    def __init__(self, props=None, fastboot_vars=None, adb_state='device', flash_fail=None):
        self.props = props if props is not None else {
            'ro.product.device': 'haydn', 'ro.product.vendor.device': 'haydn', 'ro.build.product': 'haydn',
            'ro.boot.slot_suffix': '_a', 'ro.mi.os.version.incremental': 'OS4.0.31.0.XEOCNXM'}
        self.fastboot_vars = fastboot_vars if fastboot_vars is not None else {
            'product': 'haydn', 'unlocked': 'yes', 'current-slot': 'a',
            'partition-size:boot_a': '0xc000000', 'partition-size:boot_b': '0xc000000'}
        self.adb_state = adb_state
        self.calls = []
        self.flash_fail = flash_fail

    def run(self, command, timeout=60):
        self.calls.append(list(command))
        tool = command[0]
        args = command[1:]
        if '-s' in args:
            index = args.index('-s')
            args = args[:index] + args[index + 2:]
        if tool == 'adb':
            if args[:1] == ['get-state']:
                return (0, self.adb_state + '\n') if self.adb_state else (1, 'no devices')
            if args[:2] == ['shell', 'getprop']:
                return 0, self.props.get(args[2], '') + '\n'
            if args[:2] == ['reboot', 'bootloader']:
                return (0, '') if self.adb_state == 'device' else (1, 'no devices')
            return 1, 'unexpected adb'
        if tool == 'fastboot':
            if args[:1] == ['getvar']:
                name = args[1]
                value = self.fastboot_vars.get(name)
                if value is None:
                    return 1, f'getvar:{name} FAILED (remote: GetVar Variable Not found)\n'
                return 0, f'{name}: {value}\nFinished. Total time: 0.001s\n'
            if args[:1] == ['flash']:
                if self.flash_fail == args[1]:
                    return 1, 'FAILED (remote: flash error)\n'
                return 0, f'Sending {args[1]} OKAY\nWriting {args[1]} OKAY\nFinished.\n'
            if args[:1] == ['reboot']:
                return 0, 'Rebooting OKAY\n'
        return 127, 'unexpected command'


class SelfTest(unittest.TestCase):
    def options(self, *extra):
        return parse_args(['--image', str(HERE / 'SK-haydn-R13-SK.img'), *extra])

    def fake_image(self):
        import tempfile
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        path = Path(folder.name) / 'SK-haydn-R13-SK.img'
        with path.open('wb') as stream:
            stream.truncate(SIZE - PAGE)
            stream.seek(SIZE - PAGE)
            stream.write(MODEL_TAG)
            stream.truncate(SIZE)
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        Path(str(path) + '.sha256').write_text(f'{digest}  SK-haydn-R13-SK.img\n', encoding='ascii')
        return path, digest

    def test_check_mode_reports_device_without_writing(self):
        image, digest = self.fake_image()
        options = parse_args(['--image', str(image), '--check'])
        runner = FakeRunner()
        result = run_flow(runner, options, log=lambda *a, **k: None)
        self.assertEqual(result['digest'], digest)
        self.assertEqual(result['flashed'], [])
        self.assertFalse(any(call[0] == 'fastboot' for call in runner.calls))
        self.assertFalse(any('reboot' in call for call in runner.calls))

    def test_flash_uses_current_slot_and_checks_partition_size(self):
        image, digest = self.fake_image()
        options = parse_args(['--image', str(image), '--flash'])
        runner = FakeRunner()
        result = run_flow(runner, options, log=lambda *a, **k: None)
        self.assertEqual(result['flashed'], ['a'])
        flashes = [call for call in runner.calls if call[:2] == ['fastboot', 'flash']]
        self.assertEqual(flashes, [['fastboot', 'flash', 'boot_a', str(image)]])
        self.assertIn(['fastboot', 'getvar', 'partition-size:boot_a'], runner.calls)

    def test_current_slot_b_flashes_boot_b(self):
        image, _ = self.fake_image()
        options = parse_args(['--image', str(image), '--flash'])
        runner = FakeRunner(fastboot_vars={'product': 'haydn', 'unlocked': 'yes', 'current-slot': 'b',
                                           'partition-size:boot_a': '0xc000000', 'partition-size:boot_b': '0xc000000'})
        result = run_flow(runner, options, log=lambda *a, **k: None)
        self.assertEqual(result['flashed'], ['b'])
        self.assertEqual([c[2] for c in runner.calls if c[:2] == ['fastboot', 'flash']], ['boot_b'])

    def test_explicit_slot_overrides_current_slot(self):
        image, _ = self.fake_image()
        options = parse_args(['--image', str(image), '--flash', '--slot', 'b'])
        result = run_flow(FakeRunner(), options, log=lambda *a, **k: None)
        self.assertEqual(result['flashed'], ['b'])

    def test_both_slots_flashes_both(self):
        image, _ = self.fake_image()
        options = parse_args(['--image', str(image), '--flash', '--both-slots'])
        runner = FakeRunner()
        result = run_flow(runner, options, log=lambda *a, **k: None)
        self.assertEqual(result['flashed'], ['a', 'b'])
        names = [c[2] for c in runner.calls if c[:2] == ['fastboot', 'flash']]
        self.assertEqual(names, ['boot_a', 'boot_b'])

    def test_non_haydn_device_is_refused(self):
        image, _ = self.fake_image()
        options = parse_args(['--image', str(image), '--flash'])
        props = dict(FakeRunner().props, **{'ro.product.device': 'star', 'ro.product.vendor.device': 'star', 'ro.build.product': 'star'})
        runner = FakeRunner(props=props)
        with self.assertRaisesRegex(Refused, 'haydn'):
            run_flow(runner, options, log=lambda *a, **k: None)
        self.assertFalse(any(c[:2] == ['fastboot', 'flash'] for c in runner.calls))

    def test_other_system_versions_flash_with_a_notice(self):
        image, _ = self.fake_image()
        options = parse_args(['--image', str(image), '--flash'])
        props = dict(FakeRunner().props, **{'ro.mi.os.version.incremental': 'OS1.0.13.0.UKKCNXM'})
        runner = FakeRunner(props=props)
        said = []
        result = run_flow(runner, options, log=lambda line, **k: said.append(line))
        self.assertEqual(result['flashed'], ['a'])
        self.assertTrue(any('OS1.0.13.0.UKKCNXM' in line for line in said))

    def test_unknown_system_version_flashes_with_a_notice(self):
        image, _ = self.fake_image()
        props = dict(FakeRunner().props, **{'ro.mi.os.version.incremental': ''})
        options = parse_args(['--image', str(image), '--flash'])
        said = []
        runner = FakeRunner(props=props)
        self.assertEqual(run_flow(runner, options, log=lambda line, **k: said.append(line))['flashed'], ['a'])

    def test_locked_bootloader_is_refused(self):
        image, _ = self.fake_image()
        options = parse_args(['--image', str(image), '--flash'])
        runner = FakeRunner(fastboot_vars=dict(FakeRunner().fastboot_vars, unlocked='no'))
        with self.assertRaisesRegex(Refused, '解锁'):
            run_flow(runner, options, log=lambda *a, **k: None)
        self.assertFalse(any(c[:2] == ['fastboot', 'flash'] for c in runner.calls))

    def test_wrong_partition_size_is_refused(self):
        image, _ = self.fake_image()
        options = parse_args(['--image', str(image), '--flash'])
        runner = FakeRunner(fastboot_vars=dict(FakeRunner().fastboot_vars, **{'partition-size:boot_a': '0x10000000'}))
        with self.assertRaisesRegex(Refused, '192 MiB'):
            run_flow(runner, options, log=lambda *a, **k: None)
        self.assertFalse(any(c[:2] == ['fastboot', 'flash'] for c in runner.calls))

    def test_wrong_product_in_fastboot_is_refused(self):
        image, _ = self.fake_image()
        options = parse_args(['--image', str(image), '--flash'])
        runner = FakeRunner(fastboot_vars=dict(FakeRunner().fastboot_vars, product='star'))
        with self.assertRaisesRegex(Refused, 'haydn'):
            run_flow(runner, options, log=lambda *a, **k: None)

    def test_corrupted_image_is_refused_before_touching_device(self):
        image, _ = self.fake_image()
        with open(image, 'r+b') as stream:
            stream.seek(100)
            stream.write(b'X')
        options = parse_args(['--image', str(image), '--flash'])
        runner = FakeRunner()
        with self.assertRaisesRegex(Refused, 'sha256|SHA-256|不一致'):
            run_flow(runner, options, log=lambda *a, **k: None)
        self.assertEqual(runner.calls, [])

    def test_missing_or_wrong_tag_is_refused(self):
        image, _ = self.fake_image()
        with open(image, 'r+b') as stream:
            stream.seek(SIZE - PAGE)
            stream.write(b'X' * len(MODEL_TAG))
        sidecar = Path(str(image) + '.sha256')
        digest = sha256_file(image)
        sidecar.write_text(f'{digest}  SK-haydn-R13-SK.img\n', encoding='ascii')
        options = parse_args(['--image', str(image), '--flash'])
        with self.assertRaisesRegex(Refused, '签名'):
            run_flow(FakeRunner(), options, log=lambda *a, **k: None)

    def test_missing_sidecar_is_refused(self):
        image, _ = self.fake_image()
        Path(str(image) + '.sha256').unlink()
        options = parse_args(['--image', str(image), '--flash'])
        with self.assertRaisesRegex(Refused, '校验'):
            run_flow(FakeRunner(), options, log=lambda *a, **k: None)

    def test_flash_failure_is_reported(self):
        image, _ = self.fake_image()
        options = parse_args(['--image', str(image), '--flash'])
        runner = FakeRunner(flash_fail='boot_a')
        with self.assertRaisesRegex(Refused, 'boot_a'):
            run_flow(runner, options, log=lambda *a, **k: None)

    def test_skip_adb_flashes_on_fastboot_product_only(self):
        image, _ = self.fake_image()
        options = parse_args(['--image', str(image), '--flash', '--skip-adb'])
        runner = FakeRunner()
        self.assertEqual(run_flow(runner, options, log=lambda *a, **k: None)['flashed'], ['a'])
        self.assertFalse(any(c[0] == 'adb' for c in runner.calls))
        runner = FakeRunner(fastboot_vars=dict(FakeRunner().fastboot_vars, product='star'))
        with self.assertRaisesRegex(Refused, 'haydn'):
            run_flow(runner, options, log=lambda *a, **k: None)


if __name__ == '__main__':
    raise SystemExit(main())