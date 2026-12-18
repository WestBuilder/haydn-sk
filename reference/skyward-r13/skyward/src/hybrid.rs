//! Inspect boot read-only. Saving a backup only copies the measured boot of
//! the requested slot; it never writes to any partition.
use crate::hybrid_image::{self as image, SIZE};
use anyhow::{bail, ensure, Context, Result};
use skyward_ui::app::{BackupAccess, HybridOp, HybridReport, ImageState, LocalFile};
use skyward_vab::Slot;
use skyward_sys::prop;
use std::{fs::{self, File, OpenOptions}, io::Write, os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt}, os::fd::AsRawFd, path::{Path,PathBuf}, sync::mpsc};

const OWNER: &str = "/data/media/0";
fn backup(slot: Slot) -> String { format!("original-clean-v6-boot{}.img",slot.suffix()) }
pub(super) fn slot_now() -> Result<Slot> {
    let slot = crate::booted_slot().context("内核未确认当前槽位")?;
    ensure!(prop("ro.boot.slot_suffix").as_deref() == Some(slot.suffix()), "当前槽位信息冲突");
    ensure!(["ro.product.device", "ro.product.vendor.device", "ro.build.product"].iter().any(|p| prop(p).as_deref()==Some("haydn")), "未确认 haydn 机型");
    Ok(slot)
}
fn partition(base:&str, slot:Slot, len:usize) -> Result<File> {
    partition_open(base, slot, len, false)
}
pub(super) fn partition_read(base:&str, slot:Slot, len:usize) -> Result<File> {
    partition_open(base, slot, len, false)
}
pub(super) fn partition_write(base:&str, slot:Slot, len:usize) -> Result<File> {
    partition_open(base, slot, len, true)
}
fn partition_open(base:&str, slot:Slot, len:usize, write:bool) -> Result<File> {
    let name=format!("{base}{}",slot.suffix());
    let path=fs::canonicalize(Path::new(skyward_block::BY_NAME).join(&name))?;
    ensure!(path.starts_with("/dev/block") && path.symlink_metadata()?.file_type().is_block_device(), "{name} 并非块设备");
    let id=skyward_block::devnum(&path)?;
    let uevent=fs::read_to_string(format!("/sys/dev/block/{}:{}/uevent",id.0,id.1))?;
    ensure!(uevent.lines().any(|l| l.strip_prefix("PARTNAME=")==Some(name.as_str())),"{name} 分区身份不符");
    ensure!(skyward_block::size_bytes(&path)? == len as u64, "{name} 分区大小不符");
    let file=OpenOptions::new().read(true).write(write).custom_flags(libc::O_NOFOLLOW).open(&path)?;
    let m=file.metadata()?;
    ensure!(m.file_type().is_block_device() && m.rdev()==libc::makedev(id.0, id.1), "分区设备已变化");
    Ok(file)
}
// A bind mount can have a different read-only flag from /data or /sdcard.
// Always query the handle that will actually be used for creation.
fn mount_access(dir: &File) -> BackupAccess {
    let mut info: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatvfs(dir.as_raw_fd(), &mut info) } != 0 {
        BackupAccess::Unknown
    } else if info.f_flag & libc::ST_RDONLY != 0 {
        BackupAccess::ReadOnly
    } else {
        BackupAccess::Writable
    }
}

fn require_writable(dir: &File) -> Result<()> {
    match mount_access(dir) {
        BackupAccess::Writable => Ok(()),
        BackupAccess::ReadOnly => bail!("备份目录只读，无法新建备份"),
        BackupAccess::Unknown => bail!("无法确认备份目录可写，已停止备份"),
    }
}

