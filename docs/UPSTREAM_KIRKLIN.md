# 上游 kirklin SK：haydn Virtual A/B 适配贡献说明

## 背景

Redmi K40 Pro / Mi 11i（`haydn`）使用 **Virtual A/B** 分区方案，没有独立 `recovery` 分区，recovery 镜像只能放在 `boot` 分区（`boot_a` / `boot_b`）中，系统正常启动也使用同一分区。常规机型把 SK recovery 刷进独立 recovery 分区的方案在 haydn 上不可用。

上游 Skyward SK 当前没有提供 haydn 这类 Virtual A/B 机型的完整适配方案。本项目在保留上游 SK 基础架构的前提下，补齐了以下内容，可作为面向 `kirklin` 上游的适配方案贡献。

## 本项目的适配要点

1. **单 boot 分区 SK 启动**
   - 直接制作 192 MiB 的 `boot` 镜像（`SK-haydn-R13-SK.img`），保留原机 boot 头和内核，替换 ramdisk 为 SK 恢复环境。
   - `init` 服务改为 `/system/bin/skyward --sk-direct`，保留原 recovery socket/domain；`recovery` 服务 `disabled + oneshot`。
   - 同时保留 `sk_prepare` 一次性启动脚本，按依赖顺序加载 recovery 所需模块并设置属性。

2. **Virtual A/B 槽位与刷入**
   - `flash_sk.py` 通过 fastboot `current-slot` 或 ADB `ro.boot.slot_suffix` 判断 `boot_a` / `boot_b`。
   - 只按机型 `haydn` 与 boot 分区大小 192 MiB 判定，不按系统版本、ROM 构建号或底包哈希拒绝。
   - 支持 `--both-slots`；ADB 处于 `recovery` 状态时也允许重刷当前槽位。

3. **FBE + metadata encryption 解密链路**
   - `sk-client`/`sk-protocol` 使用 SKD5 帧协议（`SKD5P/N/G/U/L/O/R/E`），UI 与 helper 解耦。
   - 按已安装系统槽位的 `build.prop` 动态对齐 `ro.build.version.release`、`ro.build.version.security_patch`、`ro.vendor.build.security_patch`，必要时重启 `keymaster-4-1`，避免 KeyMint 返回 `KEY_REQUIRES_UPGRADE`。
   - 读取 metadata key → DE key → CE key；无锁屏直接打开、有锁屏交给 Gatekeeper 校验凭证后打开；兼容旧 `pKMblob\0` 前缀 keyblob。
   - 无密码 FBE、带密码 FBE、未加密明文 F2FS `/data` 三条路径均支持。

4. **刷包后保留 SK**
   - 安装 ZIP 前缓存当前 boot 中的 SK 镜像；安装成功后默认勾选“重新刷入 SK”，不重启直接回刷并校验；失败会拦截退出，防止重启后丢失 recovery。

## 建议的上游集成方式

- 将 `sk_helper` 作为 Android 目标下的一个隐藏子命令（`skyward sk-helper`），由 `sk_client` 启动，替换平台强绑定的旧 C++ `sk-decrypt`。
- 将 `ensure_installed_version_for_keys()` 移入 recovery 启动/helper 初始化路径，而非只在 CLI 路径调用。
- 将 `haydn` 的 boot 镜像生成脚本、模块列表校验、刷入脚本作为设备 profile 纳入上游设备目录。
- 在文档中标注：Virtual A/B 无独立 recovery 分区机型需要“boot 内嵌 recovery ramdisk + 保留回刷”模式，而不能按常规 recovery 分区流程处理。

## 贡献声明

- 本项目 **SK 基础方案来自上游 kirklin 的 Skyward/SK 项目**，本项目在其基础上完成 haydn 机型适配与验证，不主张上游原有代码版权。
- 本项目新增的 haydn 适配代码、脚本和文档可按上游项目相同许可提交/合并。