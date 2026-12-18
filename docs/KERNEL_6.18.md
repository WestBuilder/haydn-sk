# Linux 6.18 haydn 内核接入说明

## 上游内核仓库

- 仓库：`https://github.com/momo54181/android_kernel_xiaomi_sm8350_haydn-6.18`
- 分支：`main`
- 当前基线：Linux 6.18.65，haydn（SM8350）平台 bring-up，含显示/视频/GPU/触摸/指纹/充电/音频/USB/NFC 等模块化驱动，以及 `scripts/haydn/pack.py` 打包脚本。
- 发布：`v6.18.65-82mod`（`boot.img`、`vendor_boot.img`、`Haydn-6.18.65-82mod-AnyKernel3.zip`）。

## 本项目拿什么

只取 6.18 内核及 recovery 所需内核模块（保留 GPL-2.0 归属，不合并其 KernelSU/Android 系统侧改动作为 SK 功能）。

## R14 接入方式（已生成候选镜像）

1. 内核镜像取自发布包 `Haydn-6.18.65-82mod-AnyKernel3.zip` 内的 `Image`，SHA-256 `6c49e252fb2651723765065cb8688f798641017c5e7041e678fd3a95cacdf92b`，UTS 版本 `6.18.65-android17-5-g18a4cdc8899c`。
2. 模块取自同 release 的 `vendor_boot.img`，筛选 recovery 所需的 6.18 模块复制到 SK ramdisk 的 `vendor/lib/modules/vendor/`，避免 5.4 旧模块混入。
3. 通过 `tools/inject_boot.py --kernel Image --vendor-boot vendor_boot.raw.img` 把 6.18 内核和模块打包进 192 MiB boot v3 镜像，保留 R13 的 SK 运行环境与解密 helper。
4. 已核对：内核与模块 vermagic 均为 `6.18.65-android17-5-g18a4cdc8899c`；镜像 SHA-256 `09d801a9d3b0f17ea94fe19d2bbdb653addc1c4faed7370302f0c6d92c19fc07`。
5. 仍需实机验证：进 SK、触摸/显示/USB、挂载 `/data`、FBE 解密（无密码/有密码）、刷包后保留 SK。

注意：上游 release 资产外层带 multipart 表单包装，不是裸 `.img`；需要从 `VNDRBOOT`/`ANDROID!` 魔数处截取原始分区长度。

## 贡献声明

R14 的 6.18 内核代码与内核模块来自 momo54181 的 `android_kernel_xiaomi_sm8350_haydn-6.18` 仓库，遵循 GPL-2.0；本项目负责 SK recovery 侧的内核集成、模块筛选与打包脚本。