fn local_dir(create:bool) -> Result<(Option<File>, BackupAccess)> {
    ensure!(skyward_crypto::data::mounted_already(),"请先解密并挂载 data");
    let open = |path: &Path| OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(path);
    let parent = open(Path::new(OWNER))?;
    let owner = parent.metadata()?;
    let card=fs::symlink_metadata(skyward_crypto::data::SDCARD)?;
    ensure!(owner.is_dir() && card.is_dir() && (owner.dev(),owner.ino())==(card.dev(),card.ino()),"主用户存储未就绪");
    let path = location(&parent, "SK-Hybrid");
    let dir = match open(&path) {
        Ok(dir) => dir,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if !create { return Ok((None, mount_access(&parent))); }
            require_writable(&parent)?;
            fs::create_dir(&path)?;
            open(&path)?
        }
        Err(e) => return Err(e.into()),
    };
    ensure!(dir.metadata()?.dev()==owner.dev(), "镜像目录不在内部存储");
    let access = mount_access(&dir);
    ensure!(!create || access == BackupAccess::Writable, "备份目录只读或无法确认可写，已停止备份");
    Ok((Some(dir), access))
}
fn location(dir:&File, file:&str) -> PathBuf { PathBuf::from(format!("/proc/self/fd/{}/{file}",dir.as_raw_fd())) }
fn local_file(dir:&File, name:&str) -> Result<File> {
    let f=OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW|libc::O_NONBLOCK).open(location(dir,name))?;
    let m=f.metadata()?;
    ensure!(m.is_file() && m.len()==SIZE as u64 && m.nlink()==1 && m.dev()==dir.metadata()?.dev(),"文件类型或长度不符");
    Ok(f)
}
fn verified_backup(dir: &File, name: &str, expected: &str) -> Result<bool> {
    let mut file = local_file(dir, name)?;
    Ok(image::read_hash(&mut file, SIZE)? == expected)
}

fn save_original(name: &str, bytes: &[u8], expected: &str) -> Result<()> {
    ensure!(bytes.len() == SIZE && image::digest(bytes) == expected, "原版 boot 已变化");
    let dir=local_dir(true)?.0.context("无法创建备份目录")?;
    ensure!(skyward_block::mount::space(&location(&dir, "."))?.available >= SIZE as u64 + (8<<20), "空间不足，请预留 200 MiB");
    let temp_name = format!(".{name}.{}.partial", std::process::id());
    let temp = location(&dir, &temp_name);
    require_writable(&dir)?;
    let mut f=OpenOptions::new().read(true).write(true).create_new(true).custom_flags(libc::O_NOFOLLOW).mode(0o600).open(&temp)?;
    let result=(|| -> Result<()> {
        f.write_all(bytes)?;
        f.sync_all()?;
        skyward_block::drop_cache(&f)?;
        ensure!(image::read_hash(&mut f,SIZE)?==expected, "原版备份校验失败");
        ensure!(f.metadata()?.ino()==fs::symlink_metadata(&temp)?.ino(),"临时文件已变化");
        // Publish under one name, without an intermediate nlink == 2.
        let from = std::ffi::CString::new(temp_name.as_bytes())?;
        let to = std::ffi::CString::new(name)?;
        require_writable(&dir)?;
        let fd = dir.as_raw_fd();
        // SAFETY: both generated basenames and the directory FD outlive this call.
        if unsafe { libc::renameat2(fd, from.as_ptr(), fd, to.as_ptr(), libc::RENAME_NOREPLACE as libc::c_uint) } != 0 {
            return Err(std::io::Error::last_os_error()).context("无法原子保存备份，已有文件保持不变");
        }
        Ok(())
    })();
    if fs::symlink_metadata(&temp).is_ok_and(|m| m.ino()==f.metadata().map_or(0,|v|v.ino())) { fs::remove_file(&temp)?; }
    result?;
    dir.sync_all()?;
    ensure!(verified_backup(&dir,name,expected)?,"备份重新打开后校验失败");
    Ok(())
}
#[path = "model_version.rs"]
mod model_version;

fn version(slot: Slot, kind: ImageState) -> model_version::Check {
    use ImageState::*;
    let reference = match kind {
        StockOs1 => Some(model_version::OS1),
        Stock | SharedOs4 | StockV7 | Test4 | Test5 | Test5V7 | Haydn => Some(model_version::OS4),
        _ => None,
    };
    let parts = skyward_vab::mounted_partitions(slot).unwrap_or_default();
    model_version::inspect(slot.suffix(), parts.iter().map(|p| (p.partition.as_str(), p.mount_point.as_path())), reference)
}
pub type Reply = Result<HybridReport,String>;

