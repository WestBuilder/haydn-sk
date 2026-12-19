# OfficialBoot-candidate-5.4.274

- 含义：基于官方 `OS1.0.15.0.UKKCNXM` 的 `boot.img` 注入 SK 的版本，保留官方 5.4.274 内核和 boot 头；ramdisk 改用完整 SK/TWRP 运行环境，模块使用来自系统 `vendor` 分区且 vermagic 为 `5.4.274-qgki-gcc3ec22f5061` 的匹配模块。
- 镜像：`SK-haydn-official-5.4.274-SK.img`
- SHA-256：`1c2ad52c8173ad738a08f5d149d8b72f06df24fe6ab9c9c3a7557814aedf5944`
- 状态：已实机验证。进入 SK UI、触摸/显示、电量节点、KeyMint 4.1、FBE 解密均已通过；内核与官方 boot 完全一致。
- 修复：`sk-prepare.sh` 改用 direct 模式 `skyward --sk-menu-check`，兼容 `misc` 残留 `bootonce-bootloader`，避免刷后卡在开机第一屏、SK UI 不启动。
- 兼容性：5.4 系，基本适配常见系统，澎湃 4 也可用；官方澎湃 1（OS1.0.15）优先使用本版本。
- Root：**不预置可用 root**；适合想自己修复/集成 root 的用户，如需自行修复 root 请使用本版本。
- 注意：**该文件是注入 SK 后的 recovery 镜像，不是官方原版 boot，不能用于恢复原厂 boot；恢复原厂请刷自己备份的原 `boot.img` 或官方 fastboot 包里的 `boot.img`。若刷后不开机，刷回原 boot。**