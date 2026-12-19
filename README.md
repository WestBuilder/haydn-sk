# Haydn SK — Skyward recovery for Redmi K40 Pro / Mi 11i (haydn)

简体中文 | [English](README.en.md)

<p align="center">
  <img src="docs/showcase.png" alt="Haydn SK 界面预览：启动动画、PIN 码、锁屏密码、图案、首页" width="100%">
</p>

一个面向 **haydn（Redmi K40 Pro / Mi 11i，M2012K11C）** 的 SK recovery 项目，重点解决：

- K40 Pro 属于 **Virtual A/B**，没有独立 `recovery` 分区，recovery 只能从 `boot_a/boot_b` 启动（`boot.img` 自带 recovery ramdisk）。
- 官方/官改系统的 **FBE + metadata encryption + 锁屏密码** 解密。
- 刷完 ROM 后默认自动保留并回刷 SK（`retain_sk`）。
- 统一刷入镜像：只按机型 `haydn` 判断，不按系统版本、底包或哈希拒绝。
- 通用 **K40 Pro boot 注入工具**：任意 192 MiB boot v3 可现场合并 SK，不必等待固定适配。
- 已接入 momo54181 的 **Linux 6.18 haydn 内核**（R14）。

## 版本

| 版本 | 内核 | 状态 | 说明 |
|---|---|---|---|
| R13 | 5.4.302 (HoshinoNeko) | 已实机验证（5.4 系，基本适配常见系统；澎湃 4 也可用） | OS1.0.15 FBE 无密码自动解密已通过；保留/回刷 SK 保留；带 Rust SKD5 helper 和明文 `/data` 兜底 |
| R14 | 6.18.65-android17 (momo54181) | SK 已实机验证；6.18 目前仅在澎湃 4 上实测刷入成功 | SK UI、触摸、显示、ADSP/电量、KeyMint、FBE 解密均已通过；6.18 目前仅在澎湃 4 上实测刷入并正常开机，其他系统尚未测试，非澎湃 4 不建议作为日常 boot |
| Official-Boot | 官方 `OS1.0.15.0.UKKCNXM` boot (5.4.274) | 已实机验证（5.4 系，基本适配常见系统；澎湃 4 也可用） | 保留官方 5.4.274 内核与 boot 头；以完整 SK ramdisk + 官方 5.4.274 匹配模块构建，触摸、显示、电量、KeyMint、FBE 解密均已通过 |

### Root 说明

- **R13、R14 自带 root**，可直接搭配 **ReSukiSU 管理器**（如 `ReSukiSU v4.2.0-rc1 arm64-v8a`）使用。
- **OfficialBoot 不预置可用 root**；如果你想自己修复/集成 root，请使用 Official 这个版本。

### 首次刷入后无法解密的说明

如果刷入后手机系统开机引导还没走完就直接进入 SK，可能会出现“能进 SK 但不能解密”的情况，**这不是镜像不适配**。先让手机正常完成一次开机引导（进到系统桌面），之后再重启进入 SK，即可正常解密。

### 卡在开机第一屏 / 不进 SK 的说明

如果刷入 R14 或 OfficialBoot 后卡在第一屏、ADB 仍能看到 `recovery` 但 SK 界面没有启动，通常是 `misc` 分区里残留了 `bootonce-bootloader` 请求（之前执行过 `adb reboot bootloader` 或 fastboot 重启命令后会留下）。旧版 `sk-prepare.sh` 使用 `skyward handoff --check` 时会把这类请求留给 TWRP，导致 SK 不启动；现已改用 direct 模式的 `skyward --sk-menu-check`，可正常接管并进入 SK。R13 原本就使用该入口，无需修改；R14 与 OfficialBoot 已重新生成。

旧镜像如果遇到此问题，可先备份 `misc`，再在 recovery 里执行：

```text
adb shell dd if=/dev/zero of=/dev/block/by-name/misc bs=32 count=1 conv=notrunc
```

### 该刷 A 槽还是 B 槽？

先看当前活动槽，刷到活动槽即可：

```text
# 在 fastboot 中
fastboot getvar current-slot
# 输出 current-slot: a 就刷 boot_a；current-slot: b 就刷 boot_b

# 在系统或 SK recovery 中
adb shell getprop ro.boot.slot_suffix
# 输出 _a 对应 boot_a；_b 对应 boot_b
```