// The filename is only a lookup hint. A valid backup must match the full
// measured digest of the saved boot. Known originals use their published
// digest; any other 192 MiB boot (stock, TWRP, SK or unknown) is saved under
// the digest measured during inspection.
fn direct_backup(slot: Slot, kind: ImageState, sha: &str) -> Option<(String, String)> {
    use ImageState::*;
    let sha = match kind {
        Stock | SharedOs4 | StockV7 | StockOs1 => image::stock_digest(kind)?.to_string(),
        Other | Skkk if sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()) => sha.to_string(),
        _ => return None,
    };
    Some((format!("original-{}-boot{}.img", &sha[..16], slot.suffix()), sha))
}

// A damaged canonical backup must stay visible even if a valid test4 copy
// exists. The fallback can only stand in for a missing shared-OS4 original.
fn find_backup(slot: Slot, kind: ImageState, sha: &str, mut check: impl FnMut(&str, &str) -> LocalFile) -> (LocalFile, Option<String>) {
    let Some((name, expected)) = direct_backup(slot, kind, sha) else { return (LocalFile::Unavailable, None) };
    let state = check(&name, &expected);
    if state == LocalFile::Missing && expected == image::STOCK {
        let old = backup(slot);
        if check(&old, &expected) == LocalFile::Valid { return (LocalFile::Valid, Some(old)); }
    }
    (state, (state == LocalFile::Valid).then_some(name))
}

// Only report whether a verified file exists. Never select a restoration
// target or assume this system was originally using any particular boot.
fn backup_status(slot: Slot, kind: ImageState, sha: &str, mut check: impl FnMut(&str, &str) -> LocalFile) -> LocalFile {
    use ImageState::*;
    use LocalFile::*;
    if !matches!(kind, Haydn | Test4 | Test5 | Test5V7) {
        return find_backup(slot, kind, sha, check).0;
    }
    let mut status = Missing;
    for stock in [SharedOs4, StockV7, StockOs1] {
        let Some((name, sha)) = direct_backup(slot, stock, "") else { return Unavailable };
        let mut state = check(&name, &sha);
        if state == Missing && sha == image::STOCK {
            state = check(&backup(slot), &sha);
        }
        match state {
            Valid => return Valid,
            Invalid => status = Invalid,
            Unavailable if status == Missing => status = Unavailable,
            _ => (),
        }
    }
    status
}

fn disk_status(dir: &File, name: &str, sha: &str) -> LocalFile {
    match fs::symlink_metadata(location(dir, name)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => LocalFile::Missing,
        Ok(_) if verified_backup(dir, name, sha).unwrap_or(false) => LocalFile::Valid,
        _ => LocalFile::Invalid,
    }
}

fn direct_status(slot: Slot, kind: ImageState, sha: &str) -> (LocalFile, BackupAccess, LocalFile) {
    let (dir, access) = match local_dir(false) {
        Ok(result) => result,
        Err(_) => return (LocalFile::Unavailable, BackupAccess::Unknown, LocalFile::Unavailable),
    };
    let check = |name: &str, sha: &str| dir.as_ref().map_or(LocalFile::Missing, |d| disk_status(d, name, sha));
    let backup = backup_status(slot, kind, sha, check);
    (backup, access, LocalFile::Unavailable)
}

fn direct_request(op: HybridOp, _expected: Option<&HybridReport>) -> bool {
    matches!(op, HybridOp::Inspect | HybridOp::Backup)
}

