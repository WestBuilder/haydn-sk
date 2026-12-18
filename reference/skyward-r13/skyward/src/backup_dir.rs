//! Never reuse or remove an existing backup when timestamps coincide.
use std::{fs, io, path::Path};

pub fn write_new<E: From<io::Error>>(path: &Path, write: impl FnOnce() -> Result<(), E>) -> Result<(), E> {
    fs::create_dir(path)?;
    let created = fs::symlink_metadata(path)?;
    if !created.is_dir() {
        return Err(io::Error::other("backup directory changed").into());
    }
    if let Err(error) = write() {
        if fs::symlink_metadata(path).is_ok_and(|now| same_folder(&created, &now)) {
            if let Err(cleanup) = fs::remove_dir_all(path) {
                eprintln!("could not remove unfinished backup {}: {cleanup}", path.display());
            }
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(unix)]
fn same_folder(created: &fs::Metadata, now: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    now.is_dir() && created.dev() == now.dev() && created.ino() == now.ino()
}

#[cfg(not(unix))]
fn same_folder(created: &fs::Metadata, now: &fs::Metadata) -> bool {
    now.is_dir() && created.created().is_ok_and(|at| now.created().ok() == Some(at))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_temp(test: impl FnOnce(&Path)) {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("sk-backup-{}-{stamp}-{:?}", std::process::id(), std::thread::current().id()));
        fs::create_dir(&root).unwrap();
        test(&root.join("20261213-200000"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn duplicate_stamp_preserves_previous_backup() {
        in_temp(|path| {
            let file = path.join("backup.toml");
            write_new(path, || fs::write(&file, b"old backup")).unwrap();
            let err = write_new::<io::Error>(path, || panic!("must never open old files")).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read(file).unwrap(), b"old backup");
        });
    }

    #[test]
    fn failure_cleans_only_the_new_folder() {
        in_temp(|path| {
            let other = path.with_file_name("keep");
            fs::write(&other, b"unchanged").unwrap();
            let result = write_new(path, || {
                fs::write(path.join("partial"), b"incomplete")?;
                Err(io::Error::other("cancelled"))
            });
            assert!(result.is_err());
            assert!(!path.exists());
            assert_eq!(fs::read(other).unwrap(), b"unchanged");
        });
    }

    #[test]
    fn file_at_timestamp_is_untouched() {
        in_temp(|path| {
            fs::write(path, b"keep").unwrap();
            assert!(write_new::<io::Error>(path, || panic!("file exists")).is_err());
            assert_eq!(fs::read(path).unwrap(), b"keep");
        });
    }
}