使用 `python tools/flash_sk.py --flash` 会自动按当前槽位刷入，不需要手动猜。SK 镜像本身不区分槽位，但**不要把 A/B 两个槽都刷掉，也不要随意 `fastboot --set-active` 切槽**：备用槽可能没有完整的系统、`vendor_boot`、`dtbo` 或 `vbmeta`，切过去可能直接卡 fastboot。有人反馈刷 A 槽卡 fastboot、刷 B 槽正常，常见原因就是机器当前活动槽其实是 B（A 是不完整的备用槽），或 A 槽配套分区与镜像不匹配；按 `current-slot` 刷活动槽即可。

### 系统兼容性说明

- **R14 6.18**：SK 恢复环境本身已验证可用；**6.18 内核目前仅在澎湃 4 上实测刷入成功，其他系统尚未测试**，非澎湃 4 不建议直接当作日常 boot 使用。
- **R13 5.4.302 和 OfficialBoot 5.4.274**：均为 5.4 系，基本适配常见系统，**澎湃 4 也能用**；官方澎湃 1（OS1.0.15）优先使用 **OfficialBoot 5.4.274**，可正常开机并保留 SK，R13 可按原流程使用。
- 刷入非对应系统前请先备份原 boot；**若刷后无法开机，刷回原 boot 即可**。

当前可刷 R13 镜像位于 `release/R13-stable-5.4.302/SK-haydn-R13-SK.img`（SHA-256 `269492f0a448cc23a3e1124e6e2bf55a0cd7de2943eb79b450a661cc94de0d80`）。
R14 镜像位于 `release/R14-candidate-6.18.65/SK-haydn-R14-SK.img`（SHA-256 `f83bb61ae677e8a3893a6a9d44b839fb892e0983a5cac81d0cee1c8d82e3473a`）。
官方 boot 注入镜像位于 `release/OfficialBoot-candidate-5.4.274/SK-haydn-official-5.4.274-SK.img`（SHA-256 `1c2ad52c8173ad738a08f5d149d8b72f06df24fe6ab9c9c3a7557814aedf5944`）。

GitHub Release 直链（192 MiB 镜像 + `.sha256`）：

- R13 稳定版：<https://github.com/WestBuilder/haydn-sk/releases/download/r13-stable-5.4.302/SK-haydn-R13-SK.img>
- R14 6.18 候选版：<https://github.com/WestBuilder/haydn-sk/releases/download/r14-candidate-6.18.65/SK-haydn-R14-SK.img>
- OfficialBoot 候选版：<https://github.com/WestBuilder/haydn-sk/releases/download/officialboot-candidate-5.4.274/SK-haydn-official-5.4.274-SK.img>

## 通用 boot 注入（一键脚本）

> **⚠️👉 如果 R13、R14、OfficialBoot 这三个现成镜像都不适配你的系统，别硬刷！**
> **请自行使用下面的 `tools/make_sk.py` 一键适配，或者直接把 `AI_WORKFLOW.md` 发给 AI，让 AI 按工作流生成适配你系统的 SK 镜像。**

```text
# 最简：自动搜索 ROM 目录/同目录 vendor_boot/已连接同内核设备
python tools/make_sk.py --boot stock-boot.img --rom-dir <ROM解包目录> -o SK-haydn-myboot-SK.img
# 已有匹配模块目录：
python tools/make_sk.py --boot stock-boot.img --module-dir my-modules -o SK-haydn-myboot-SK.img
```

`make_sk.py` 会自动补全 SK/TWRP 运行环境、寻找匹配模块、校验关键模块与 `vermagic`、生成 `.sha256`，失败会直接停止并说明缺少什么；可选 `--flash` 在制作成功后调用 `flash_sk.py` 刷入。底层仍可使用 `tools/inject_boot.py` 和 `tools/pull_modules.py`，详见 `docs/BOOT_INJECT.md`。

### 给 AI 模型适配

> **👉 不想自己调工具？直接使用 AI 工作流：把根目录的 `AI_WORKFLOW.md` 发给支持执行命令的 AI，让 AI 自动调用 `make_sk.py` 生成并校验适配镜像。**

直接把根目录的 `AI_WORKFLOW.md` 发给支持执行命令的 AI，或复制其中“直接复制给 AI 的提示词”，AI 会按固定工作流调用 `make_sk.py` 生成并校验镜像。

## 刷入

```text
python tools/flash_sk.py --check
python tools/flash_sk.py --flash
python tools/flash_sk.py --flash --both-slots
```

