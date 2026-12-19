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

也可以替换内核：

```text
python tools/inject_boot.py \
  --stock reference-boot.img \
  --kernel Image \
  --vendor-boot vendor_boot-6.18.img \
  --sk-image release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  -o SK-haydn-R14-SK.img
```

## 工具做了什么

- 校验输入必须是 192 MiB、boot header v3 / 1580 字节的 haydn boot。
- 从源 SK 镜像提取 `skyward`、`sk-decrypt`、`skyward-haydn.toml`、字体和 recovery 配置。
- 保留目标 boot 的内核，除非显式传入 `--kernel`。
- 保留目标 ramdisk 里的原厂 init、recovery 二进制和模块，只合并 SK 文件。
- 删除目标其他 `.rc` 中的 `service recovery` 定义，强制 `init.rc` 导入
  `/init.recovery.service.rc`，启动 `/system/bin/skyward --sk-direct`。
- 动态生成 `sk-prepare.sh`：按目标 ramdisk 实际存在的模块目录加载
  `msm_drm / xiaomi_touch / focaltech_touch / q6_* / apr / adsp / battery`，
  可选加载 `exfat`；模块路径不再写死为 `vendor/lib/modules/1.1/`。
- 传入 `--vendor-boot` 时，把 vendor_boot 的 `.ko` 复制到 ramdisk 的
  `vendor/lib/modules/vendor/`，并按 `modules.dep` 拓扑加载。
- 输出 192 MiB 镜像、`.sha256`，最后 4 KiB 写入无签名标记
  `haydn-sk/injected-haydn/1`；`flash_sk.py` 同时接受 R13 签名记录和该标记。

## 已知边界

- 注入只保证镜像结构、启动配置和文件完整；**不能凭空补出不存在的内核模块**。
  如果目标 boot / vendor_boot 没有触摸、显示或电量模块，工具会列出缺失模块，
  这类镜像仍可能需要从对应系统包的 `vendor_dlkm` 补模块后再注入。
- 官方 stock boot ramdisk 没有 TWRP 的 `qseecomd / keymaster-4-1 / gatekeeper-1-0`
  服务栈；如果只注入 SK 文件，SK UI 能启动，但 FBE 解密可能失败。需要完整解密时
  应以带 TWRP/SK 运行环境的 ramdisk 为底，或补齐对应 vendor 服务。
- 通用注入镜像不带 R13 的 Ed25519 model record，SK 的镜像状态检查会显示为普通注入镜像；
  刷入前仍由 `.sha256` 和 `flash_sk.py` 校验完整性。
- 当前工具仅支持 gzip 压缩的 boot v3 ramdisk。