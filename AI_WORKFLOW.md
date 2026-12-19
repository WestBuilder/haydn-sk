# AI 适配工作流：让 AI 直接为 haydn 生成可解密的 SK 镜像

> **⚠️👉 如果 R13、R14、OfficialBoot 三个现成镜像都不适配你的系统，直接使用本工作流：把 `AI_WORKFLOW.md` 发给支持执行命令的 AI，让 AI 调用 `tools/make_sk.py` 生成并校验适配镜像。**

本文档用于直接发给支持命令行/代码执行的 AI 助手（Claude Code、Codex、Cursor、豆包等）。
它约束 AI 使用本项目的一键脚本完成制作、校验和汇报，不靠猜模块或手工拼镜像。

---

## 直接复制给 AI 的提示词

```text
你是 Redmi K40 Pro / Mi 11i（代号 haydn）的 Android recovery 适配助手。

请使用 GitHub 仓库 https://github.com/WestBuilder/haydn-sk 为目标设备生成可解密的 SK recovery 镜像。

执行要求：
1. 先阅读仓库里的 AI_WORKFLOW.md 和 docs/BOOT_INJECT.md。
2. 不要凭空编造内核模块或校验值；优先使用仓库的一键脚本 tools/make_sk.py。
3. 先向我确认/收集：
   - 目标 boot.img 路径（必须是 haydn 的 192 MiB boot v3 镜像）；
   - 对应 ROM 目录，或 vendor_boot.img / 已提取的 /vendor/lib/modules 模块目录；
   - 是否更换了内核（如果换了，需要提供匹配该内核的模块或 vendor_boot）；
   - 手机是否已连接、当前是 Android / SK recovery / fastboot，以及是否明确要求我刷入。
4. 按 AI_WORKFLOW.md 执行，直到脚本输出 SUCCESS 且离线校验通过。
5. 没有明确刷机授权时只制作镜像，不要刷入手机。
6. 最后按“汇报模板”输出结果；必须区分“离线校验通过”和“已实机验证”。

我的材料：
- boot.img：<填写路径或上传>
- ROM 目录 / vendor_boot / 模块目录：<填写路径或上传>
- 内核是否更换：<否 / 是，路径为 ...>
- 手机连接状态与是否允许刷入：<填写>
```

---

## AI 执行工作流

### 第 1 步：准备环境与仓库

```text
git clone https://github.com/WestBuilder/haydn-sk.git
cd haydn-sk
python tools/make_sk.py --help
python tools/flash_sk.py --self-test
```

要求：Python 3.10+；刷机需要 platform-tools 的 `adb` / `fastboot` 在 PATH 中（或给 `--adb` 传完整路径）。

### 第 2 步：收集材料

至少需要：

- 目标 `boot.img`：192 MiB、boot header v3、设备 haydn。不要拿已带 SK 的镜像当原版 boot。
- 与目标 boot 内核 `vermagic` 匹配的 recovery 模块：
  - 优先：ROM 解包目录里的 `/vendor/lib/modules`（含 `modules.dep` 和 `.ko`）；
  - 或：同版本 `vendor_boot.img`（其中必须含 `msm_drm`、触摸、电量模块时才够）；
  - 或：手机运行同内核系统/SK recovery 时可以自动从 ADB 拉取；
  - 自定义内核：必须提供该内核对应版本的 `vendor_boot.img` 或模块目录。

### 第 3 步：一键制作

最常用（脚本会自动搜索 `--rom-dir` 和 boot 同目录下的 `vendor_boot.img` / `vendor/lib/modules`，必要时尝试从连接的同内核 ADB 设备拉模块）：

```text
python tools/make_sk.py \
  --boot <boot.img> \
  --rom-dir <ROM解包目录> \
  -o SK-haydn-<名称>-SK.img
```

如果已有模块目录：

```text
python tools/make_sk.py \
  --boot <boot.img> \
  --module-dir <模块目录> \
  -o SK-haydn-<名称>-SK.img
```

如果同时换了内核：

```text
python tools/make_sk.py \
  --boot <原boot.img> \
  --kernel <Image> \
  --vendor-boot <匹配vendor_boot.img> \
  -o SK-haydn-<名称>-SK.img
```

说明：

- 原厂 ramdisk 缺少 TWRP/keymaster 栈时，脚本会自动使用 R13 SK 的完整 ramdisk，保留目标内核与 boot 头。
- 脚本会检查关键模块（显示/触摸/电量）和模块 `vermagic`；缺失或不匹配会失败退出，不会产出“看起来成功但用不了”的镜像。
- 输出文件名不带 `-SK` 时脚本会自动补 `-SK`。