fn direct_read(op: HybridOp, expected: Option<HybridReport>) -> Result<HybridReport> {
    ensure!(direct_request(op, expected.as_ref()), "未验证的版本禁止安装和恢复");
    let slot = slot_now()?;
    let mut current = partition("boot", slot, SIZE)?;
    let before = image::read_image(&mut current)?;
    let (legacy, sha) = image::classify(&before);
    // A signed record identifies the installed build, but grants no write access.
    let kind = image::candidate(&before).unwrap_or_else(|| image::direct_kind(legacy, &sha));
    let (backup, backup_access, package) = direct_status(slot, kind, &sha);
    let check = version(slot, kind);
    let version = check.version;
    use model_version::State;
    let blocked = Some(match check.state {
        State::Changed => "系统与镜像参考版本不符，已阻止安装和恢复。",
        State::Conflict => "当前槽的系统版本记录有冲突，已阻止安装和恢复。",
        State::Unknown => "当前槽版本未确认，已阻止安装和恢复。",
        State::Known => "版本已识别，尚未验证常驻启动。安装和恢复暂不可用。",
    }.into());
    let fresh = HybridReport { slot, version, image: kind, sha, backup, backup_access, package, blocked };
    if op == HybridOp::Inspect { return Ok(fresh) }
    ensure!(expected.as_ref() == Some(&fresh) && fresh.allows_in(op, true, crate::sk_direct::owner_mounted()), "状态已变化，请重新检测");
    ensure!(op == HybridOp::Backup, "仅允许备份当前 boot");
    let (name, expected_sha) = direct_backup(slot, kind, &fresh.sha).context("未确认当前 boot")?;
    ensure!(fresh.sha == expected_sha && slot_now()? == slot
        && image::read_hash(&mut current, SIZE)? == expected_sha, "当前 boot 已变化");
    save_original(&name, &before, &expected_sha)?;
    Ok(HybridReport { backup: LocalFile::Valid, ..fresh })
}

/// Reject unverified writes before spawning a worker or opening any files.
pub fn run_direct(op: HybridOp, expected: Option<HybridReport>) -> Result<mpsc::Receiver<Reply>> {
    ensure!(direct_request(op, expected.as_ref()), "未验证的版本禁止安装和恢复");
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().name("hybrid-direct".into()).spawn(move || {
        let _ = tx.send(direct_read(op, expected).map_err(|e| format!("{e:#}")));
    })?;
    Ok(rx)
}

pub fn start(op:HybridOp, expected:Option<HybridReport>) -> Result<mpsc::Receiver<Reply>> {
    run_direct(op, expected)
}

#[cfg(test)]
mod direct_tests {
    use super::*;

    #[test]
    fn direct_rejects_writes_before_starting_a_worker() {
        for op in [HybridOp::Install, HybridOp::Restore] {
            assert!(run_direct(op, None).is_err());
            assert!(direct_read(op, None).is_err());
        }
    }

    #[test]
    fn original_lookup_separates_slots_and_kernels() {
        use ImageState::*;
        let mut names = std::collections::HashSet::new();
        let generic = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
        for slot in [Slot::A, Slot::B] {
            for kind in [SharedOs4, StockV7, StockOs1] {
                let (name, sha) = direct_backup(slot, kind, "").unwrap();
                assert!(names.insert(name));
                assert_eq!(Some(sha.as_str()), image::stock_digest(kind));
            }
            // The backup filename is keyed by slot and measured digest, so the
            // same bytes classified as Other or Skkk map to one verified file.
            let generic_a = direct_backup(slot, Other, generic).unwrap();
            let generic_b = direct_backup(slot, Skkk, generic).unwrap();
            assert_eq!(generic_a, generic_b);
            assert_eq!(generic_a.1, generic);
            assert!(generic_a.0.contains(&generic[..16]) && generic_a.0.contains(slot.suffix()));
            names.insert(generic_a.0);
            for kind in [Other, Skkk] {
                assert!(direct_backup(slot, kind, "short").is_none());
                assert!(direct_backup(slot, kind, &"zz".repeat(32)).is_none());
            }
            for kind in [Test4, Test5, Test5V7, Haydn] { assert!(direct_backup(slot, kind, generic).is_none()); }
        }
        assert_eq!(names.len(), 8);
    }

    #[test]
    fn damaged_canonical_file_never_falls_back_to_legacy_or_another_slot() {
        use ImageState::*;
        use LocalFile::*;
        let slot = Slot::B;
        let name = direct_backup(slot, SharedOs4, "").unwrap().0;
        let old = backup(slot);
        for state in [Valid, Invalid, Unavailable, Missing] {
            let (found, source) = find_backup(slot, SharedOs4, "", |n, sha| {
                assert_eq!(sha, image::STOCK);
                if n == name { return state; }
                assert_eq!(state, Missing);
                assert_eq!(n, old);
                Valid
            });
            assert_eq!(found, if state == Missing { Valid } else { state });
            assert_eq!(source.as_deref(), match state {
                Valid => Some(name.as_str()), Missing => Some(old.as_str()), _ => None,
            });
        }
        for kind in [StockOs1, StockV7] {
            assert_eq!(find_backup(slot, kind, "", |n, sha| {
                assert_ne!(n, old); assert_ne!(sha, image::STOCK); Missing
            }), (Missing, None));
        }
    }

