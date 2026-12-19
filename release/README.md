# Release 目录说明

本目录下三个文件夹对应三个可刷入版本，按稳定性从高到低排列：

| 文件夹 | 含义 | 内核 | 状态 |
|---|---|---|---|
| `R13-stable-5.4.302` | 稳定版 SK recovery，日常首选 | 5.4.302 (HoshinoNeko) | 已实机验证（OS1.0.15 FBE 无密码解密、刷包后保留 SK；5.4 系基本适配常见系统，澎湃 4 也可用） |
| `R14-candidate-6.18.65` | 6.18 内核接入版 | 6.18.65 (momo54181) | SK recovery 已实机验证；6.18 目前仅在澎湃 4 上实测刷入成功，其他系统尚未测试 |
| `OfficialBoot-candidate-5.4.274` | 官方 OS1.0.15 `boot.img` 注入 SK 版 | 5.4.274-qgki（官方原版） | 已实机验证（保留官方内核与 boot 头；完整 SK ramdisk + 5.4.274 匹配模块；触摸/电量/KeyMint/FBE 解密；5.4 系基本适配常见系统，澎湃 4 也可用） |

## ⚠️👉 三个镜像都不适配怎么办？

> **如果 R13、R14、OfficialBoot 这三个现成镜像都不适配你的系统，别硬刷：请自行使用仓库的 `tools/make_sk.py` 一键适配，或者把 `AI_WORKFLOW.md` 发给 AI，让 AI 按工作流生成适配你系统的 SK 镜像。**

## 系统兼容性说明

- **R14 6.18**：目前仅在澎湃 4 上实测刷入并正常开机成功，其他系统尚未测试；非澎湃 4 不建议直接当作日常 boot 使用。
- **R13 5.4.302 和 OfficialBoot 5.4.274**：均为 5.4 系，基本适配常见系统，**澎湃 4 也能用**；官方澎湃 1（OS1.0.15）优先使用 OfficialBoot。
- 刷入前先备份原 boot；若刷后无法开机，刷回原 boot 即可。

## 卡在第一屏说明

R14 和 OfficialBoot 已重新构建，`sk-prepare.sh` 改用 direct 模式 `skyward --sk-menu-check`，兼容 `misc` 分区残留 `bootonce-bootloader`，避免刷后卡在开机第一屏、SK UI 不启动。R13 原本就使用该入口，无需更新。若使用旧镜像遇到该问题，可先备份 `misc`，再执行 `adb shell dd if=/dev/zero of=/dev/block/by-name/misc bs=32 count=1 conv=notrunc`。

## A/B 槽位选择

用 `fastboot getvar current-slot`（fastboot）或 `adb shell getprop ro.boot.slot_suffix`（系统/SK）确认当前活动槽：`a`/`_a` 刷 `boot_a`，`b`/`_b` 刷 `boot_b`。`tools/flash_sk.py --flash` 会自动按当前槽位刷入。SK 镜像本身不区分槽位；不要双槽都刷，也不要随意 `fastboot --set-active` 切到没有完整系统/vendor_boot/dtbo/vbmeta 的备用槽，否则可能卡 fastboot。刷 A 槽卡 fastboot、刷 B 槽正常，通常是当前活动槽其实是 B 或 A 槽配套分区不完整。

## Root 说明

- **R13、R14 自带 root**，可直接搭配 **ReSukiSU 管理器**（如 `ReSukiSU v4.2.0-rc1 arm64-v8a`）使用，无需再手动修复 root。
- **OfficialBoot 不预置可用 root**，适合想自己修复/集成 root 的用户；如果你要自己动手修 root，请选 Official 版。

## GitHub Release 下载

| 文件夹 | Release 页面 | 镜像直链 |
|---|---|---|
| `R13-stable-5.4.302` | <https://github.com/WestBuilder/haydn-sk/releases/tag/r13-stable-5.4.302> | <https://github.com/WestBuilder/haydn-sk/releases/download/r13-stable-5.4.302/SK-haydn-R13-SK.img> |
| `R14-candidate-6.18.65` | <https://github.com/WestBuilder/haydn-sk/releases/tag/r14-candidate-6.18.65> | <https://github.com/WestBuilder/haydn-sk/releases/download/r14-candidate-6.18.65/SK-haydn-R14-SK.img> |
| `OfficialBoot-candidate-5.4.274` | <https://github.com/WestBuilder/haydn-sk/releases/tag/officialboot-candidate-5.4.274> | <https://github.com/WestBuilder/haydn-sk/releases/download/officialboot-candidate-5.4.274/SK-haydn-official-5.4.274-SK.img> |

每个 Release 同时附带同名 `.sha256` 校验文件。

## 注意

**所有版本文件名都以 `-SK.img` 结尾，表示这是注入了 SK 的 recovery 镜像，不是官方原版 `boot.img`，不能拿来恢复原厂 boot。** 恢复原厂请使用自己提前备份的 `boot.img` 或官方 fastboot 包里的 `boot.img`。

**刷入前请先备份当前槽位的原 `boot.img`。若刷后不开机，请刷回原 `boot`。**

示例（fastboot，先用 `fastboot getvar current-slot` 确认当前槽位）：

```text
fastboot flash boot_a stock-boot_a.img
fastboot flash boot_b stock-boot_b.img
```

不要同时把 `boot_a` 和 `boot_b` 都覆盖成未验证镜像，至少保留一个可以恢复的原 boot。