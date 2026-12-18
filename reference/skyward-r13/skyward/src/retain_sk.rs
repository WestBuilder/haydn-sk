//! Preserve the verified running SK build across successful ZIP installation.
//! The complete image and initial target identities remain in RAM.
use anyhow::{ensure, Context, Result};
use crate::{hybrid, hybrid_image as image};
use skyward_vab::Slot;
use std::os::unix::fs::MetadataExt;

#[path = "retain_sk_plan.rs"]
mod plan;

const SLOTS: [Slot; 2] = [Slot::A, Slot::B];

pub struct Cached {
    slot: Slot,
    bytes: Vec<u8>,
    digest: String,
    before: [String; 2],
    devices: [u64; 2],
}

fn index(slot: Slot) -> usize { if slot == Slot::A { 0 } else { 1 } }

fn unchanged_slot(cache: &Cached) -> Result<()> {
    ensure!(hybrid::slot_now()? == cache.slot, "当前槽位已变化，已停止重新安装 SK");
    Ok(())
}

fn next_slot() -> Option<Slot> {
    skyward_vab::boot::observe().ok().and_then(|report| report.next)
}

fn unchanged_next(expected: Option<Slot>) -> Result<()> {
    if let Some(expected) = expected {
        ensure!(next_slot() == Some(expected), "下次启动槽已变化或无法确认，已停止重新安装 SK");
    }
    Ok(())
}

pub fn capture() -> Result<Cached> {
    let slot = hybrid::slot_now()?;
    let mut current = hybrid::partition_read("boot", slot, image::SIZE)?;
    let bytes = image::read_image(&mut current)?;
    ensure!(image::candidate(&bytes).is_some(), "当前 boot 不是本版完整 SK，无法在卡刷后重新安装");
    let digest = image::digest(&bytes);
    let mut before = [String::new(), String::new()];
    let mut devices = [0; 2];
    for target in SLOTS {
        let mut part = hybrid::partition_read("boot", target, image::SIZE)?;
        let i = index(target);
        devices[i] = part.metadata()?.rdev();
        before[i] = image::read_hash(&mut part, image::SIZE)?;
    }
    ensure!(before[index(slot)] == digest, "读取时当前 boot 已变化，未保存 SK");
    let cache = Cached { slot, bytes, digest, before, devices };
    unchanged_slot(&cache)?;
    Ok(cache)
}

/// A retry accepts slots that an earlier attempt already restored exactly.
/// A slot the ZIP rewrote is accepted when the new boot is a supported haydn
/// OS4 (Android 15) stock image; other rewritten content rejects the whole
/// plan before any write is attempted. Untouched slots are left alone.
pub fn restore(cache: &Cached) -> Result<String> {
    unchanged_slot(cache)?;
    let next = next_slot();
    let mut after = [String::new(), String::new()];
    let mut stock_ok = [false; 2];
    for target in SLOTS {
        let mut part = hybrid::partition_read("boot", target, image::SIZE)?;
        let i = index(target);
        ensure!(part.metadata()?.rdev() == cache.devices[i], "boot{} 分区设备已变化", target.suffix());
        after[i] = image::read_hash(&mut part, image::SIZE)?;
        if after[i] != cache.digest {
            stock_ok[i] = image::is_os4_stock(&mut part)?;
        }
    }
    let write = plan::targets_for_next(&cache.before, &after, &cache.digest, &stock_ok, next.map(index))
        .map_err(|i| anyhow::anyhow!("卡刷后 boot{} 不是受支持的 haydn OS4（Android 15）原版启动镜像，未重新安装 SK。ROM 安装结果不受影响", SLOTS[i].suffix()))?;
    unchanged_slot(cache)?;
    unchanged_next(next)?;
    let mut written = Vec::new();
    for target in SLOTS {
        let i = index(target);
        if !write[i] { continue; }
        let mut part = hybrid::partition_write("boot", target, image::SIZE)?;
        ensure!(part.metadata()?.rdev() == cache.devices[i], "boot{} 分区设备已变化", target.suffix());
        let original = image::read_image(&mut part)?;
        ensure!(image::digest(&original) == after[i], "确认后 boot{} 已变化，已停止重新安装 SK", target.suffix());
        image::transaction(&mut part, &original, &cache.bytes, |f| {
            f.sync_all()?;
            skyward_block::drop_cache(f)
        }, || {
            unchanged_slot(cache)?;
            unchanged_next(next)?;
            let checked = hybrid::partition_read("boot", target, image::SIZE)?;
            ensure!(checked.metadata()?.rdev() == cache.devices[i], "boot{} 分区设备已变化", target.suffix());
            Ok(())
        }).with_context(|| format!("重新安装 SK 到 boot{} 未完成", target.suffix()))?;
        written.push(target.suffix());
    }
    // Reopen the validated paths and verify the complete final contents.
    unchanged_slot(cache)?;
    unchanged_next(next)?;
    for target in SLOTS {
        let i = index(target);
        let verify = (|| -> Result<()> {
            let mut part = hybrid::partition_read("boot", target, image::SIZE)?;
            ensure!(part.metadata()?.rdev() == cache.devices[i], "boot{} 分区设备已变化", target.suffix());
            let expected = if write[i] { &cache.digest } else { &after[i] };
            ensure!(image::read_hash(&mut part, image::SIZE)? == *expected, "最终校验发现 boot{} 已变化，SK 保留结果未确认", target.suffix());
            Ok(())
        })();
        if write[i] {
            verify.with_context(|| format!("已写入 boot{}，最终内容无法确认，请勿重启", target.suffix()))?;
        } else {
            verify?;
        }
    }
    ensure!(after[index(cache.slot)] == cache.digest || write[index(cache.slot)], "当前槽的 SK 保留结果未确认");
    if let Some(next) = next {
        ensure!(after[index(next)] == cache.digest || write[index(next)], "下次启动槽的 SK 保留结果未确认");
    }
    let scope = match next {
        Some(next) => format!("下次启动槽 {}", next.letter()),
        None => format!("当前槽 {}，下次启动槽未确认", cache.slot.letter()),
    };
    if written.is_empty() { Ok(format!("SK 已完整保留，无需重复写入。{scope}")) }
    else { Ok(format!("SK 已重新安装并完整校验，boot{}。{scope}", written.join("、boot"))) }
}
