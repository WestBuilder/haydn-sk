# R13-stable-5.4.302

- 含义：R13 稳定版 SK recovery，使用 5.4.302 内核，已实机验证。
- 镜像：`SK-haydn-R13-SK.img`
- SHA-256：`269492f0a448cc23a3e1124e6e2bf55a0cd7de2943eb79b450a661cc94de0d80`
- 适用：日常首选，支持无密码/有密码 FBE 解密、明文 `/data` 兜底、刷包后保留 SK；5.4 系基本适配常见系统，澎湃 4 也可用。
- Root：**自带 root**，可直接搭配 ReSukiSU 管理器（如 `ReSukiSU v4.2.0-rc1 arm64-v8a`）使用。
- 注意：**若刷后不开机，刷回原 boot。**