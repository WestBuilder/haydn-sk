# 构建说明

## R13（当前稳定版）

源码快照位于 `reference/skyward-r13/`，原始构建脚本在 haydn-hybrid workspace 的 `test5/haydn-r13/` 中维护。

- 前台：`skyward` Rust 交叉编译（Android arm64）。
- 解密 helper：`skyward sk-helper`（Rust，SKD5 协议）。
- 打包：`make_r13.py` / `pack_r13.py`，输出 192 MiB `SK-haydn-R13-SK.img`。
- 离线校验：host UI、协议、ARM64 运行库、ELF 依赖、镜像重建与 SHA-256 校验。

## 官方 boot 版本

输入：官方 `OS1.0.15.0.UKKCNXM` 的 `images/boot.img`，SHA-256 `12039da95333f2186ed507e7f405b7be4d8f7336f5c61c05e11d3df7bb3eb7e1`，内核 5.4.274-qgki-gcc3ec22f5061；模块从同版本系统的 `/vendor/lib/modules` 提取（该目录模块 vermagic 均为 `5.4.274-qgki-gcc3ec22f5061`）。

官方 stock ramdisk 缺少 TWRP 的 `qseecomd / keymaster-4.1 / gatekeeper` 服务栈和显示/触摸/电量模块，因此不能只把 SK 文件覆盖进去；构建时保留官方 boot 头与官方 5.4.274 内核，使用 `--ramdisk-donor` 借用 R13 的完整 SK ramdisk，再用 `--module-dir` 换入官方 5.4.274 匹配模块：

```text
# 从已启动的同版本系统/恢复环境拉取模块（必需模块 + modules.dep）
adb pull /vendor/lib/modules/modules.dep official-5.4.274-modules/
adb pull /vendor/lib/modules/msm_drm.ko official-5.4.274-modules/
# 其余按 modules.dep 闭包拉取：xiaomi_touch focaltech_touch q6_pdr_dlkm
# q6_notifier_dlkm snd_event_dlkm apr_dlkm adsp_loader_dlkm exfat
# qti_battery_charger_main

python tools/inject_boot.py \
  --stock D:/Download/1/2/3/images/boot.img \
  --module-dir official-5.4.274-modules \
  --ramdisk-donor release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  --sk-image release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  -o release/OfficialBoot-candidate-5.4.274/SK-haydn-official-5.4.274-SK.img
```

当前产物 `release/OfficialBoot-candidate-5.4.274/SK-haydn-official-5.4.274-SK.img`（SHA-256 `8084ca02d3445a094461364733e494f47af262e797c2ce57236fcc8011ce5c1d`）已实机验证：内核与官方 boot 完全一致，能进入 SK UI，触摸/显示、电量、KeyMint 4.1、FBE 解密均正常。

## R14（6.18 内核）

使用 `momo54181/android_kernel_xiaomi_sm8350_haydn-6.18` 的发布资产：

- 内核：release `v6.18.65-82mod` 的 `Haydn-6.18.65-82mod-AnyKernel3.zip` 内 `Image`
  （SHA-256 `6c49e252fb2651723765065cb8688f798641017c5e7041e678fd3a95cacdf92b`）。
- 模块：同 release 的 `vendor_boot.img`（82 个 6.18 模块）和 `boot.img`。
- 基线 ramdisk：`D:\YUN\_build\stock_boot.img`（5.4.302-HoshinoNeko base，SHA-256 `5909E848F36D861F36F64560FDDE9C4EA28DB9BBC344234183CE9FD9772EA372F`）。
- 构建命令：

```text
python tools/inject_boot.py \
  --stock stock_boot.img \
  --kernel Image \
  --vendor-boot vendor_boot.raw.img \
  --sk-image release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  -o release/R14-candidate-6.18.65/SK-haydn-R14-SK.img
```

当前已验证镜像 `release/R14-candidate-6.18.65/SK-haydn-R14-SK.img`（SHA-256 `ca54c084e75e96ecd89267ac4bbab0f30d2f0f6ac334bd7807da7cfc24f0626c`）：内核与模块 vermagic 均为 `6.18.65-android17-5-g18a4cdc8899c`；已实机验证 SK UI、触摸/显示、模块加载、ADSP/电量节点、KeyMint 与 FBE 解密。

注意：模块按目标 ramdisk 现有目录 `vendor/lib/modules/1.1` 原地替换；`msm_drm` 会从 `/proc/cmdline` 提取 `msm_drm.*` 参数后 `insmod`；启动脚本会在加载 ADSP 前 `setenforce 0`，并把电量节点等待时间延长到 15 秒，避免 6.18 下 SELinux 拦截固件加载及过早卸载 `/firmware`。

注意：release 资产文件外层带 multipart 表单头，下载后需从 `VNDRBOOT`/`ANDROID!` 魔数处截取原始镜像长度后再使用。