//! clean v6 menu handoff. TWRP continues to own boot requests and storage setup.
use anyhow::{ensure, Context, Result};
use skyward_sys::{bcb, prop};
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant};

const DIR: &str = "/skyward/run/handoff";
const LIGHT: &str = "/sys/class/backlight/panel0-backlight/brightness";

fn signal(name: &str) -> Result<()> {
    let mut file = File::create_new(Path::new(DIR).join(name)).with_context(|| format!("create {name}"))?;
    file.write_all(b"1\n")?;
    Ok(())
}

fn await_signal(name: &str) -> Result<()> {
    let root = Path::new(DIR);
    let start = Instant::now();
    loop {
        ensure!(!root.join("cancel").try_exists()?, "handoff cancelled");
        ensure!(start.elapsed() < Duration::from_secs(12), "missing supervisor signal {name}");
        if root.join(name).metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

pub fn all_users_open() -> bool {
    matches!(prop("twrp.all.users.decrypted").as_deref(), Some("1" | "true"))
        && !matches!(prop("twrp.user.0.decrypt").as_deref(), Some("0" | "false"))
}

pub fn no_pending_work() -> Result<()> {
    for file in ["/tmp/openrecoveryscript", "/cache/recovery/openrecoveryscript", "/cache/recovery/command"] {
        match fs::metadata(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            result => ensure!(result?.len() == 0, "TWRP has pending work in {file}"),
        }
    }
    empty_request()
}

fn empty_request() -> Result<()> {
    ensure!(bcb::read(&bcb::misc())? == bcb::Bcb::default(), "nonempty boot request left to TWRP");
    Ok(())
}

fn check(state: &str) -> Result<()> {
    let usb = prop("sys.usb.config");
    ensure!(prop("init.svc.recovery").as_deref() == Some(state)
        && prop("sys.boot_completed").as_deref() != Some("1")
        && prop("ro.boot.force_normal_boot").as_deref().is_none_or(|s| matches!(s, "0" | "false"))
        && prop("sys.powerctl").is_none()
        && prop("init.svc.fastbootd").as_deref() != Some("running")
        && prop("init.svc.adbd").as_deref() == Some("running")
        && matches!(usb.as_deref(), Some("adb" | "mtp,adb" | "adb,mtp"))
        && prop("sys.usb.state") == usb, "not an idle TWRP handoff");
    if state == "stopped" {
        ensure!(prop("sys.skyward.go").as_deref() == Some("1"), "no recovery handoff requested");
    }
    no_pending_work()?;
    let owner = fs::symlink_metadata("/data/media/0")?;
    let card = fs::symlink_metadata(skyward_crypto::data::SDCARD)?;
    ensure!(skyward_crypto::data::mounted_already() && owner.is_dir() && card.is_dir()
        && (owner.dev(), owner.ino()) == (card.dev(), card.ino()), "TWRP storage changed");
    for name in ["twrp.user.0.decrypt", "twrp.all.users.decrypted"] {
        ensure!(!matches!(prop(name).as_deref(), Some("0" | "false")), "TWRP reports locked storage");
    }
    Ok(())
}

pub fn begin(cfg: &skyward_config::DeviceConfig) -> Result<()> {
    eprintln!("haydn-sk-handoff-v3: starting with existing TWRP services");
    ensure!(cfg.device.codename == "haydn" && (cfg.display.width, cfg.display.height, cfg.display.density) == (1080, 2400, 440),
        "unexpected haydn profile");
    ensure!(cfg.device.ab && cfg.touch.writes.is_empty() && cfg.modules.load.is_empty() && cfg.services.is_empty()
        && cfg.haptics.is_none() && cfg.wlan.is_none() && cfg.update.is_none(), "unexpected hardware setup");
    ensure!(Path::new(DIR).is_dir() && Path::new("/tmp/recovery.log").is_file(), "no TWRP supervisor");
    let current = crate::booted_slot()?;
    ensure!(prop("ro.boot.slot_suffix").as_deref() == Some(current.suffix()), "inconsistent booted slot");
    check("running")
}

fn brightness() -> Result<u32> {
    Ok(fs::read_to_string(LIGHT)?.trim().parse()?)
}

/// The supervisor rechecks the idle page before asking init to stop TWRP.
pub fn request_display() -> Result<u32> {
    check("running")?;
    let original = brightness()?;
    ensure!(original > 0, "TWRP display is asleep");
    eprintln!("haydn-sk-handoff-v3: home-rendered");
    signal("prepared")?;
    await_signal("display")?;
    check("stopped")?;
    Ok(original)
}

pub fn relight(original: u32) -> Result<()> {
    if brightness()? == 0 {
        fs::write(LIGHT, original.to_string())?;
        ensure!(brightness()? > 0, "panel backlight stayed off");
    }
    Ok(())
}

/// No input dispatch, job or settings write until the watchdog has stopped
/// timing startup and acknowledged the two verified flips.
pub fn ready() -> Result<()> {
    check("stopped")?;
    ensure!(brightness()? > 0, "no backlight after display commit");
    signal("ready")?;
    await_signal("active")?;
    check("stopped")?;
    eprintln!("haydn-sk-handoff-v3: active");
    Ok(())
}
