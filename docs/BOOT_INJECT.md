# 通用 K40 Pro boot 注入

> **⚠️👉 如果 R13、R14、OfficialBoot 三个现成镜像都不适配你的系统，请直接使用本工具（`tools/make_sk.py` / `tools/inject_boot.py`）自行适配；也可以把 `AI_WORKFLOW.md` 发给 AI，按工作流自动生成适配镜像。**

`tools/inject_boot.py` 用于把 R13 SK 运行文件注入到任意 haydn（Redmi K40 Pro / Mi 11i）
192 MiB `boot.img`，保留目标 boot 的内核、boot 头和原有 ramdisk 文件，不需要等每个系统包单独适配。

## 用法

一键脚本（推荐，会自动搜索模块/回退、校验并生成 `.sha256`）：

```text
python tools/make_sk.py --boot stock-boot.img --rom-dir <ROM解包目录> -o SK-haydn-myboot-SK.img
# 或已有匹配模块目录：
python tools/make_sk.py --boot stock-boot.img --module-dir my-modules -o SK-haydn-myboot-SK.img
```

底层手动流程（便于定制）：

```text
# 1) 先备份当前槽位的原 boot.img。
# 2) 准备与目标 boot.img 内核匹配的 recovery 模块目录：
#    - 手机已运行同版本系统且已 root/在 SK recovery 中：
python tools/pull_modules.py --adb <adb路径> -o my-modules
#    - 或使用同底包 vendor_boot.img（其中模块齐全时可直接 --vendor-boot）
# 3) 注入：原厂 boot ramdisk 缺少 TWRP/keymaster 栈时会自动改用 SK ramdisk。
python tools/inject_boot.py \
  --stock stock-boot.img \
  --module-dir my-modules \
  -o SK-haydn-myboot-SK.img
```

如果目标 ramdisk 本身已经带完整 TWRP/keymaster 栈（如 R13 风格底包），工具会保留目标 ramdisk；只有检测到缺少 `qseecomd / keymaster@4.1-service-qti / gatekeeper@1.0-service-qti` 时，才会自动以 `--sk-image` 的完整 SK ramdisk 为底，保证 UI、触摸、电量与 FBE 解密链路完整。

`tools/pull_modules.py` 依赖 ADB 能读取 `/vendor/lib/modules`：在 R13/R14 SK recovery（permissive）或已 root 的系统里可直接用；未 root 的正式系统若提示 `Permission denied`，请进入 SK recovery 后再拉，或从对应 ROM 的 `vendor_dlkm`/`vendor` 镜像里提取模块目录。

也可以替换内核或指定模块目录：

```text
python tools/inject_boot.py \
  --stock reference-boot.img \
  --kernel Image \
  --vendor-boot vendor_boot-6.18.img \
  --sk-image release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  -o SK-haydn-R14-SK.img
```

也可以显式指定 ramdisk 来源：

```text
python tools/inject_boot.py \
  --stock official-boot.img \
  --ramdisk-donor release/R13-stable-5.4.302/SK-haydn-R13-SK.img \
  --module-dir official-5.4.274-modules \
  -o SK-haydn-official-5.4.274-SK.img
```

## 构建前自动校验

- 检查目标内核 release 与所选 `msm_drm / 触摸 / 电量` 等模块的 `vermagic`：不一致会直接报错并停止，避免刷出无显示/无触摸/无电量或不能解密的镜像。只有确认内核打过“忽略 vermagic”补丁时才用 `--allow-vermagic-mismatch`。
- 检查关键 recovery 模块是否齐全（`msm_drm`、`focaltech_touch/xiaomi_touch`、`qti_battery_charger(_main)`）：缺失会报错并提示从匹配的 `vendor_boot` 或 `/vendor/lib/modules` 补模块；实验性构建才用 `--allow-missing-modules`。
- 输出会打印 `kernel release`、ramdisk 来源、实际加载模块列表、`module vermagic check: OK`。

## 工具做了什么

- 校验输入必须是 192 MiB、boot header v3 / 1580 字节的 haydn boot。
- 从源 SK 镜像提取 `skyward`、`sk-decrypt`、`skyward-haydn.toml`、字体和 recovery 配置。
- 保留目标 boot 的内核，除非显式传入 `--kernel`；默认检测目标 ramdisk 是否具备完整 TWRP/keymaster 栈，缺失时自动改用 `--sk-image` 的完整 SK ramdisk，也可用 `--ramdisk-donor` 显式指定（保留目标 boot 头和内核）。
- 目标 ramdisk 已带完整 TWRP/keymaster 栈时保留其原厂 init、recovery 二进制和模块，只合并 SK 文件。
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