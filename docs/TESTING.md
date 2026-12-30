# 验证与复测

## Rust 1.2.0

在 Windows x64 上执行以下检查。构建、测试和离线基准均不需要操作小屏。

    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --locked --offline -- -D warnings
    cargo test --workspace --locked --offline
    ./scripts/build.ps1
    ./target/release/opentrcc-probe.exe bench --theme aurora-320x240 --warmup 100 --frames 1000
    ./scripts/publish.ps1

55 项测试覆盖主题与迁移、传感器需求、帧头、全帧 SIMD 和标量编码一致性、方向、去重和保活、HID 模拟、PresentMon、GIF、帧序列、缓存和绘制。命令行 --preview、--smoke-test 和 --profile-run 均禁用真实推送。普通预览仍可读取硬件。--smoke-test 和 --profile-run 默认禁用硬件遥测，加 --smoke-sensors 或 --profile-sensors 可分别开启。

## 同机对照

2026-12-30 的报告和原始数据仅保留在测试机的 reports/1.2.0 目录中。参照程序取自 C# 0.2.0 提交 ec2ebfc 的 Release 程序集。旧安装程序与本机运行进程未充当性能样本。PowerShell 7 脚本默认查找同级 OpenTRCC 工程中的 .dotnet 和已构建的 net9.0-windows 目录。可传 -LegacyRoot 指定位置。输出目录应为新目录。两端按顺序运行，测试时请避免并发启动另一个 Rust 实例。

    ./scripts/compare.ps1 -Output target/run-a
    ./scripts/compare.ps1 -Mode Desktop -Output target/run-b
    ./scripts/compare.ps1 -Mode Desktop -Output target/run-c

脚本将原版程序集复制到测试目录。仅在该子进程中加载页面驱动程序，设置独立数据路径、--no-display 和 --tray。截图与内存采样分开进行。Rust 以托盘启动，先后显示概览、编辑器，随后收起。每阶段 8 秒，约 250 ms 采样一次。工作集、私有提交和句柄均取阶段最后 4 秒的中位数，再取三轮中位数。CPU 使用阶段累计进程时间差除以实耗时间及逻辑处理器数。工作集可能含共享映射页，私有提交可能未驻留，两项不可相加。

四套内置主题按 SHA256 核对，同一时间、读数和尺寸，模拟时间每帧前进 50 ms。每轮预热 100 帧，再测 1000 帧。计时包含绘制、旋转、Bayer 抖动、RGB565 小端编码和帧头。取五轮均值的中位数与五轮 P95 的中位数。PNG 导出和同像素逐字节比对在计时之外执行。已有 frames.csv 和 PNG 时可单独复测编码。

    ./scripts/compare.ps1 -Mode Pixels -FrameSource target/run-a -Output target/check-a

## 适用范围

原版停推时概览暂停预览，编辑器默认样例。Rust 概览保持本机预览，编辑器默认实时。桌面结果反映默认使用场景，不能单独解释为框架性能。PresentMon 和真实 HID 都未计入。模拟发送以丢弃式传输代替 USB，不能推算面板端帧率。一次 120 秒视频序列测试仅覆盖短时循环。普通权限下 PawnIO 返回 0x80070005。真机握手、推送、拔插恢复、长时间运行、游戏 FPS 和管理员权限采集需另测。