    #[test]
    fn generic_boot_backup_is_keyed_by_full_measured_digest() {
        use ImageState::*;
        use LocalFile::*;
        let sha = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
        let slot = Slot::A;
        let (name, _) = direct_backup(slot, Other, sha).unwrap();
        for kind in [Other, Skkk] {
            let (found, source) = find_backup(slot, kind, sha, |n, expected| {
                assert_eq!(expected, sha);
                if n == name { Valid } else { Missing }
            });
            assert_eq!((found, source.as_deref()), (Valid, Some(name.as_str())));
            assert_eq!(backup_status(slot, kind, sha, |n, expected| if n == name && expected == sha { Valid } else { Missing }), Valid);
            assert_eq!(backup_status(Slot::B, kind, sha, |n, expected| if n == name && expected == sha { Valid } else { Missing }), Missing);
            let other = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
            let (_, source) = find_backup(slot, kind, other, |n, expected| if n == name && expected == other { Valid } else { Missing });
            assert_eq!(source, None);
        }
        let (name_b, _) = direct_backup(Slot::B, Skkk, sha).unwrap();
        assert_eq!(backup_status(Slot::B, Skkk, sha, |n, expected| if n == name_b && expected == sha { Invalid } else { Missing }), Invalid);
    }

    #[test]
    fn installed_sk_reports_known_backups_only_for_the_requested_slot() {
        use ImageState::*;
        use LocalFile::*;
        for installed in [Haydn, Test4, Test5, Test5V7] {
            for slot in [Slot::A, Slot::B] {
                let other = if slot == Slot::A { Slot::B } else { Slot::A };
                for stock in [SharedOs4, StockV7, StockOs1] {
                    let (name, expected) = direct_backup(slot, stock, "").unwrap();
                    let check = |n: &str, sha: &str| if n == name && sha == expected { Valid } else { Missing };
                    assert_eq!(backup_status(slot, installed, "", check), Valid);
                    assert_eq!(backup_status(other, installed, "", check), Missing);
                    assert!(direct_backup(slot, installed, "").is_none());
                }
            }
        }
    }

    #[test]
    fn installed_sk_checks_legacy_only_if_canonical_is_absent() {
        use ImageState::*;
        use LocalFile::*;
        let slot = Slot::A;
        for canonical in [Missing, Invalid, Unavailable] {
            let result = backup_status(slot, Haydn, "", |n, sha| {
                if sha != image::STOCK { return Missing; }
                if n == backup(slot) { assert_eq!(canonical, Missing); Valid } else { canonical }
            });
            assert_eq!(result, if canonical == Missing { Valid } else { canonical });
        }
        assert_eq!(backup_status(slot, Haydn, "", |n, _| if n == backup(slot) { Invalid } else { Missing }), Invalid);
    }

    #[test]
    fn backup_presence_never_selects_an_original_or_changes_unknown_boot_status() {
        use ImageState::*;
        use LocalFile::*;
        assert_eq!(backup_status(Slot::B, Haydn, "", |_, _| Valid), Valid);
        assert_eq!(find_backup(Slot::B, Haydn, "", |_, _| Valid), (Unavailable, None));
        assert_eq!(backup_status(Slot::B, Other, "", |_, _| panic!()), Unavailable);
        assert_eq!(backup_status(Slot::B, Skkk, "", |_, _| panic!()), Unavailable);
        assert_eq!(backup_status(Slot::B, StockOs1, "", |_, sha| {
            assert_eq!(sha, image::STOCK_OS1); Missing
        }), Missing);
    }

    #[test]
    fn no_signed_image_identifies_the_original() {
        for slot in [Slot::A, Slot::B] {
            assert_eq!(find_backup(slot, ImageState::Haydn, "", |_, _| panic!()), (LocalFile::Unavailable, None));
        }
    }
}
