# 构建说明

## R13（当前稳定版）

源码快照位于 `reference/skyward-r13/`，原始构建脚本在 haydn-hybrid workspace 的 `test5/haydn-r13/` 中维护。

- 前台：`skyward` Rust 交叉编译（Android arm64）。
- 解密 helper：`skyward sk-helper`（Rust，SKD5 协议）。
- 打包：`make_r13.py` / `pack_r13.py`，输出 192 MiB `SK-haydn-R13-SK.img`。
- 离线校验：host UI、协议、ARM64 运行库、ELF 依赖、镜像重建与 SHA-256 校验。

## 官方 boot 版本

输入：官方 `OS1.0.15.0.UKKCNXM` 的 `images/boot.img`，SHA-256 `12039da95333f2186ed507e7f405b7be4d8f7336f5c61c05e11d3df7bb3eb7e1`，内核 5.4.274-qgki-gcc3ec22f5061；配套 `vendor_boot.img`。

使用通用注入工具构建：

```text
python tools/inject_boot.py \
  --stock D:/Download/1/2/3/images/boot.img \
  --vendor-boot D:/Download/1/2/3/images/vendor_boot.img \
  --sk-image release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  -o release/OfficialBoot-candidate-5.4.274/SK-haydn-official-5.4.274-SK.img
```

当前产物 `release/OfficialBoot-candidate-5.4.274/SK-haydn-official-5.4.274-SK.img`（SHA-256 `3d46f901955cf960b86e4af04454201427acee70cddf85b63618668aceada24f`）已离线生成并通过镜像结构/刷入脚本检查，内核与官方 boot 完全一致；但官方 stock ramdisk 没有 TWRP 的 keymaster/gatekeeper 服务栈，且缺少触摸/电量模块，实机 FBE 解密和触摸可能不可用，详见 `docs/BOOT_INJECT.md`。

## R14（6.18 内核）

使用 `momo54181/android_kernel_xiaomi_sm8350_haydn-6.18` 的发布资产：

- 内核：release `v6.18.65-82mod` 的 `Haydn-6.18.65-82mod-AnyKernel3.zip` 内 `Image`
  （SHA-256 `6c49e252fb2651723765065cb8688f798641017c5e7041e678fd3a95cacdf92b`）。
- 模块：同 release 的 `vendor_boot.img`（82 个 6.18 模块）和 `boot.img`。
- 构建命令：

```text
python tools/inject_boot.py \
  --stock <haydn-boot-v3-base.img> \
  --kernel Image \
  --vendor-boot vendor_boot-6.18.img \
  --sk-image release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  -o release/R14-candidate-6.18.65/SK-haydn-R14-SK.img
```

当前已生成候选镜像 `release/R14-candidate-6.18.65/SK-haydn-R14-SK.img`（SHA-256 `09d801a9d3b0f17ea94fe19d2bbdb653addc1c4faed7370302f0c6d92c19fc07`），内核与模块 vermagic 均为 `6.18.65-android17-5-g18a4cdc8899c`，但尚未实机验证。

注意：release 资产文件外层带 multipart 表单头，下载后需从 `VNDRBOOT`/`ANDROID!` 魔数处截取原始镜像长度后再使用。