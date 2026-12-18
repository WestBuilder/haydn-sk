//! Fixed-size haydn boot images. Only embedded public keys are trusted.
//! The last 4 KiB hold our record, outside the boot v3 ramdisk and not AVB.
use anyhow::{bail, ensure, Context, Result};
use ring::signature::{UnparsedPublicKey, ED25519};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
use skyward_ui::app::ImageState;
include!("hybrid_public.rs");
pub const SIZE: usize = 192 * 1024 * 1024;
pub const STOCK: &str = "5909e48f36d861f36f64560fdde9c4ea28db9bbc344234183ce9fd9772ea372f";
/// OS4 clean v7 has the same recovery ramdisk but a distinct kernel. Keep it
/// separate from v6 so a direct-mode status cannot claim the wrong kernel.
pub const STOCK_V7: &str = "c6296cf018d9902bdbfc5c0433390895f91ddb56aae0310b351ded5abad189f0";
pub const STOCK_OS1: &str = "faa3b3095e9c648384d92982c520b061d8c12a1de543b77a182ee91f9f023dde";
/// Every stock haydn OS4 (Android 15 / HyperOS 3) kernel is a 5.4.302 build.
/// A hybrid boot built from the TWRP A15 ramdisk stays usable on any such ROM,
/// as TWRP itself does, so the ZIP retention path recognizes the kernel family
/// instead of pinning one ROM hash. OS1 (Android 14, 5.4.274) and unknown
/// kernels keep being refused.
const OS4_KERNEL_PREFIX: &[u8] = b"Linux version 5.4.302";
const SKKK: &str = "97cfea2213c679799de341b89fa51e41e1cdcef4006a589797413582d1f2d2e6";
const TAG: &[u8] = b"haydn-sk-hybrid-v4/OS4.0.31.0.XEOCNXM/clean-v6";
const PAGE: usize = 4096;

pub fn digest(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }

pub fn classify(bytes: &[u8]) -> (ImageState, String) {
    let sha = digest(bytes);
    let kind = if bytes.len() != SIZE { ImageState::Other }
        else if sha == STOCK { ImageState::Stock }
        else if verified(bytes, &PUBLIC) { ImageState::Test4 }
        else { ImageState::Other };
    (kind, sha)
}

/// This wider recognition table is never used by the legacy installer.
pub fn direct_kind(legacy: ImageState, sha: &str) -> ImageState {
    match (legacy, sha) {
        (ImageState::Stock, STOCK) => ImageState::SharedOs4,
        (ImageState::Other, STOCK_V7) => ImageState::StockV7,
        (ImageState::Other, STOCK_OS1) => ImageState::StockOs1,
        (ImageState::Other, SKKK) => ImageState::Skkk,
        (ImageState::Other, "04aa4d9b6e44b57507fe2c4d07278235fba5eaff0b3b841c3f4876a901152c2a") => ImageState::Test5,
        (ImageState::Other, "97f3edc8d7a0ecc2d8953c2ee58a4417ff31958a32d87190f3fa37c1ad093e4d") => ImageState::Test5,
        (ImageState::Other, "d0d5ed60aa8d95fbd802e312f0a33c8d0dbdaf0b3f7fff5cdb1381a5ed37a5fa") => ImageState::Test5,
        (ImageState::Other, "4975b7260967faf6cd35ae42e47a29e34cc2a923720eec3217a9c52f91bdddbc") => ImageState::Test5,
        (ImageState::Other, "9920c3b3a543c7ba75b1be687ea63c4012a1c08044b6777e67655e7ce7a07402") => ImageState::Test5V7,
        (ImageState::Other, "97e3024f5e3853b0225b6a89e785f622fcda07c3153ba313f9bae8f6e1fbd971") => ImageState::Test5,
        (ImageState::Test4, _) => ImageState::Test4,
        _ => ImageState::Other,
    }
}