只拦截：机型不是 haydn、Bootloader 未解锁、boot 分区不是 192 MiB、镜像大小/签名尾部错误。
`.sha256` 只校验镜像文件完整性，不是底包哈希白名单。

## 解密链路

- UI (`sk_direct`) 通过 `/system/bin/skyward sk-helper` 走 SKD5 管道协议（`sk_protocol.rs` / `sk_client.rs`）。
- `sk-helper` 复用 `skyward-crypto::data`：
  - 先 `ensure_installed_version_for_keys()`：读取已安装槽位 `build.prop` 的 Android release / security patch / vendor security patch，必要时 `resetprop` 并重启 `keymaster-4-1`，使 KeyMint 与安装 ROM 的构建版本一致。
  - `open_without_credential()`：读取 metadata key、解开 DE/CE key，无锁屏时直接打开 user 0 CE 并绑定 `/sdcard`。
  - 有锁屏时按 `Closed.lock` 映射 PIN/Password/Pattern，等待输入后调用 `data::unlock()` 经 Gatekeeper/KeyMint 验密；错误只回 `Retry`，不清数据。
  - 兼容官方旧 keyblob：自动剥离 `pKMblob\0` 前缀（`keystore.rs` / `keystore2.rs` / `data.rs`）。
  - 明文 F2FS `/data`（如旧 OS4.0 包）自动直挂原分区并绑定 `/sdcard` 作为兜底。

## 上游贡献说明

- **SK 基础方案贡献**：上游 [`kirklin`](https://github.com/kirklin) 的 Skyward / SK 项目提供了 recovery 前端、UI、模块和基础架构。本项目在其基础上补齐了 haydn 这种 **Virtual A/B、无独立 recovery 分区** 机型的整套适配方案（见 `docs/UPSTREAM_KIRKLIN.md`）。
- **R13 5.4 内核贡献**：R13 稳定版使用的 `5.4.302-HoshinoNeko` 内核来自 **HoshinoNeko**；本项目在其内核与 SK 运行环境上完成 haydn 适配、FBE 解密、保留/回刷 SK 与打包封装。
- **6.18 内核贡献**：R14 使用 [`momo54181/android_kernel_xiaomi_sm8350_haydn-6.18`](https://github.com/momo54181/android_kernel_xiaomi_sm8350_haydn-6.18) 的 Linux 6.18 haydn 内核与模块化驱动，本项目只取其内核能力，并在 SK recovery 侧完成模块打包与适配（见 `docs/KERNEL_6.18.md`）。

## 目录

- `release/README.md`：三个发布文件夹的说明和刷回原 boot 提示
- `README.en.md`：英文版 README
- `release/R13-stable-5.4.302/`：稳定版（5.4.302，已实机验证）
- `release/R14-candidate-6.18.65/`：6.18 内核版（已实机验证）
- `release/OfficialBoot-candidate-5.4.274/`：官方 OS1.0.15 boot 注入版（已实机验证）
- `tools/make_sk.py`：一键制作 + 自动找模块 + 校验 + 可选刷入
- `tools/inject_boot.py`：通用 K40 Pro boot 注入工具（自动补全 SK/TWRP 环境、模块与 vermagic 校验）
- `tools/pull_modules.py`：从 ADB 设备拉取与当前系统内核匹配的 recovery 模块目录
- `tools/flash_sk.py`：刷入脚本
- `AI_WORKFLOW.md`：可直接发给 AI 模型的适配工作流与提示词
- `reference/skyward-r13/`：R13 Rust 源码参考快照
- `docs/`：上游贡献方案、6.18 内核说明、boot 注入和构建文档

> **注意：文件名带 `-SK.img` 后缀的都是注入 SK 的 recovery 镜像，不是官方原版 boot，不能用于恢复原厂 boot。刷入前先备份原 boot；若刷后不开机，请刷回原 boot。**

## 许可与致谢

- Skyward/SK 基础方案：© kirklin 及上游贡献者，遵循其原始许可。
- R13 5.4.302 内核：© HoshinoNeko 及上游贡献者，遵循其原始许可与 GPL 义务。
- Linux 6.18 haydn 内核：© momo54181 及 Linux/Android 内核贡献者，GPL-2.0。
- 本项目仅分发自行构建的恢复镜像与 patch/脚本；内核源代码请遵循 GPL-2.0 从其上游仓库获取。