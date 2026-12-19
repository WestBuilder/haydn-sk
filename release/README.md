# Release 目录说明

本目录下三个文件夹对应三个可刷入版本，按稳定性从高到低排列：

| 文件夹 | 含义 | 内核 | 状态 |
|---|---|---|---|
| `R13-stable-5.4.302` | 稳定版 SK recovery，日常首选 | 5.4.302 (HoshinoNeko) | 已实机验证（OS1.0.15 FBE 无密码解密、刷包后保留 SK） |
| `R14-candidate-6.18.65` | 6.18 内核接入候选版 | 6.18.65 (momo54181) | 已生成离线镜像，未实机验证 |
| `OfficialBoot-candidate-5.4.274` | 官方 OS1.0.15 `boot.img` 注入 SK 的候选版 | 5.4.274-qgki（官方原版） | 已生成离线镜像，未实机验证；缺触摸/电量模块与 keymaster 栈 |

## 注意

**刷入前请先备份当前槽位的原 `boot.img`。若刷后不开机，请刷回原 `boot`。**

示例（fastboot，先用 `fastboot getvar current-slot` 确认当前槽位）：

```text
fastboot flash boot_a stock-boot_a.img
fastboot flash boot_b stock-boot_b.img
```

不要同时把 `boot_a` 和 `boot_b` 都覆盖成未验证镜像，至少保留一个可以恢复的原 boot。