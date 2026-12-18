//! Read only mounted, slot-specific system properties. A matching version
//! does not establish boot, kernel or companion partition compatibility.
use std::{fs, io::Read, path::Path};

// test4/ram-result-01/version-probe.txt and test5/compat/inventory.json
pub const OS4: &str = "OS4.0.31.0.XEOCNXM";
pub const OS1: &str = "OS1.0.13.0.UKKCNXM";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Known,
    Unknown,
    Conflict,
    Changed,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Check {
    pub state: State,
    pub version: Option<String>,
}
fn unavailable(state: State) -> Check {
    Check {
        state,
        version: None,
    }
}

fn release(s: &str) -> bool {
    let Some(body) = s.strip_prefix("OS").or_else(|| s.strip_prefix('V')) else {
        return false;
    };
    let Some((numbers, region)) = body.rsplit_once('.') else {
        return false;
    };
    let mut fields = numbers.split('.');
    region.len() == 7
        && region.bytes().all(|b| b.is_ascii_uppercase())
        && (0..4).all(|_| {
            fields.next().is_some_and(|n| {
                (1..=6).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())
            })
        })
        && fields.next().is_none()
}

fn classify(system: &str, product: Option<&str>, expected: Option<&str>) -> Check {
    use State::*;
    let mut current = None;
    let mut invalid = false;
    let mut system_release = false;
    for (is_system, props) in [(true, system), (false, product.unwrap_or_default())] {
        for line in props.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            if !matches!(
                key,
                "ro.mi.os.version.incremental"
                    | "ro.system.build.version.incremental"
                    | "ro.build.version.incremental"
                    | "ro.product.build.version.incremental"
            ) {
                continue;
            }
            // A public release and an internal number can share the same key.
            if !release(value) {
                invalid |= key == "ro.mi.os.version.incremental"
                    || value.starts_with("OS")
                    || value.starts_with('V')
                    || value.is_empty();
                continue;
            }
            // A product-only property copied into system is not a system release.
            system_release |= is_system && key != "ro.product.build.version.incremental";
            if current
                .replace(value)
                .is_some_and(|previous| previous != value)
            {
                return unavailable(Conflict);
            }
        }
        if is_system && !system_release {
            return unavailable(Unknown);
        }
    }
    if invalid {
        return unavailable(Unknown);
    }
    let Some(version) = current else {
        return unavailable(Unknown);
    };
    let state = match expected {
        Some(reference) if !release(reference) => Unknown,
        Some(reference) if reference != version => Changed,
        _ if matches!(version, OS4 | OS1) => Known,
        _ => Unknown,
    };
    Check {
        state,
        version: Some(version.to_owned()),
    }
}

// A missing path allows a different image layout. Malformed, inaccessible
// or redirected paths must not silently select a more convenient property.
fn read_candidate(root: &Path, subdir: &str) -> Result<Option<String>, ()> {
    fn metadata(path: &Path) -> Result<Option<fs::Metadata>, ()> {
        match path.symlink_metadata() {
            Ok(m) => Ok(Some(m)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(()),
        }
    }
    const LIMIT: u64 = 1024 * 1024;
    let dir = root.join(subdir);
    let path = dir.join("build.prop");
    let root_info = metadata(root)?.ok_or(())?;
    if !root.is_absolute() || !root_info.is_dir() || !matches!(subdir, "system" | "etc" | "") {
        return Err(());
    }
    let Some(dir_info) = metadata(&dir)? else { return Ok(None) };
    if !dir_info.is_dir() { return Err(()); }
    let Some(before) = metadata(&path)? else { return Ok(None) };
    if !before.is_file() || before.len() == 0 || before.len() > LIMIT { return Err(()); }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "android")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(&path).map_err(|_| ())?;
    let info = file.metadata().map_err(|_| ())?;
    if !info.is_file() || info.len() != before.len() { return Err(()); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.dev() != root_info.dev() || info.dev() != dir_info.dev()
            || (info.dev(), info.ino()) != (before.dev(), before.ino()) {
            return Err(());
        }
    }
    let mut text = String::new();
    let n = file.take(LIMIT + 1).read_to_string(&mut text).map_err(|_| ())?;
    if n as u64 != info.len() || text.contains('\0') { return Err(()); }
    Ok(Some(text))
}

fn read_props(root: &Path, subdir: &str) -> Option<String> {
    // Use only the caller's already verified slot mount. In particular never
    // read recovery's own /system/build.prop or infer a version from boot.
    let nested = read_candidate(root, subdir).ok()?;
    let flat = read_candidate(root, "").ok()?;
    match (nested, flat) {
        (Some(a), Some(b)) => {
            // A second system file cannot rescue an unidentifiable primary.
            // Preserve every duplicate so classify() catches disagreement.
            if subdir == "system" && classify(&a, None, None).version.is_none() {
                return Some(a);
            }
            Some(format!("{a}\n{b}"))
        }
        (a, b) => a.or(b),
    }
}

/// Supply (partition name, mount point) from skyward_vab::mounted_partitions.
/// Product may corroborate system but cannot identify the OS on its own.
pub fn inspect<'a>(
    suffix: &str,
    mounts: impl IntoIterator<Item = (&'a str, &'a Path)>,
    expected: Option<&str>,
) -> Check {
    inspect_with(suffix, mounts, expected, read_props)
}