pub fn stock_digest(kind: ImageState) -> Option<&'static str> {
    match kind {
        ImageState::Stock | ImageState::SharedOs4 => Some(STOCK),
        ImageState::StockV7 => Some(STOCK_V7),
        ImageState::StockOs1 => Some(STOCK_OS1),
        _ => None,
    }
}
fn verified(bytes: &[u8], key: &[u8]) -> bool {
    if bytes.len() != SIZE || &bytes[..8] != b"ANDROID!" || bytes[40..44] != 3u32.to_le_bytes() { return false; }
    let (data, footer) = bytes.split_at(SIZE - PAGE);
    let (tag, rest) = footer.split_at(TAG.len());
    let (sig, pad) = rest.split_at(64);
    if tag != TAG || pad.iter().any(|&v| v != 0) { return false; }
    let mut msg = TAG.to_vec();
    msg.extend_from_slice(&Sha256::digest(data));
    UnparsedPublicKey::new(&ED25519, key).verify(&msg, sig).is_ok()
}

/// Status only. A valid model record cannot enable installation or restoration.
pub fn candidate(bytes: &[u8]) -> Option<ImageState> {
    if bytes.len() != SIZE || &bytes[..8] != b"ANDROID!" || bytes[40..44] != 3u32.to_le_bytes() {
        return None;
    }
    let (body, footer) = bytes.split_at(SIZE - PAGE);
    const MODEL: &[u8] = b"haydn-sk/model-haydn/1";
    let (tag, rest) = footer.split_at(MODEL.len());
    if tag != MODEL { return None; }
    let (sig, pad) = rest.split_at(64);
    if pad.iter().any(|&v| v != 0) { return None; }
    let mut msg = tag.to_vec();
    msg.extend_from_slice(&Sha256::digest(body));
    UnparsedPublicKey::new(&ED25519, &CANDIDATE_PUBLIC).verify(&msg, sig).ok()?;
    Some(ImageState::Haydn)
}

/// Structural check for an OS4 stock boot in one haydn boot slot. Reads the
/// boot v3 header and the kernel only, never the whole partition. Any Android
/// 15 (OS4 / 5.4.302 kernel) boot of this device qualifies, not just one hash.
pub fn is_os4_stock(io: &mut (impl Read + Seek)) -> Result<bool> {
    io.rewind()?;
    let mut page = [0u8; PAGE];
    if io.read_exact(&mut page).is_err() { return Ok(false); }
    if &page[..8] != b"ANDROID!" { return Ok(false); }
    let kernel_size = u32::from_le_bytes(page[8..12].try_into().unwrap()) as usize;
    let ramdisk_size = u32::from_le_bytes(page[12..16].try_into().unwrap()) as usize;
    let header_size = u32::from_le_bytes(page[20..24].try_into().unwrap());
    let version = u32::from_le_bytes(page[40..44].try_into().unwrap());
    if version != 3 || header_size != 1580 || !(1024 * 1024..=96 * 1024 * 1024).contains(&kernel_size) {
        return Ok(false);
    }
    let offset = PAGE + (kernel_size + PAGE - 1) / PAGE * PAGE;
    if ramdisk_size == 0 || offset + ramdisk_size > SIZE - PAGE { return Ok(false); }
    let mut kernel = vec![0u8; kernel_size];
    if io.read_exact(&mut kernel).is_err() { return Ok(false); }
    Ok(kernel.windows(OS4_KERNEL_PREFIX.len()).any(|window| window == OS4_KERNEL_PREFIX))
}

pub fn read_image(input: &mut (impl Read + Seek)) -> Result<Vec<u8>> {
    input.rewind()?;
    let mut v = Vec::new();
    v.try_reserve_exact(SIZE).context("内存不足，无法安全校验镜像")?;
    v.resize(SIZE, 0);
    input.read_exact(&mut v)?;
    ensure!(input.read(&mut [0u8; 1])? == 0, "镜像超过 192 MiB");
    Ok(v)
}

pub fn read_hash(input: &mut (impl Read + Seek), size: usize) -> Result<String> {
    input.rewind()?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut left = size;
    while left > 0 {
        let n = buf.len().min(left);
        input.read_exact(&mut buf[..n])?;
        hash.update(&buf[..n]);
        left -= n;
    }
    ensure!(input.read(&mut [0u8; 1])? == 0, "分区大小变化");
    Ok(format!("{:x}", hash.finalize()))
}

/// Keep verified input and the original in RAM. No more source file reads after commit begins.
fn commit<T: Write + Read + Seek>(io: &mut T, bytes: &[u8], sync: &mut impl FnMut(&mut T) -> Result<()>) -> Result<()> {
    io.seek(SeekFrom::Start(0))?;
    for chunk in bytes.chunks(1024 * 1024) { io.write_all(chunk)?; }
    io.flush()?;
    sync(io)?;
    ensure!(read_hash(io, bytes.len())? == digest(bytes), "写入后校验失败");
    Ok(())
}

