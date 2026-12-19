# R14-candidate-6.18.65

- 含义：R14 候选版，把 momo54181 的 Linux 6.18.65 haydn 内核和 recovery 所需模块接入 R13 SK 环境。
- 镜像：`SK-haydn-R14-SK.img`
- SHA-256：`09d801a9d3b0f17ea94fe19d2bbdb653addc1c4faed7370302f0c6d92c19fc07`
- 内核：6.18.65-android17-5-g18a4cdc8899c（取自上游 release `Haydn-6.18.65-82mod-AnyKernel3.zip` 的 `Image`）
- 状态：已生成离线镜像，尚未实机验证。
- Root：**自带 root**，可直接搭配 ReSukiSU 管理器（如 `ReSukiSU v4.2.0-rc1 arm64-v8a`）使用。
- 注意：**若刷后不开机，刷回原 boot。**