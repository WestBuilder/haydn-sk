# OfficialBoot-candidate-5.4.274

- 含义：基于官方 `OS1.0.15.0.UKKCNXM` 的 `boot.img` 注入 SK 的候选版，保留官方 5.4.274 内核和 boot 头。
- 镜像：`SK-haydn-official-5.4.274.img`
- SHA-256：`3d46f901955cf960b86e4af04454201427acee70cddf85b63618668aceada24f`
- 状态：已生成离线镜像，未实机验证。
- 限制：官方 stock ramdisk 缺少触摸/电量模块和 TWRP 的 keymaster/qseecomd 服务栈，触摸、电量和 FBE 解密可能不完整。
- 注意：**若刷后不开机，刷回原 boot。**