pub fn transaction<T: Write + Read + Seek>(io: &mut T, before: &[u8], after: &[u8],
    mut sync: impl FnMut(&mut T) -> Result<()>, guard: impl FnOnce() -> Result<()>) -> Result<()> {
    ensure!(!before.is_empty() && before.len() == after.len(), "镜像长度错误");
    guard()?;
    // Read the actual target after the final environment checks.
    ensure!(read_hash(io, before.len())? == digest(before), "确认后 boot 已变化，已取消");
    if let Err(e) = commit(io, after, &mut sync) {
        match commit(io, before, &mut sync) {
            Ok(()) => bail!("写入未完成，已回写并核对操作前的 boot。{e:#}"),
            Err(back) => bail!("写入和回退均失败，请勿重启！保留原版备份。{e:#} / {back:#}"),
        }
    }
    Ok(())
}
/// Never treat contradictory properties or an absent kernel lock state as unlocked.
pub fn unlock_confirmed(kernel: [Option<&str>; 3], props: [Option<&str>; 3]) -> bool {
    let agrees = |[flash, state, verified]: [Option<&str>; 3]| {
        matches!(flash, None | Some("0")) && matches!(state, None | Some("unlocked"))
            && matches!(verified, None | Some("orange"))
    };
    (kernel[0].is_some() || kernel[1].is_some()) && agrees(kernel) && agrees(props)
}

