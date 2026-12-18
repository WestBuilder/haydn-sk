# 构建说明

## R13（当前稳定版）

源码快照位于 `reference/skyward-r13/`，原始构建脚本在 haydn-hybrid workspace 的 `test5/haydn-r13/` 中维护。

- 前台：`skyward` Rust 交叉编译（Android arm64）。
- 解密 helper：`skyward sk-helper`（Rust，SKD5 协议）。
- 打包：`make_r13.py` / `pack_r13.py`，输出 192 MiB `SK-haydn.img`。
- 离线校验：host UI、协议、ARM64 运行库、ELF 依赖、镜像重建与 SHA-256 校验。

## 官方 boot 版本

输入：官方 `OS1.0.15.0.UKKCNXM` 的 `images/boot.img`，SHA-256 `12039da95333f2186ed507e7f405b7be4d8f7336f5c61c05e11d3df7bb3eb7e1`，内核 5.4.274-qgki-gcc3ec22f5061。

构建时需要把官方 boot 头和内核原样保留，只替换 recovery ramdisk 为 SK 环境，并适配其 ramdisk 模块布局（官方为 `vendor/lib/modules/`，不是旧底的 `vendor/lib/modules/1.1/`）。

## R14（6.18 内核）

见 `docs/KERNEL_6.18.md`。