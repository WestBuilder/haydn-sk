//! SKD5 backend driven by the Rust decryption path.
use anyhow::Result;
use skyward_crypto::data::{self, Closed};
use skyward_crypto::user::Lock;
use std::io::{Read, Write};

const OPEN: u8 = b'O';
const RETRY: u8 = b'R';
const ERROR: u8 = b'E';
const PIN: u8 = b'P';
const PASSWORD: u8 = b'N';
const PATTERN: u8 = b'G';

fn log(message: &str) {
    use std::io::Write as _;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/skyward/run/sk-helper.log")
    {
        let _ = writeln!(file, "{message}");
    }
}

fn send(state: u8) -> bool {
    let frame = [b'S', b'K', b'D', b'5', state];
    let mut out = std::io::stdout().lock();
    out.write_all(&frame).is_ok() && out.flush().is_ok()
}

fn read_exact(buffer: &mut [u8]) -> bool {
    std::io::stdin().read_exact(buffer).is_ok()
}

fn mode_for_lock(lock: i32) -> u8 {
    match lock {
        Lock::PATTERN => PATTERN,
        Lock::PIN => PIN,
        Lock::PASSWORD => PASSWORD,
        _ => PASSWORD,
    }
}

fn mount_plain() -> Result<()> {
    use std::path::Path;
    let entries = skyward_block::fstab::read("/data")?;
    let entry = entries
        .iter()
        .find(|entry| entry.filesystem == "f2fs")
        .or_else(|| entries.first())
        .ok_or_else(|| anyhow::anyhow!("the phone's table has no data entry"))?;
    let device = skyward_block::fstab::device(entry)?;
    skyward_block::mount::mount(Path::new(&device), Path::new("/data"), &entry.filesystem, &entry.options)?;
    let card = Path::new("/sdcard");
    if !skyward_block::mount::is_mount_point(card).unwrap_or(false) {
        if let Err(error) = skyward_block::mount::bind(Path::new("/data/media/0"), card) {
            let _ = skyward_block::mount::umount(Path::new("/data"));
            return Err(error.into());
        }
    }
    if crate::sk_direct::plain_owner_mounted() {
        return Ok(());
    }
    let _ = skyward_block::mount::umount(card);
    let _ = skyward_block::mount::umount(Path::new("/data"));
    anyhow::bail!("the raw data partition is not a plain unlocked layout");
}

fn run_session() -> Result<()> {
    crate::ensure_installed_version_for_keys()?;
    let binder = skyward_binder::driver::Binder::open()?;
    let service = skyward_crypto::keymint::KeyMint::open(&binder)?;
    let opening = match data::open_without_credential(&service) {
        Ok(opening) => opening,
        Err(error) => {
            log(&format!("encrypted open failed: {error:#}"));
            if !data::mounted_already() && mount_plain().is_ok() {
                log("mounted plain data fallback");
                if crate::sk_direct::plain_owner_mounted() {
                    send(b'U');
                    return Ok(());
                }
            }
            return Err(error);
        }
    };
    if opening.closed.is_empty() {
        if crate::sk_direct::owner_mounted() {
            send(OPEN);
            return Ok(());
        }
        if crate::sk_direct::plain_owner_mounted() {
            send(b'U');
            return Ok(());
        }
        anyhow::bail!("the owner's files did not open");
    }
    enum Owner {
        Locked(i32),
        None,
    }
    let owner = opening
        .closed
        .iter()
        .find(|user| user.user == 0 && !user.made_up)
        .map(|user| Owner::Locked(user.lock))
        .unwrap_or(Owner::None);
    let lock = match owner {
        Owner::Locked(lock) if lock != Lock::NONE => lock,
        _ => anyhow::bail!("the owner's files stay closed without a screen lock type"),
    };
    if !send(mode_for_lock(lock)) {
        return Ok(());
    }
    let mut closed: Vec<Closed> = opening.closed;
    loop {
        let mut header = [0u8; 2];
        if !read_exact(&mut header) {
            return Ok(());
        }
        let length = usize::from(u16::from_be_bytes(header));
        if length == 0 || length > 256 {
            if !send(RETRY) {
                return Ok(());
            }
            continue;
        }
        let mut code = vec![0u8; length];
        if !read_exact(&mut code) {
            return Ok(());
        }
        let valid = !code.contains(&0) && code.as_slice() != b"!";
        if !valid {
            if !send(RETRY) {
                return Ok(());
            }
            continue;
        }
        match data::unlock(&service, &closed, 0, &code) {
            Ok(rest) => {
                log(&format!("unlock accepted, {} users still closed", rest.len()));
                closed = rest;
                if crate::sk_direct::owner_mounted() {
                    send(OPEN);
                    return Ok(());
                }
                if !send(RETRY) {
                    return Ok(());
                }
            }
            Err(error) => {
                log(&format!("unlock rejected: {error:#}"));
                if !send(RETRY) {
                    return Ok(());
                }
            }
        }
    }
}

pub fn run() -> Result<()> {
    let mut probe = [0u8; 2];
    if !read_exact(&mut probe) || probe != [0, 0] {
        let _ = send(ERROR);
        return Ok(());
    }
    match run_session() {
        Ok(()) => Ok(()),
        Err(error) => {
            log(&format!("session failed: {error:#}"));
            let _ = send(ERROR);
            Ok(())
        }
    }
}