fn inspect_with<'a>(
    suffix: &str,
    mounts: impl IntoIterator<Item = (&'a str, &'a Path)>,
    expected: Option<&str>,
    read: impl Fn(&Path, &str) -> Option<String>,
) -> Check {
    if !matches!(suffix, "_a" | "_b") {
        return unavailable(State::Unknown);
    }
    let (mut system, mut product) = (None, None);
    for (name, root) in mounts {
        let (target, subdir) = match name.strip_suffix(suffix) {
            Some("system") => (&mut system, "system"),
            Some("product") => (&mut product, "etc"),
            _ => continue,
        };
        if target.is_some() {
            eprintln!("haydn-version duplicate-slot-mount");
            return unavailable(State::Conflict);
        }
        let Some(props) = read(root, subdir) else {
            eprintln!("haydn-version {}", if subdir == "system" { "system-props-unavailable" } else { "product-props-unavailable" });
            return unavailable(State::Unknown);
        };
        *target = Some(props);
    }
    match system {
        Some(props) => classify(&props, product.as_deref(), expected),
        None => {
            eprintln!("haydn-version no-verified-system-mount");
            unavailable(State::Unknown)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{State::*, *};
    const SYSTEM: &str = "ro.system.build.version.incremental=17OS4.0.261114.133507759.QCPECN.S\nro.build.version.incremental=17OS4.0.261114.133507759.QCPECN.S\nro.mi.os.version.incremental=OS4.0.31.0.XEOCNXM\nro.build.version.incremental=OS4.0.31.0.XEOCNXM";
    const PRODUCT: &str = "ro.product.build.version.incremental=OS4.0.31.0.XEOCNXM\nro.build.version.incremental=OS4.0.31.0.XEOCNXM\nro.build.version.incremental=OS4.0.31.0.XEOCNXM";
    #[test]
    fn actual_probe_with_internal_build_and_duplicate_keys() {
        assert_eq!(
            classify(SYSTEM, Some(PRODUCT), Some(OS4)),
            Check {
                state: Known,
                version: Some(OS4.into())
            }
        );
    }
    #[test]
    fn official_reference_and_cross_version_change() {
        let prop = format!("ro.build.version.incremental={OS1}");
        assert_eq!(classify(&prop, None, Some(OS1)).state, Known);
        assert_eq!(classify(&prop, None, Some(OS4)).state, Changed);
    }
    #[test]
    fn newer_release_visible_but_unrecognized() {
        let newer = SYSTEM.replace("31.0.XEO", "32.0.XEO");
        assert_eq!(
            classify(&newer, None, None),
            Check {
                state: Unknown,
                version: Some("OS4.0.32.0.XEOCNXM".into())
            }
        );
        assert_eq!(classify(&newer, None, Some(OS4)).state, Changed);
    }
    #[test]
    fn cross_partition_disagreement() {
        assert_eq!(
            classify(SYSTEM, Some(&PRODUCT.replace(OS4, OS1)), None),
            unavailable(Conflict)
        );
    }
    #[test]
    fn duplicated_disagreement_is_not_last_wins() {
        assert_eq!(
            classify(
                &format!("{SYSTEM}\nro.mi.os.version.incremental={OS1}"),
                None,
                None
            ),
            unavailable(Conflict)
        );
    }
    #[test]
    fn malformed_or_indirect_keys() {
        for line in [
            "# ro.mi.os.version.incremental=OS4.0.31.0.XEOCNXM",
            "import /system/build.prop",
            "ro.mi.os.version.incremental=OS4.0.31",
            "ro.build.version.incremental=17OS4.0.261114.133507759.QCPECN.S",
        ] {
            assert_eq!(
                classify(line, Some(PRODUCT), Some(OS4)),
                unavailable(Unknown)
            );
        }
        assert_eq!(
            classify(
                &format!("{SYSTEM}\nro.mi.os.version.incremental="),
                None,
                None
            ),
            unavailable(Unknown)
        );
    }
    #[test]
    fn absent_invalid_and_other_slot_do_not_read_files() {
        for suffix in ["_b", "", "a"] {
            assert_eq!(
                inspect_with(
                    suffix,
                    [("system_a", Path::new("/mnt/system"))],
                    None,
                    |_, _| panic!()
                ),
                unavailable(Unknown)
            );
        }
        assert_eq!(inspect("_a", [], None), unavailable(Unknown));
    }
    #[test]
    fn correct_slot_and_subdirectories_only() {
        let parts = [
            ("system_a", Path::new("x")),
            ("product_b", Path::new("p")),
            ("system_b", Path::new("s")),
            ("vendor_b", Path::new("v")),
        ];
        let check = inspect_with("_b", parts, Some(OS4), |p, sub| {
            match (p.to_str().unwrap(), sub) {
                ("p", "etc") => Some(PRODUCT.into()),
                ("s", "system") => Some(SYSTEM.into()),
                _ => panic!(),
            }
        });
        assert_eq!(check.state, Known);
    }
    #[test]
    fn duplicate_or_unreadable_mounts_are_not_accepted() {
        let m = ("system_b", Path::new("/mnt/system"));
        assert_eq!(
            inspect_with("_b", [m, m], None, |_, _| Some(SYSTEM.into())),
            unavailable(Conflict)
        );
        assert_eq!(
            inspect_with("_b", [m], None, |_, _| None),
            unavailable(Unknown)
        );
    }
}
