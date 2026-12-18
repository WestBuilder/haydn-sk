//! Entry point restricted to the haydn recovery menu. No Android boot jobs.
use anyhow::{ensure, Result};
use skyward_config::{ramdisk, DeviceConfig};
use skyward_sys::{bcb, prop};
use std::{fs, path::Path, os::unix::fs::MetadataExt};

use std::os::unix::fs::FileExt;

// Save the whole message so a substituted job cannot be erased on reboot.
pub(crate) type MenuRecord = [u8; 2048];
const ONCE: &[u8] = b"bootonce-bootloader";

fn read_record(file: &fs::File) -> Result<MenuRecord> {
    let mut raw = [0; 2048];
    file.read_exact_at(&mut raw, 0)?;
    Ok(raw)
}

fn direct_request(raw: &MenuRecord) -> Result<bcb::Bcb> {
    let request = bcb::Bcb::parse(raw)?;
    // Only the complete record observed on haydn. Its origin is unknown.
    if raw.starts_with(ONCE) && raw[ONCE.len()..].iter().all(|&b| b == 0) {
        return Ok(request);
    }
    // A bootloader may leave bytes from a longer command after its NUL.
    // BCB parsing ignores them. Permit this only for the ordinary menu request.
    let command = &raw[..32];
    let command_end = command.iter().position(|&b| b == 0);
    ensure!(command_end.is_some(), "unterminated menu command");
    let recovery = &raw[64..832];
    ensure!(recovery.iter().position(|&b| b == 0).is_some_and(|end|
        recovery[end..].iter().all(|&b| b == 0)), "ambiguous recovery message");
    if request.command != "boot-recovery" {
        let end = command_end.unwrap();
        ensure!(command[end..].iter().all(|&b| b == 0), "ambiguous menu command");
    }
    ensure!(raw[64] != b'\n', "ambiguous recovery arguments");
    crate::check_menu(&request)?;
    Ok(request)
}

fn read_menu() -> Result<MenuRecord> {
    for path in ["/tmp/openrecoveryscript", "/cache/recovery/openrecoveryscript", "/cache/recovery/command"] {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind()==std::io::ErrorKind::NotFound => (),
            result => {let m=result?; ensure!(m.is_file() && m.len()==0, "recovery job pending")},
        }
    }
    let raw = read_record(&fs::File::open(bcb::misc())?)?;
    direct_request(&raw)?;
    Ok(raw)
}

pub(crate) fn prepare_menu() -> Result<()> {
    ensure!(prop("init.svc.sk_prepare").as_deref() == Some("running")
        && matches!(prop("init.svc.recovery").as_deref(), None | Some("stopped")),
        "outside recovery preparation");
    recovery_environment()?;
    read_menu().map(|_| ())
}

pub(crate) fn menu() -> Result<MenuRecord> {
    ensure!(prop("init.svc.recovery").as_deref() == Some("running")
        && prop("twrp.modules.loaded").as_deref() == Some("true"), "recovery is not ready");
    recovery_environment()?;
    read_menu()
}

fn recovery_environment() -> Result<()> {
    ensure!(prop("ro.product.system.device").as_deref() == Some("haydn")
        && prop("ro.hardware").as_deref() == Some("qcom")
        && prop("ro.boot.slot_suffix").as_deref() == Some(crate::booted_slot()?.suffix())
        && matches!(prop("ro.boot.force_normal_boot").as_deref(), None | Some("0" | "false"))
        && matches!(prop("ro.bootmode").as_deref(), None | Some("recovery" | "unknown"))
        && matches!(prop("sys.boot_completed").as_deref(), None | Some("0"))
        && matches!(prop("init.svc.fastbootd").as_deref(), None | Some("stopped"))
        && prop("sys.powerctl").is_none(), "not a haydn recovery menu");
    Ok(())
}

// The recovery ramdisk launcher creates these private directories before
// requesting a single start. An unavailable trace never blocks the UI.
static FRAME_TRACE: std::sync::OnceLock<fs::File> = std::sync::OnceLock::new();

fn open_frame_trace() {
    use std::os::unix::fs::OpenOptionsExt;
    if !matches!(prop("ro.boot.force_normal_boot").as_deref(), None | Some("0" | "false"))
        || !matches!(prop("sys.boot_completed").as_deref(), None | Some("0"))
        || prop("twrp.modules.loaded").as_deref() != Some("true")
        || !["/skyward", "/skyward/run"].iter().all(|p| fs::symlink_metadata(p).is_ok_and(|s| s.is_dir())) {
        return;
    }
    if let Ok(file) = fs::OpenOptions::new().create_new(true).append(true).mode(0o600)
        .open("/skyward/run/frame-stages") {
        let _ = FRAME_TRACE.set(file);
    }
}

pub(crate) fn frame_stage(record: &'static [u8]) {
    use std::io::Write;
    if let Some(mut file) = FRAME_TRACE.get() { let _ = file.write_all(record); }
}

// Only the empty initial property can be a publication race. Do not wait
// on stopped/restarting, retry menu(), or relax any of its checks.
fn initial_service_ready(mut state: impl FnMut() -> Option<String>, mut pause: impl FnMut()) -> bool {
    for tick in 0..=20 {
        match state().as_deref() {
            Some("running") => return true,
            None | Some("") if tick < 20 => pause(),
            _ => return false,
        }
    }
    false
}