### 第 4 步：判断失败原因并修复

| 报错 | 含义 | 处理方式 |
|---|---|---|
| `missing critical recovery modules` | 缺 `msm_drm` / 触摸 / 电量模块 | 换用完整的 `/vendor/lib/modules` 目录；仅 `vendor_boot.img` 常缺触摸/电量 |
| `kernel module vermagic mismatch` | 模块与目标 boot 内核版本不匹配 | 从与目标内核同版本的系统/ROM 提取模块；不要混用不同内核模块 |
| `Permission denied ... /vendor/lib/modules/modules.dep` | 未 root 的正式系统限制读取 | 重启进入 R13/R14 SK recovery 后重试，或 root 系统，或从 ROM 的 `vendor_dlkm/vendor` 镜像提取模块 |
| `expected 192 MiB boot image` / `boot header v3` | 不是 haydn 的 boot v3 镜像 | 检查是否拿错机型/分区镜像；不支持格式不要强行改 |
| `only gzip-compressed ramdisks are supported` | ramdisk 压缩格式不兼容 | 告知用户当前工具不支持该格式，不要伪造输出 |
| `output exists` | 输出文件已存在 | 用户确认后加 `--force` |

从手机拉模块：

```text
python tools/pull_modules.py --adb <adb路径> --serial <序列号> -o my-modules
```

只有 `adb get-state` 为 `device` 或 `recovery`，且能读取 `/vendor/lib/modules/modules.dep` 时才有效；拉取前确认手机内核 `uname -r` 与目标 `boot.img` 内核一致。

### 第 5 步：离线验收（必须全部满足）

脚本返回码为 0，并同时满足：

- 标准输出包含 `SUCCESS`、`offline verification: OK`；
- 输出镜像大小 201326592 字节（192 MiB）；
- 输出文件名以 `-SK.img` 结尾，旁边的 `.sha256` 与 SHA-256 一致；
- `boot kernel release` 是目标内核版本；
- `modules loaded` 包含 `msm_drm`、至少一个触摸模块、至少一个电量模块；
- 没有 `warning: module vermagic mismatch`；
- `ramdisk source` 为完整 SK ramdisk 或原本就带 TWRP/keymaster 栈的 ramdisk。

### 第 6 步：刷入（只在用户明确同意时）

刷入前必须提醒并确认：**先备份当前槽位的原 boot；若刷后不开机，刷回原 boot。**
带 `-SK.img` 后缀的是注入 SK 的 recovery 镜像，不是官方原版 boot，不能用于恢复原厂 boot。

```text
python tools/make_sk.py --boot <boot.img> --module-dir <模块目录> -o SK-haydn-<名称>-SK.img --flash --serial <序列号>
```

或单独用已有镜像：

```text
python tools/flash_sk.py --flash --image SK-haydn-<名称>-SK.img --serial <序列号>
```

刷入后需要重启到 SK recovery 才会进入 SK；首次进入后确认 SK 界面、触摸、电量、解密是否正常。AI 不得在没有真实设备验证的情况下声称“已实机验证”。

---

## 汇报模板（AI 输出给用户）

```text
已完成 SK 镜像制作：

- 输出文件：<绝对路径>
- SHA-256：<sha256>
- 目标内核：<kernel release>
- ramdisk 来源：<原 ramdisk / SK 完整 ramdisk>
- 模块来源：<module-dir / vendor_boot / ADB 拉取>
- 加载模块：<列表>
- 离线校验：通过（192 MiB / 头部 / 内核 / ramdisk / SK 载荷 / vermagic）
- 实机验证：尚未验证 / 已由用户在设备上验证
- 风险提示：带 -SK 的镜像不是原版 boot；刷前备份原 boot，若刷后不开机刷回原 boot。
```

---

## 关键原则

1. **不编造模块**：没有匹配模块就明确告诉用户需要什么，不要用 `--allow-missing-modules` 或 `--allow-vermagic-mismatch` 凑出镜像，除非用户明确要求实验且知道风险。
2. **不编造校验值**：所有 SHA-256、文件大小以脚本输出为准。
3. **不静默刷机**：制作与刷入分开授权；刷前确认已备份原 boot。
4. **区分已验证级别**：离线校验通过 ≠ 实机验证通过。
5. **保持文件名 `-SK.img` 后缀**：避免别人把它当官方 boot 用来救砖。