#[cfg(test)]
mod hybrid_disk_tests {
    use super::*;
    #[test]
    fn previous_sk_images_need_the_entire_digest_and_are_never_originals() {
        use ImageState::*;
        for (sha, expected) in [
            ("04aa4d9b6e44b57507fe2c4d07278235fba5eaff0b3b841c3f4876a901152c2a", Test5),
            ("97f3edc8d7a0ecc2d8953c2ee58a4417ff31958a32d87190f3fa37c1ad093e4d", Test5),
            ("d0d5ed60aa8d95fbd802e312f0a33c8d0dbdaf0b3f7fff5cdb1381a5ed37a5fa", Test5),
            ("4975b7260967faf6cd35ae42e47a29e34cc2a923720eec3217a9c52f91bdddbc", Test5),
            ("9920c3b3a543c7ba75b1be687ea63c4012a1c08044b6777e67655e7ce7a07402", Test5V7),
            ("97e3024f5e3853b0225b6a89e785f622fcda07c3153ba313f9bae8f6e1fbd971", Test5),
        ] {
            assert_eq!(direct_kind(Other, sha), expected);
            assert!(stock_digest(expected).is_none());
            assert_eq!(direct_kind(Other, &sha[..63]), Other);
            assert_eq!(direct_kind(Other, &format!("{}0", &sha[..63])), Other);
            assert_eq!(direct_kind(Stock, sha), Other);
        }
    }
    #[test]
    fn direct_fingerprints_are_distinct_and_only_originals_can_be_saved() {
        use ImageState::*;
        for (legacy, sha, direct) in [(Stock, STOCK, SharedOs4), (Other, STOCK_V7, StockV7),
                                      (Other, STOCK_OS1, StockOs1)] {
            assert_eq!(direct_kind(legacy, sha), direct);
            assert_eq!(stock_digest(direct), Some(sha));
            assert_eq!(direct_kind(legacy, &sha[..16]), Other);
        }
        assert_eq!(direct_kind(Other, SKKK), Skkk);
        assert_eq!(direct_kind(Stock, STOCK_V7), Other);
        assert_eq!(direct_kind(Other, ""), Other);
        for kind in [Other, Skkk, Test4, Haydn] { assert!(stock_digest(kind).is_none()); }
    }
    use std::io::{Cursor, Error, ErrorKind};
    fn once() -> (Vec<u8>,Vec<u8>) { (vec![0x35; 2048],vec![0xaf;2048]) }
    #[test]
    fn unlock_conflicts_keep_writes_disabled() {
        let open = [Some("0"), Some("unlocked"), Some("orange")];
        assert!(unlock_confirmed(open, [None; 3]));
        assert!(unlock_confirmed([None,Some("unlocked"),None], open));
        assert!(!unlock_confirmed([None; 3], open));
        for bad in [[Some("1"),None,None], [None,Some("locked"),None], [None,None,Some("green")],
                    [Some("0"),Some("locked"),None], [Some("unknown"),None,None]] {
            assert!(!unlock_confirmed(open, bad));
            assert!(!unlock_confirmed(bad, open));
        }
    }
    #[test] fn transaction_verifies_and_preserves_length() {
        let (a,b)=once();let mut d=Cursor::new(a.clone());
        transaction(&mut d,&a,&b,|_|Ok(()),||Ok(())).unwrap();assert_eq!(d.into_inner(),b);
    }
    #[test] fn last_second_failure_never_writes() {
        let (a,b)=once();let mut d=Cursor::new(a.clone());
        assert!(transaction(&mut d,&a,&b,|_| panic!(),||bail!("OTA")).is_err());assert_eq!(d.into_inner(),a);
    }
    #[test] fn stale_source_never_writes() {
        let (a,b)=once();let mut d=Cursor::new(b.clone());
        assert!(transaction(&mut d,&a,&b,|_| panic!(),||Ok(())).is_err());assert_eq!(d.into_inner(),b);
    }
    #[test] fn destination_size_mismatch_fails_closed() {
        let (a,b)=once();for n in [2047,2049] { let mut d=Cursor::new(vec![0x35;n]);
            assert!(transaction(&mut d,&a,&b,|_|panic!(),||Ok(())).is_err()); }
    }
    #[test] fn write_error_restores_exact_bytes() {
        let (a,b)=once();let mut d=Cursor::new(a.clone());let mut n=0;
        let err=transaction(&mut d,&a,&b,|_|{n+=1;if n==1{return Err(Error::from(ErrorKind::WriteZero).into())}Ok(())},||Ok(())).unwrap_err();
        assert!(err.to_string().contains("已回写"));assert_eq!(n,2);assert_eq!(d.into_inner(),a);
    }
    #[test] fn readback_corruption_triggers_rollback() {
        let (a,b)=once();let mut d=Cursor::new(a.clone());let mut n=0;
        assert!(transaction(&mut d,&a,&b,|f|{n+=1;if n==1{f.get_mut()[14]^=1;}Ok(())},||Ok(())).is_err());
        assert_eq!(n,2);assert_eq!(d.into_inner(),a);
    }
    #[test] fn two_failures_are_explicit() {
        let (a,b)=once();let mut d=Cursor::new(a.clone());
        let err=transaction(&mut d,&a,&b,|_|bail!("sync failed"),||Ok(())).unwrap_err();
        assert!(err.to_string().contains("请勿重启"));
    }
    #[test]
    fn partial_write_restores_exact_original() {
        struct Partial { disk: Cursor<Vec<u8>>, calls: usize }
        impl Seek for Partial {
            fn seek(&mut self, at: SeekFrom) -> std::io::Result<u64> { self.disk.seek(at) }
        }
        impl Read for Partial {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.disk.read(b) }
        }
        impl Write for Partial {
            fn flush(&mut self) -> std::io::Result<()> { self.disk.flush() }
            fn write(&mut self, b:&[u8]) -> std::io::Result<usize> {
                self.calls += 1;
                match self.calls {
                    1 => self.disk.write(&b[..113]),
                    2 => Err(Error::from(ErrorKind::WriteZero)),
                    _ => self.disk.write(b),
                }
            }
        }
        let (a,b) = once();
        let mut d=Partial { disk: Cursor::new(a.clone()), calls: 0 };
        let err=transaction(&mut d,&a,&b,|_|Ok(()),||Ok(())).unwrap_err();
        assert!(err.to_string().contains("已回写"));
        assert_eq!(d.disk.into_inner(), a);
    }
    #[test] fn no_short_image() {assert_eq!(classify(&[0;16]).0,ImageState::Other); assert_eq!(candidate(&[0;16]), None);}
    #[test] fn current_candidates_are_read_only_and_variant_bound() {
        for (var, expected) in [("HAYDN_MODEL_IMAGE", ImageState::Haydn)] {
            let Some(path) = std::env::var_os(var) else { continue };
            let mut bytes = read_image(&mut std::fs::File::open(path).unwrap()).unwrap();
            assert_eq!(classify(&bytes).0, ImageState::Other);
            assert_eq!(candidate(&bytes), Some(expected));
            for i in [0, 12, 4096, 52_000_000, SIZE-PAGE-1, SIZE-PAGE, SIZE-PAGE+b"haydn-sk/model-haydn/1".len(), SIZE-128, SIZE-1] {
                bytes[i] ^= 1;
                assert_eq!(candidate(&bytes), None, "{var} byte {i}");
                bytes[i] ^= 1;
            }
        }
    }
    #[test] fn os4_stock_recognizes_any_android15_kernel_only() {
        fn boot(kernel: &[u8], version: u32, header: u32, ramdisk: u32) -> Cursor<Vec<u8>> {
            let mut page = vec![0u8; PAGE];
            page[..8].copy_from_slice(b"ANDROID!");
            page[8..12].copy_from_slice(&(kernel.len() as u32).to_le_bytes());
            page[12..16].copy_from_slice(&ramdisk.to_le_bytes());
            page[20..24].copy_from_slice(&header.to_le_bytes());
            page[40..44].copy_from_slice(&version.to_le_bytes());
            page.extend_from_slice(kernel);
            Cursor::new(page)
        }
        let mut kernel = vec![0u8; 1_500_000];
        kernel[200_000..200_000 + 33].copy_from_slice(b"Linux version 5.4.302-HoshinoNeko");
        assert!(is_os4_stock(&mut boot(&kernel, 3, 1580, 50_000_000)).unwrap());
        assert!(!is_os4_stock(&mut boot(&kernel, 4, 1580, 50_000_000)).unwrap());
        assert!(!is_os4_stock(&mut boot(&kernel, 3, 1581, 50_000_000)).unwrap());
        assert!(!is_os4_stock(&mut boot(&kernel, 3, 1580, 0)).unwrap());
        assert!(!is_os4_stock(&mut boot(&vec![0u8; 512], 3, 1580, 50_000_000)).unwrap());
        let mut old = kernel.clone();
        old[200_000 + 18..200_000 + 21].copy_from_slice(b"274");
        assert_eq!(&old[200_000..200_000 + 21], b"Linux version 5.4.274");
        assert!(!is_os4_stock(&mut boot(&old, 3, 1580, 50_000_000)).unwrap());
        let mut other = kernel.clone();
        other[200_000] = b'X';
        assert!(!is_os4_stock(&mut boot(&other, 3, 1580, 50_000_000)).unwrap());
        let mut raw = boot(&kernel, 3, 1580, 50_000_000).into_inner();
        raw[0] = b'X';
        assert!(!is_os4_stock(&mut Cursor::new(raw)).unwrap());
        assert!(!is_os4_stock(&mut Cursor::new(vec![0u8; 64])).unwrap());
    }
    #[test] fn real_images_are_os4_stock_candidates() {
        for name in ["HAYDN_STOCK_IMAGE", "HAYDN_TEST4_IMAGE"] {
            let Some(path) = std::env::var_os(name) else { continue };
            let mut file = std::fs::File::open(path).unwrap();
            assert!(is_os4_stock(&mut file).unwrap(), "{name}");
        }
    }
    #[test] fn real_images_and_faults() {
        let Some(p)=std::env::var_os("HAYDN_TEST4_IMAGE") else{return};
        let original=std::env::var_os("HAYDN_STOCK_IMAGE").unwrap();
        let mut stock=std::fs::File::open(original).unwrap();let stock=read_image(&mut stock).unwrap();
        assert_eq!(classify(&stock).0,ImageState::Stock);
        let mut v=read_image(&mut std::fs::File::open(p).unwrap()).unwrap();
        assert_eq!(classify(&v).0,ImageState::Test4);
        let mut disk=Cursor::new(stock.clone());
        transaction(&mut disk,&stock,&v,|_|Ok(()),||Ok(())).unwrap();assert_eq!(classify(disk.get_ref()).0,ImageState::Test4);
        transaction(&mut disk,&v,&stock,|_|Ok(()),||Ok(())).unwrap();assert_eq!(classify(disk.get_ref()).0,ImageState::Stock);
        for i in [0,4096,52_000_000,SIZE-PAGE-1,SIZE-PAGE+TAG.len(),SIZE-1] {
            v[i]^=1;assert_eq!(classify(&v).0,ImageState::Other,"byte {i}");v[i]^=1;
        }
    }
}
