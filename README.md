<p align="center">
  <img src="assets/icon/opentrcc.png" width="80" height="80" alt="OpenTRCC 图标">
</p>

<h1 align="center">OpenTRCC Rust</h1>

<p align="center">
  <strong>在利民 PM53 小屏上显示硬件状态、游戏帧率和自定义主题</strong><br>
  v1.2.0 · Windows x64 · 320 × 240 · USB HID · MIT
</p>

<p align="center">
  <a href="#快速开始">快速开始</a> ·
  <a href="#主题编辑">主题编辑</a> ·
  <a href="#传感器与游戏帧率">传感器与游戏帧率</a> ·
  <a href="#从旧版迁移">从旧版迁移</a> ·
  <a href="#性能实测">性能实测</a> ·
  <a href="#常见问题">常见问题</a>
</p>

| 总览 | 游戏 | 地平线 | 极光 |
| :---: | :---: | :---: | :---: |
| ![总览主题，显示 CPU、GPU 温度和内存占用](docs/images/overview.png) | ![游戏主题，显示 FPS、1% Low 和 GPU 状态](docs/images/game.png) | ![地平线主题，显示时钟、日期和硬件温度](docs/images/horizon.png) | ![极光主题，显示时钟和动态渐变背景](docs/images/aurora.png) |

