# Rust 重写与优化计划

## 可行性结论

可行。主题 JSON、PNG/JPEG/GIF/帧序列、PM53 profile、PresentMon CSV 和 Windows HID 行为已经形成 Rust 可测试边界。Rust stable、MSVC、Windows SDK 和 Media Foundation 足以覆盖桌面界面、渲染、传感器、媒体导入和 HID 输出。PM53 以外的 JPEG 设备编码器和未验证的大尺寸 profile 仍会被明确拒绝推送。

## 已完成

1. Rust 客户端使用独立的 Git 仓库和 Cargo workspace。常规构建无需 C# 工程。
2. 主题解析保留未知字段，兼容旧版圆环颜色数组、空填充、素材迁移、删除标记、草稿和原子保存。
3. tiny-skia 完成 BGRA 渲染、字体回退、六种图层、程序化背景、流式 GIF、JPEG 帧序列和 Media Foundation 视频导入。
4. PM53 完成握手、profile、RGB565 方向、Bayer 抖动、512 字节 HID 分块、保活、重连和丢弃式模拟传输。
5. 采集按主题绑定启用。Windows 原生计数器覆盖逻辑处理器负载与频率、内存、磁盘、网络、前台应用和运行时间。ADLX、PawnIO、PresentMon 和 1% Low 失败时保留原因，不伪造读数。
6. UI 完成概览、主题库、编辑器、传感器、设置和日志六页。编辑器支持实时或样例预览、方向键微调、Shift 加速、Ctrl+D 复制、吸附、搜索绑定、撤销重做和草稿恢复。
7. GUI 改为 egui CPU tessellation 加 Windows GDI DIB。收起到托盘时隐藏原生窗口，释放绘制表面、egui 图集、编辑器预览和界面媒体缓存，后台显示会话可继续保活。系统字体使用受限文件映射共享。
8. 完成托盘、独立互斥体、独立自启项、窗口进程选择、迁移预演、Probe CLI、性能 profile、smoke 截图和独立 ZIP 工件。

## 当前验收顺序

1. 使用安全预览检查六页截图和主题缩略图。
2. 运行 Probe doctor、render、bench 和 fps-replay。
3. 对旧主题运行 migrate --dry-run，检查主题、素材和错误列表。
4. 关闭旧客户端和 OpenTRCC_Startup 启动的进程，确认 HID 释放。
5. 运行 handshake 读取 PM53 profile，再用 pattern --push 检查方向和短写处理。
6. 用桌面程序开始推送，观察动态主题和静态 1200 ms 保活。
7. 运行 scripts/profile.ps1 或 scripts/soak.ps1 -Profile，检查 samples.csv 中的内存、CPU、句柄和 P95。
8. 只有验收通过后才勾选新版独立自动启动项。

## 已知边界

1.2.0 已完成三轮桌面采样、四主题离线对照、相同像素的 PM53 字节比对和一次 120 秒视频帧序列模拟。普通权限下 PawnIO 返回拒绝访问。真机持续推送、拔插重连、实机 CPU 温度、游戏帧率与长时间稳定性仍待验收。还需补足 LibreHardwareMonitor 原始绑定、多厂商设备、窄屏布局和 JPEG 设备编码。

## 回滚

新版只使用 %LOCALAPPDATA%/OpenTRCC-Rust、OpenTRCC-Rust 自启项和 Local/OpenTRCC-Rust.Desktop 互斥体。退出新版并删除该自启项即可。旧版文件、旧版用户目录和 OpenTRCC_Startup 任务不会由新版删除。
