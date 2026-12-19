# Linux 6.18 haydn 内核接入说明

## 兼容性说明

- R14 的 6.18 内核目前仅在 **澎湃 4** 上实测刷入并正常开机成功；其他系统尚未测试，非澎湃 4 不建议直接作为日常 boot 使用。
- 澎湃 1（官方 OS1.0.15）请使用 **OfficialBoot 5.4.274**；R13 5.4.302 与 OfficialBoot 均为 5.4 系，基本适配常见系统，**澎湃 4 也能用**。
- 6.18 与 5.4 系差异较大，跨系统刷入前请先备份原 boot；若刷后无法开机，刷回原 boot 即可。

## 上游内核仓库

- 仓库：`https://github.com/momo54181/android_kernel_xiaomi_sm8350_haydn-6.18`
- 分支：`main`
- 当前基线：Linux 6.18.65，haydn（SM8350）平台 bring-up，含显示/视频/GPU/触摸/指纹/充电/音频/USB/NFC 等模块化驱动，以及 `scripts/haydn/pack.py` 打包脚本。
- 发布：`v6.18.65-82mod`（`boot.img`、`vendor_boot.img`、`Haydn-6.18.65-82mod-AnyKernel3.zip`）。

## 本项目拿什么

只取 6.18 内核及 recovery 所需内核模块（保留 GPL-2.0 归属，不合并其 KernelSU/Android 系统侧改动作为 SK 功能）。

## R14 接入方式（已实机验证）

1. 内核镜像取自发布包 `Haydn-6.18.65-82mod-AnyKernel3.zip` 内的 `Image`，SHA-256 `6c49e252fb2651723765065cb8688f798641017c5e7041e678fd3a95cacdf92b`，UTS 版本 `6.18.65-android17-5-g18a4cdc8899c`。
2. 模块取自同 release 的 `vendor_boot.img`，筛选 recovery 所需的 6.18 模块，按目标 ramdisk 现有目录 `vendor/lib/modules/1.1/` 原地替换同名 5.4 旧模块，避免 vermagic 不匹配。
3. 通过 `tools/inject_boot.py --kernel Image --vendor-boot vendor_boot.raw.img` 把 6.18 内核和模块打包进 192 MiB boot v3 镜像，保留 R13 的 SK 运行环境与解密 helper。
4. 已核对：内核与模块 vermagic 均为 `6.18.65-android17-5-g18a4cdc8899c`；镜像 SHA-256 `f83bb61ae677e8a3893a6a9d44b839fb892e0983a5cac81d0cee1c8d82e3473a`；`sk-prepare.sh` 使用 `skyward --sk-menu-check`（兼容 `misc` 残留 `bootonce-bootloader`）。
5. 已实机验证：进入 SK UI，触摸/显示正常（`msm_drm` 按 `/proc/cmdline` 中 `msm_drm.*` 参数加载并绑定真实面板 `k11_38_08_0a_dsc_cmd`）；ADSP 上线、`qti_battery_charger` 绑定、`/sys/class/power_supply/{battery,usb,wireless}` 正常；KeyMint 4.1 可用；FBE 解密通过，`/data` 可读、`0 users still closed`。
6. 关键修复：`sk-prepare.sh` 开头 `setenforce 0`（原 Enforcing 下内核固件加载 `-13`，ADSP 无法启动）；`init.recovery.qcom.rc` 在写 `/sys/kernel/boot_adsp/boot` 前 `setenforce 0`，并把电量节点等待从默认 5 秒延长到 15 秒，避免提前卸载 `/firmware`。此前模块写到不存在的 `vendor/lib/modules/vendor/` 的 bug 也已修复。

注意：上游 release 资产外层带 multipart 表单包装，不是裸 `.img`；需要从 `VNDRBOOT`/`ANDROID!` 魔数处截取原始分区长度。

## 贡献声明

R14 的 6.18 内核代码与内核模块来自 momo54181 的 `android_kernel_xiaomi_sm8350_haydn-6.18` 仓库，遵循 GPL-2.0；本项目负责 SK recovery 侧的内核集成、模块筛选与打包脚本。