OpenTRCC Rust 是 [OpenTRCC](https://github.com/YannFang2002/openTRCC) 的独立 Rust 实现。在电脑上拖动图层，给温度、负载或帧率选好位置，再把画面推送到机箱小屏。收起窗口后，程序会释放界面绘制资源，在托盘中继续推送。

**没有小屏也可以试用。** 编辑器支持样例数据和实时读数。上面的四张图由随附的 `opentrcc-probe` 使用固定样例数据导出。

## 快速开始

如果手上已有打包好的 Windows 便携版，请完整解压，在解压目录中运行 `./OpenTRCC-Rust.exe --preview`。从 GitHub 下载的源码需要先构建。

### 从源码运行

准备好 Git、[PowerShell 7](https://learn.microsoft.com/powershell/scripting/install/installing-powershell-on-windows)、[Rust stable MSVC](https://rustup.rs/) 和 [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)。安装 Build Tools 时选择「使用 C++ 的桌面开发」，包含 MSVC x64 工具链和 Windows SDK。

在 PowerShell 7 中执行以下命令。首次构建会下载 Cargo 依赖，桌面客户端无需 .NET 运行时。

```powershell
git clone https://github.com/YannFang2002/OpenTRCC-RUST.git
Set-Location OpenTRCC-RUST
./scripts/build.ps1
./target/release/OpenTRCC-Rust.exe --preview
```

看到右上角的「安全预览」后，打开 **主题库**，选择一套主题，点击 **编辑**，再切到 **样例**。`--preview` 禁用 USB 推送和 PresentMon，仍可读取本机系统与硬件数据。

### 连接小屏

当前推送目标为 **Thermalright PM53 / SUB0**，USB 标识为 `0416:5302`，分辨率为 320 × 240。程序会通过握手确认型号，其他型号和 JPEG 输出暂不支持。详见 [PM53 协议](docs/PROTOCOL.md)。

1. 在预览窗口点击 **退出程序**。仅收起到托盘会保留当前实例和预览模式。
2. 退出正在占用小屏的原厂 TRCC、C# 版 OpenTRCC 或其他推送程序。
3. 运行 `./target/release/OpenTRCC-Rust.exe`，不带 `--preview`。首次正常启动默认只在本机预览。
4. 在 **主题库** 应用主题，进入 **小屏概览**，点击 **开始推送**。要把设备交还给其他程序，先点击 **停止推送**。

> [!IMPORTANT]
> 一次只让一个客户端推送到小屏。Rust 版使用独立的设置和自启动项，不会停止旧版进程或修改旧版的 `OpenTRCC_Startup` 计划任务。

## 主题编辑

编辑器左侧管理图层，中间预览画布，右侧修改选中图层的内容、位置和样式。支持文本、进度条、圆环、折线、矩形和图片。背景可选纯色、渐变、图片、GIF、视频或程序化动画。

![编辑器的样例模式，选中总览主题的 cpu-temp 图层，右侧显示温度绑定和文字属性](docs/images/editor.png)

### 把温度卡片改成占用率和时钟

即使 CPU 温度暂时读不到，也可以让左侧卡片显示有用的信息。

1. 在 **主题库 → 总览** 点击 **复制**，打开副本并切换到 **样例**。
2. 选中 `cpu-temp` 图层，把右侧的 `{cpu.temp.package:0'°C'}` 改成 `{cpu.load.total:0'%'}`。大号数字会从 `62°C` 变成 `37%`。
3. 选中下方的 `cpu-load` 图层，把原来的负载文字改成 `{time:HH:mm:ss}`，原有进度条仍会跟随 CPU 占用率。[查看修改后的画面](docs/images/load-clock.png)
4. 切回 **实时**，检查读数并点击 **保存并应用**。内置主题只读，直接编辑内置主题时会提示另存为副本。

在 **传感器** 页点击绑定 ID 即可复制。文本图层可以指定格式，进度条和折线通常直接使用 `{cpu.load.total}` 这样的数值绑定。更多写法见 [主题格式](docs/THEME_SCHEMA.md)。

<details>
<summary>编辑快捷键、草稿和媒体导入</summary>

| 操作 | 快捷键 |
| --- | --- |
| 移动选中图层 1 像素 / 10 像素 | 方向键 / `Shift` + 方向键 |
| 拖动时暂时关闭吸附 | 按住 `Alt` |
| 复制 / 删除选中图层 | `Ctrl+D` / `Delete` |
| 撤销 / 重做 | `Ctrl+Z` / `Ctrl+Y` 或 `Ctrl+Shift+Z` |
| 保存并应用 / 另存为 | `Ctrl+S` / `Ctrl+Shift+S` |

编辑器保留最多 50 步撤销记录。存在未保存的草稿时，可以从 **主题库 → 恢复草稿** 继续编辑。

导入视频时选中 **画布与背景 → 媒体**。程序通过 Windows Media Foundation 将视频转成 JPEG 帧序列。迁移或备份主题时请一并保留 `assets` 子目录。

</details>

## 传感器与游戏帧率

| 想显示的数据 | 数据来源 | 使用条件 |
| --- | --- | --- |
| CPU 占用率、内存、网络、逻辑盘读写和延迟 | Windows 系统计数器 | 速率指标需要至少两次采样 |
| AMD 显卡温度、负载、风扇、频率和显存 | AMD ADLX | 具体读数取决于显卡和驱动，可在设置里指定优先显卡 |
| AMD CPU 封装温度和功耗 | PawnIO / AMD SMN | 需要兼容的处理器、已安装的 PawnIO 驱动和相应权限 |
| 游戏 FPS、1% Low | PresentMon 2.6 | 正常启动后在设置中启用，部分环境需要管理员权限 |

**显示游戏帧率**　打开 **设置 → 采集与权限**，勾选 **启用 PresentMon 游戏帧率采集**。「固定进程」留空时，程序会跟随前台应用。要在切换窗口后继续监测游戏，可从窗口列表选择游戏进程，点击 **保存采集选项**，再应用「游戏」主题。

**理解缺失读数**　`—` 表示当前没有读数。打开 **传感器** 页可以查看各数据源状态。1% Low 根据最近 30 秒内有效帧间隔的第 99 百分位计算，需要积累至少 100 个间隔。收起窗口后，仅在推送主题需要帧率时继续采集。详见 [传感器说明](docs/SENSORS.md)。

## 从旧版迁移

1. 打开 **设置 → 旧版主题迁移**，填写旧版安装目录。选择包含 `themes` 的上一级目录。
2. 点击 **检查可导入主题**。程序先检查旧版用户目录，再补充安装目录中的主题。此时可取消而不复制文件。
3. 确认清单后点击 **确定**。程序会复制主题及素材，跳过已有主题、对应的内置主题和旧版删除标记，保留原文件。

本机迁移测试覆盖 20 套旧主题，其中 16 套导入成功，4 套复用内置主题，全部生成了完整的 PM53 帧包。

旧版的 `lhm.*` 硬件 ID 尚未完全映射。打开主题后如有未知绑定，可在编辑器选择替代项，并核对单位与量程。自启动、自动推送等设置需要单独配置。

新版默认将数据写入 `%LOCALAPPDATA%\OpenTRCC-Rust`。在 **设置 → 打开新版数据目录** 可找到 `settings.json`、`themes`、`draft.json` 和 `logs`。备份时建议复制整个数据目录。详见 [迁移说明](docs/MIGRATION.md)。

## 性能实测

以下数据来自同一台 Ryzen 7 9800X3D 电脑上的 Windows x64 Release 构建。两端均未推送到真实 USB 设备，未启动测试用的 PresentMon。每个阶段运行 8 秒，先取最后 4 秒的工作集中位数，再取三轮中位数。

| 场景 | C# 0.2.0 · `ec2ebfc` | Rust 1.2.0 | 工作集降幅 |
| --- | ---: | ---: | ---: |
| 初始托盘 | 70.78 MiB | **17.61 MiB** | 75.1% |
| 小屏概览 | 251.97 MiB | **40.91 MiB** | 83.8% |
| 主题编辑器 | 277.24 MiB | **41.98 MiB** | 84.9% |
| 编辑后收回托盘 | 271.55 MiB | **29.92 MiB** | 89.0% |

Rust 版在收起时释放绘制表面、字体图集和编辑器预览资源。两端页面工作量有差异，C# 停推时暂停概览预览，编辑器默认使用样例。Rust 继续绘制本机预览，编辑器默认使用实时数据。

四套内置主题的离线绘制与 RGB565 编码平均耗时降低了 **15.2%–24.0%**。该测试不含 USB 传输。20 FPS 是动态主题的调度目标，真机吞吐量、拔插恢复和长时间稳定性仍需验证。测试条件和复测命令见 [测试与验证](docs/TESTING.md)。

## 常见问题

**为什么没有「开始推送」按钮？**

切到 **小屏概览**。如果右上角显示「安全预览」，点击 **退出程序** 后直接启动 `OpenTRCC-Rust.exe`，去掉 `--preview` 参数。

**为什么识别到 USB 设备却无法推送？**

确认其他控制程序已退出，然后在概览页点击 **立即重试**。如果日志提示型号不匹配，记录 PM / SUB 信息。相同的 USB 标识可能对应不同设备。

**CPU 占用率正常，为什么温度是 `—`？**

两个指标来自不同数据源。若 PawnIO 报 `0x80070005`，请确认驱动已安装，并检查访问权限。使用支持的 AMD 处理器时，可在正常启动后的设置页选择 **以管理员身份重新启动**。只看占用率无需安装 PawnIO。

**如何反馈问题？**

在 **运行日志** 页复制诊断信息，附上应用版本、Windows 版本、设备型号和复现步骤，再[提交 Issue](https://github.com/YannFang2002/OpenTRCC-RUST/issues)。公开日志前请移除个人路径、进程名等敏感内容。

## 诊断与开发

<details>
<summary>用 opentrcc-probe 检查资源、渲染 PNG 和测试性能</summary>

以下命令从源码仓库根目录运行。它们不会向小屏写入数据。

```powershell
$probe = './target/release/opentrcc-probe.exe'
& $probe doctor
& $probe list
& $probe render overview-320x240 --png target/overview.png --packet target/overview.bin
& $probe bench --theme aurora-320x240 --warmup 100 --frames 1000
& $probe fps-replay tests/fixtures/presentmon.csv --freq 10000000
& $probe sensors --seconds 5 --json
```

`render` 也接受主题 JSON 路径。要在命令行预演旧版主题迁移，可以运行 `& $probe migrate "旧版安装目录/themes" --dry-run`，把引号内的示例换成实际路径。对 PM53，输出 PNG 为 320 × 240，完整 RGB565 帧包为 154,112 字节。用 `& $probe --help` 查看所有命令。

`handshake` 会打开 HID 并发送握手请求。`pattern --push` 和 `bench --push` 会向设备发送画面。使用前请确保没有其他程序占用小屏。

</details>

<details>
<summary>运行测试、采集桌面性能数据和生成便携包</summary>

```powershell
./scripts/test.ps1
cargo clippy --workspace --all-targets --locked -- -D warnings
./scripts/profile.ps1 -PhaseSeconds 10 -AnimationSeconds 20
./scripts/publish.ps1
```

- 运行性能测试前先退出已有 Rust 实例。脚本使用模拟设备，输出 `samples.csv`。设置 `$env:OPENTRCC_PROFILE_SENSORS = '1'` 可启用硬件遥测，`$env:OPENTRCC_PROFILE_THEME` 可指定动态主题 JSON 路径。
- 运行 `./target/release/OpenTRCC-Rust.exe --smoke-test target/screens` 可生成六页截图并自动退出。可加 `--compact` 检查紧凑布局，或加 `--smoke-sensors` 开启本机硬件遥测。
- 打包脚本在 `artifacts` 下生成 `OpenTRCC-Rust-1.2.0-win64.zip` 和 SHA256 校验文件。使用便携包时请完整解压，保留 `third_party`、`themes` 和 `assets` 目录。
- 调试时可通过 `OPENTRCC_DATA_DIRECTORY` 指定独立数据目录。常规构建只需要 Rust 工程，复测 C# 对照组时才需要原版源码和 .NET SDK。

</details>

[架构与模块分工](docs/ARCHITECTURE.md) · [设备协议](docs/PROTOCOL.md) · [测试方法](docs/TESTING.md) · [开发计划](docs/PLAN.md)

## 许可与声明

主工程采用 [MIT 许可](LICENSE)。PresentMon 和 PawnIO 模块按各自的许可证分发，来源、许可及校验值见 [第三方组件](docs/THIRD_PARTY.md)。

本项目由社区独立开发，与 Thermalright（利民）无隶属关系。客户端不提供固件更新，升级固件请使用厂商工具。
