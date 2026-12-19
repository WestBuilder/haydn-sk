# 通用 K40 Pro boot 注入

`tools/inject_boot.py` 用于把 R13 SK 运行文件注入到任意 haydn（Redmi K40 Pro / Mi 11i）
192 MiB `boot.img`，保留目标 boot 的内核、boot 头和原有 ramdisk 文件，不需要等每个系统包单独适配。

## 用法

```text
python tools/inject_boot.py \
  --stock stock-boot.img \
  --sk-image release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  --vendor-boot vendor_boot.img \
  -o SK-haydn-injected.img
```

也可以替换内核或指定匹配模块目录：

```text
python tools/inject_boot.py \
  --stock reference-boot.img \
  --kernel Image \
  --vendor-boot vendor_boot-6.18.img \
  --sk-image release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  -o SK-haydn-R14-SK.img
```

官方 stock ramdisk 缺少 TWRP 解密栈时，可以借用完整 SK ramdisk，并指定与目标内核匹配的模块目录：

```text
python tools/inject_boot.py \
  --stock official-boot.img \
  --ramdisk-donor release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  --module-dir official-5.4.274-modules \
  --sk-image release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  -o SK-haydn-official-5.4.274-SK.img
```

## 工具做了什么

- 校验输入必须是 192 MiB、boot header v3 / 1580 字节的 haydn boot。
- 从源 SK 镜像提取 `skyward`、`sk-decrypt`、`skyward-haydn.toml`、字体和 recovery 配置。
- 保留目标 boot 的内核，除非显式传入 `--kernel`；传入 `--ramdisk-donor` 时改用该镜像的完整 ramdisk（保留目标 boot 头和内核）。
- 默认保留目标 ramdisk 里的原厂 init、recovery 二进制和模块，只合并 SK 文件。
- 删除目标其他 `.rc` 中的 `service recovery` 定义，强制 `.rc` 导入
  `/init.recovery.service.rc`，启动 `/system/bin/skyward --sk-direct`；同时注入 `setenforce 0`，在加载 ADSP 前解除 SELinux 拦截，并把 `/sys/class/power_supply/battery` 等待时间设为 15 秒。
- 动态生成 `sk-prepare.sh`：按目标 ramdisk 实际存在的模块目录加载
  `msm_drm / xiaomi_touch / focaltech_touch / q6_* / apr / adsp / battery`，
  可选加载 `exfat`；模块原地替换到目标已有模块目录（如 `vendor/lib/modules/1.1/`），并按 `modules.dep` 拓扑加载。
- `msm_drm` 缺少面板模块参数时，自动从 `/proc/cmdline` 提取所有 `msm_drm.*` 参数后 `insmod`。
- 传入 `--vendor-boot` 时，把 vendor_boot 的 `.ko` 复制到目标模块目录；传入 `--module-dir` 时从指定目录读取 `.ko` + `modules.dep`。改内核或 `--ramdisk-donor` 时只使用这些匹配模块，避免旧内核模块混入。
- 输出 192 MiB 镜像、`.sha256`，最后 4 KiB 写入无签名标记
  `haydn-sk/injected-haydn/1`；`flash_sk.py` 同时接受 R13 签名记录和该标记。

## 已知边界

- 注入只保证镜像结构、启动配置和文件完整；**不能凭空补出不存在的内核模块**。
  如果目标 boot / vendor_boot 没有触摸、显示或电量模块，工具会列出缺失模块，
  这类镜像仍可能需要从对应系统包的 `vendor_dlkm`/`vendor` 分区补模块后再注入。
- 官方 stock boot ramdisk 没有 TWRP 的 `qseecomd / keymaster-4-1 / gatekeeper-1-0`
  服务栈；如果只注入 SK 文件，SK UI 能启动，但触摸/电量和 FBE 解密可能失败。
  完整解密应使用 `--ramdisk-donor` 借用带 TWRP/SK 运行环境的 ramdisk，并配合 `--module-dir` 换入匹配模块。
- 通用注入镜像不带 R13 的 Ed25519 model record，SK 的镜像状态检查会显示为普通注入镜像；
  刷入前仍由 `.sha256` 和 `flash_sk.py` 校验完整性。
- 当前工具仅支持 gzip 压缩的 boot v3 ramdisk。