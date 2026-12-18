# Haydn SK — Skyward recovery for Redmi K40 Pro / Mi 11i (haydn)

一个面向 **haydn（Redmi K40 Pro / Mi 11i，M2012K11C）** 的 SK recovery 项目，重点解决：

- K40 Pro 属于 **Virtual A/B**，没有独立 `recovery` 分区，recovery 只能从 `boot_a/boot_b` 启动（`boot.img` 自带 recovery ramdisk）。
- 官方/官改系统的 **FBE + metadata encryption + 锁屏密码** 解密。
- 刷完 ROM 后默认自动保留并回刷 SK（`retain_sk`）。
- 统一刷入镜像：只按机型 `haydn` 判断，不按系统版本、底包或哈希拒绝。
- 正在接入 momo54181 的 **Linux 6.18 haydn 内核**（R14）。

## 版本

| 版本 | 内核 | 状态 | 说明 |
|---|---|---|---|
| R13 | 5.4.302 (HoshinoNeko) | 已实机验证 | OS1.0.15 FBE 无密码自动解密已通过；保留/回刷 SK 保留；带 Rust SKD5 helper 和明文 `/data` 兜底 |
| R14 | 6.18.65 (momo54181) | 接入中 | 使用 `momo54181/android_kernel_xiaomi_sm8350_haydn-6.18` 内核及其模块 |
| Official-Boot | 官方 `OS1.0.15.0.UKKCNXM` boot (5.4.274) | 接入中 | 基于官方 `D:\Download\1\2\3\images\boot.img` (`12039da9…`) 生成 SK 镜像 |

当前可刷 R13 镜像位于 `release/R13/SK-haydn.img`（SHA-256 `269492f0a448cc23a3e1124e6e2bf55a0cd7de2943eb79b450a661cc94de0d80`）。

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
- **6.18 内核贡献**：R14 使用 [`momo54181/android_kernel_xiaomi_sm8350_haydn-6.18`](https://github.com/momo54181/android_kernel_xiaomi_sm8350_haydn-6.18) 的 Linux 6.18 haydn 内核与模块化驱动，本项目只取其内核能力，并在 SK recovery 侧完成模块打包与适配（见 `docs/KERNEL_6.18.md`）。

## 目录

- `release/R13/`：可刷镜像、SHA-256、签名记录
- `tools/`：刷入脚本
- `reference/skyward-r13/`：R13 Rust 源码参考快照
- `docs/`：上游贡献方案、6.18 内核说明、构建文档

## 许可与致谢

- Skyward/SK 基础方案：© kirklin 及上游贡献者，遵循其原始许可。
- Linux 6.18 haydn 内核：© momo54181 及 Linux/Android 内核贡献者，GPL-2.0。
- 本项目仅分发自行构建的恢复镜像与 patch/脚本；内核源代码请遵循 GPL-2.0 从其上游仓库获取。