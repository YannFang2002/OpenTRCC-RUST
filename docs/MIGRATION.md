# 迁移

旧目录通常为 %LOCALAPPDATA%\OpenTRCC\themes，安装目录通常为 D:\Program Files\OpenTRCC\themes。新版只写 %LOCALAPPDATA%\OpenTRCC-Rust。

迁移按内容或 SHA256 指纹识别旧内置主题。1.2.0 仅跳过有同 ID 内置替代的默认主题。其他旧版预设也会导入。迁移按 JSON 绝对路径或 assets 片段查找媒体。帧序列会复制 meta.json 和每帧，JSON 改为新版相对路径。目标目录使用临时目录完成后再发布，旧文件保留到 backups/migration。

dry-run 只生成报告。已有同名 JSON、用户删除标记和校验失败文件会分别列入跳过或错误。迁移不复制旧版设置、自动启动或设备占用状态。