/// The DRM node can exist before the connector is ready. Only retry the
/// two known pre-commit discovery errors. A failed commit must never be replayed.
pub(crate) fn wait_panel<T, E: std::fmt::Display>(
    mut attempt: impl FnMut() -> std::result::Result<T,E>, mut pause: impl FnMut(),
) -> std::result::Result<T,E> {
    for _ in 0..30 {
        match attempt() {
            Err(e) if matches!(e.to_string().as_str(),
                "no connected built-in panel" | "the panel reports no preferred mode") => pause(),
            result => return result,
        }
    }
    attempt()
}

pub fn start() -> Result<()> {
    open_frame_trace();
    frame_stage(b"config\n");
    let result = start_checked();
    if result.is_err() { frame_stage(b"error\n"); }
    result
}

fn start_checked() -> Result<()> {
    let root = Path::new("/");
    let cfg = DeviceConfig::load(root.join(ramdisk::CONFIG))?;
    ensure!(cfg.device.codename == "haydn" && cfg.device.ab
        && (cfg.display.width,cfg.display.height,cfg.display.density)==(1080,2400,440)
        && cfg.modules.load.is_empty() && cfg.touch.writes.is_empty() && cfg.services.is_empty()
        && cfg.haptics.is_none() && cfg.wlan.is_none() && cfg.update.is_none(), "wrong device profile");
    frame_stage(b"config-ok\n");
    ensure!(initial_service_ready(|| prop("init.svc.recovery"),
        || std::thread::sleep(std::time::Duration::from_millis(50))), "recovery service not ready");
    frame_stage(b"service-ready\n");
    let original=menu()?;
    frame_stage(b"menu-ready\n");
    skyward_sys::direct_optional_log();
    let _ = skyward_sys::keep_log(Path::new(skyward_sys::LOG));
    crate::ui::run_direct(&cfg, &root.join(ramdisk::FONT), &root.join(ramdisk::MONO), original)
}

/// Only on an explicit System action. Preserve status, stage and reserved bytes.
pub fn finish_menu(original: &MenuRecord) -> Result<()> {
    let current = menu()?;
    if current == [0; 2048] { return Ok(()); }
    ensure!(&current == original, "recovery request changed");
    let request = direct_request(&current)?;
    if request.command.is_empty() {
        ensure!(read_record(&fs::File::open(bcb::misc())?)? == current, "recovery request changed");
        return Ok(());
    }
    ensure!(matches!(request.command.as_str(), "boot-recovery" | "bootonce-bootloader"), "not a menu");
    let file = fs::OpenOptions::new().read(true).write(true).open(bcb::misc())?;
    ensure!(read_record(&file)? == current, "recovery request changed");
    let mut next = current;
    next[..32].fill(0);
    next[64..832].fill(0);
    let end = if current[64] == 0 { 32 } else { 832 };
    file.write_all_at(&next[..end], 0)?;
    file.sync_all()?;
    ensure!(read_record(&file)? == next, "recovery menu readback failed");
    Ok(())
}

pub fn owner_mounted() -> bool {
    let Ok(owner)=fs::symlink_metadata("/data/media/0") else {return false};
    let Ok(card)=fs::symlink_metadata(skyward_crypto::data::SDCARD) else {return false};
    skyward_crypto::data::mounted_already() && owner.is_dir() && card.is_dir()
        && (owner.dev(),owner.ino())==(card.dev(),card.ino())
}

pub fn plain_owner_mounted() -> bool {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
    const GET_POLICY: libc::Ioctl = 0xc009_6616u32 as libc::Ioctl;
    let options = || {
        let mut options = fs::OpenOptions::new();
        options.read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
        options
    };
    let Ok(root) = options().open("/data") else { return false };
    let Ok(volume) = root.metadata() else { return false };
    let Ok(block) = fs::metadata("/dev/block/bootdevice/by-name/userdata") else { return false };
    let mut filesystem = std::mem::MaybeUninit::<libc::statfs>::uninit();
    if !block.file_type().is_block_device() || volume.dev() != block.rdev()
        || unsafe { libc::fstatfs(root.as_raw_fd(), filesystem.as_mut_ptr()) } != 0 {
        return false;
    }
    let filesystem = unsafe { filesystem.assume_init() };
    if filesystem.f_type != 0xf2f52010 || filesystem.f_flags as u64 & libc::ST_RDONLY as u64 == 0 {
        return false;
    }
    for name in [c"media", c"system_ce", c"misc_ce"] {
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let parent = unsafe { libc::openat(root.as_raw_fd(), name.as_ptr(), flags) };
        if parent < 0 { return false; }
        use std::os::fd::FromRawFd;
        let parent = unsafe { fs::File::from_raw_fd(parent) };
        if !parent.metadata().is_ok_and(|metadata| metadata.dev() == volume.dev()) { return false; }
        let owner = unsafe { libc::openat(parent.as_raw_fd(), c"0".as_ptr(), flags) };
        if owner < 0 { return false; }
        let owner = unsafe { fs::File::from_raw_fd(owner) };
        if !owner.metadata().is_ok_and(|metadata| metadata.dev() == volume.dev()) { return false; }
        let mut policy = [0u8; 32];
        policy[..8].copy_from_slice(&24u64.to_ne_bytes());
        if unsafe { libc::ioctl(owner.as_raw_fd(), GET_POLICY, policy.as_mut_ptr()) } == 0
            || std::io::Error::last_os_error().raw_os_error() != Some(libc::ENODATA) {
            return false;
        }
    }
    owner_mounted()
}
