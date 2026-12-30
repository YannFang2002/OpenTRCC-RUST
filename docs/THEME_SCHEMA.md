# 主题格式

主题 JSON 保留未知字段。背景支持 solid、gradient、image 和 procedural。图层支持 text、bar、ring、sparkline、image 和 rect。绑定支持 {cpu.load.total:0'%'}、{gpu.temp.core:0'°C'}、{fps.current:0}。日期时间支持 {date:yyyy-MM-dd} 和 {time:HH:mm:ss}。

圆环图层兼容旧版 fill 颜色数组，折线图层兼容 fill 为 null。媒体路径迁移后使用相对路径。视频通过 Windows Media Foundation 转成 20 FPS JPEG 帧序列，最大尺寸保持 320×240。
