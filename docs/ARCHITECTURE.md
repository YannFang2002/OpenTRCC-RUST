# 架构

传感器和 PresentMon 按需采样，发布最新快照。采集需求合并可见页面、编辑器实时草稿和正在推送的主题。概览有独立的 CPU、GPU、内存及可选 FPS 需求。传感器页请求完整目录。渲染器根据主题和快照生成 BGRA 帧。显示会话按 50 ms 调度，将帧编码为 PM53 RGB565 小端数据，通过异步 HID 写入。预览只保留一份最新帧，显示会话比较双缓冲的实际字节以跳过重复画面。

crate 边界如下。core 负责主题、绑定、设置、帧、字体映射和快照。protocol 负责 PM53 profile、RGB565、帧头、调度和保活。devices 负责 HID、握手和 profile。sensors 负责 Windows 原生系统计数器、磁盘、网络、ADLX 和 PawnIO。fps 负责 PresentMon CSV、QPC tracker 和 1% Low。renderer 负责 tiny-skia、字体、背景和六种图层。media 负责流式 GIF、帧序列和 Media Foundation。runtime 负责主题库、迁移、工作线程、重连和日志。platform 负责 Windows 互斥体、托盘、启动项、窗口进程选择、对话框和提权。editor 负责 egui 工作台。app 负责六页桌面界面、GDI DIB 绘制和性能采样。probe 负责诊断。

收起到托盘时保留窗口句柄，释放界面绘制资源。没有推送和可见页面需求时，采集与渲染线程等待唤醒。托盘恢复时按需重建绘制表面。系统字体使用受限的文件映射共享，避免每个权重重复复制 17–20 MiB 字体文件。GIF 只保留当前合成帧和解码器状态，不把所有帧同时放入堆内存。
