# Linux 6.18 haydn 内核接入说明

## 上游内核仓库

- 仓库：`https://github.com/momo54181/android_kernel_xiaomi_sm8350_haydn-6.18`
- 分支：`main`
- 当前基线：Linux 6.18.65，haydn（SM8350）平台 bring-up，含显示/视频/GPU/触摸/指纹/充电/音频/USB/NFC 等模块化驱动，以及 `scripts/haydn/pack.py` 打包脚本。

## 本项目拿什么

只取 6.18 内核及 recovery 所需内核模块（保留 GPL-2.0 归属，不合并其 KernelSU/Android 系统侧改动作为 SK 功能）。

## R14 接入要点（适配中）

1. 使用与内核 6.18 匹配的 AOSP clang/LLVM 工具链，按上游 `build.sh` 编译 `Image.gz` 和模块。
2. 模块需要从 `vendor_boot` 的方案改成进入 SK 的单一 boot ramdisk（haydn Virtual A/B 只刷 `boot` 分区），路径与 `sk-prepare.sh` 的加载顺序需适配。
3. 把 6.18 `Image.gz` 替换进 SK boot 头，并更新 R6/R13 的镜像校验、模块依赖和 ELF 检查。
4. 实机验证项：进 SK、触摸/显示/USB、挂载 `/data`、FBE 解密（无密码/有密码）、刷包后保留 SK。

当前 R13 仍为 5.4.302 内核的稳定版本；6.18（R14）编译和实机验证完成后再发布新镜像。

## 贡献声明

R14 的 6.18 内核代码来自 momo54181 的 `android_kernel_xiaomi_sm8350_haydn-6.18` 仓库，遵循 GPL-2.0；本项目负责 SK recovery 侧的内核集成、模块打包与解密验证。