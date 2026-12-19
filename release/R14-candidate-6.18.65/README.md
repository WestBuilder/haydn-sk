# R14-candidate-6.18.65

- 含义：R14 候选版，把 momo54181 的 Linux 6.18.65 haydn 内核和 recovery 所需模块接入 R13 SK 环境。
- 镜像：`SK-haydn-R14-SK.img`
- SHA-256：`f83bb61ae677e8a3893a6a9d44b839fb892e0983a5cac81d0cee1c8d82e3473a`
- 内核：6.18.65-android17-5-g18a4cdc8899c（取自上游 release `Haydn-6.18.65-82mod-AnyKernel3.zip` 的 `Image`）
- 状态：SK recovery 已实机验证。进入 SK UI、触摸/显示、6.18 模块加载与真实面板绑定、ADSP/pmic_glink 拉起电量节点（battery/usb/wireless）、KeyMint 4.1、FBE 解密均已通过。
- 兼容性：**6.18 目前仅在澎湃 4 上实测刷入并正常开机成功，其他系统尚未测试**；非澎湃 4 不建议直接作为日常 boot 使用。
- 修复要点：模块按 ramdisk 实际目录 `vendor/lib/modules/1.1` 原地替换；`msm_drm` 按 `/proc/cmdline` 的 `msm_drm.*` 参数加载；启动时 `setenforce 0`，在卸载 `/firmware` 前等待电量节点（15 秒），解决 6.18 下 SELinux 拦截固件加载导致 ADSP 离线、无电量节点的问题。`sk-prepare.sh` 改用 direct 模式 `skyward --sk-menu-check`，兼容 `misc` 残留 `bootonce-bootloader`，避免卡在开机第一屏、SK UI 不启动。
- Root：**自带 root**，可直接搭配 ReSukiSU 管理器（如 `ReSukiSU v4.2.0-rc1 arm64-v8a`）使用。
- 注意：**若刷后不开机，刷回原 boot。**