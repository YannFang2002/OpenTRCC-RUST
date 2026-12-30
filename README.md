# OpenTRCC Rust

OpenTRCC Rust 是 [OpenTRCC](https://github.com/YannFang2002/openTRCC) 桌面客户端的独立 Rust 重写版本，面向 Windows x64 和 Thermalright PM53 320×240 USB 小屏。

当前版本提供 Windows 桌面程序和 opentrcc-probe 诊断工具。桌面程序包含六个中文页面，主题库、图层编辑器、传感器、PresentMon、日志、托盘和独立自动启动项已接入。PM53 协议包含握手、RGB565 小端、90 度旋转、Bayer 抖动、512 字节 HID 分块、保活和瞬时错误重连。桌面 UI 使用 egui CPU tessellation 和 Windows GDI DIB，不创建 wgpu 或 OpenGL 图形上下文。

首次启动只在本机预览。点击开始推送或者调用 Probe 的硬件命令才会打开 HID。新版使用独立的 OpenTRCC-Rust 互斥体、注册表值、数据目录和日志，不停止旧客户端，也不修改 OpenTRCC_Startup 任务。收起到托盘时隐藏原生窗口，释放 egui 绘制资源、编辑器预览和界面媒体缓存，已启动的设备会话继续保活。

1.2.0 增加紧凑导航、缺失绑定替换、按页面采集和逻辑盘 I/O 数据，优化 PM53 编码与主题绘制。复测说明见 [测试与验证](docs/TESTING.md)。本机报告、原始数据和测试截图保留在本地，不随源码或发布包分发。

## 构建

要求 Rust stable MSVC、Visual Studio C++ Build Tools、Windows SDK 和 PowerShell 7。克隆仓库后在根目录执行以下命令。

    $env:Path="$env:USERPROFILE\.cargo\bin;$env:Path"
    ./scripts/setup.ps1
    ./scripts/test.ps1
    ./scripts/build.ps1
    ./scripts/publish.ps1

发布包位于 artifacts，包含版本和 SHA256。发布脚本不会安装服务、创建旧版任务或替换旧客户端。

## 试用顺序

1. 运行 target/release/OpenTRCC-Rust.exe --preview。
2. 在主题库查看内置主题，在设置页先执行旧主题迁移预演。
3. 在编辑器修改主题并保存为新版主题，观察本机预览。
4. 关闭旧版客户端后点击开始推送。设备被占用时会显示状态并按退避时间重试。
5. 通过 Probe 和离线预览验收后，再决定是否勾选新版自动启动。

Probe 示例

    ./target/release/opentrcc-probe.exe doctor
    ./target/release/opentrcc-probe.exe list
    ./target/release/opentrcc-probe.exe render overview-320x240 --png target/overview.png --packet target/overview.bin
    ./target/release/opentrcc-probe.exe fps-replay tests/fixtures/presentmon.csv --freq 10000000
    ./target/release/opentrcc-probe.exe migrate "$env:LOCALAPPDATA/OpenTRCC/themes" --dry-run
    ./target/release/opentrcc-probe.exe sensors --seconds 5 --json
    ./scripts/profile.ps1 -PhaseSeconds 10 -AnimationSeconds 20

handshake、pattern --push 和 bench --push 会操作硬件。旧客户端占用 HID 时不要运行。

OpenTRCC-Rust.exe --smoke-test <目录> 会运行六页离线截图并自动退出。可加 --compact 检查紧凑布局，或 --smoke-sensors 读取本机硬件传感器。OpenTRCC-Rust.exe --profile-run <目录> 会运行冷托盘、概览、编辑器、收起、静态推送、动态推送、恢复和停止阶段。它使用丢弃式 PM53 传输，不打开真实 HID。直接调用程序时用 --profile-sensors 和 --theme <动态主题路径>。使用 scripts/profile.ps1 时相应的环境变量为 OPENTRCC_PROFILE_SENSORS=1 和 OPENTRCC_PROFILE_THEME。

主工程是 MIT 许可。第三方许可和哈希见 docs/THIRD_PARTY.md。
