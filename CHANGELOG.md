# Changelog

## v0.1.0 — 2026-12-24

首个公开版本。

- 原生 Rust Windows 剪贴板管理器：单进程、零 WebView2，Win32 + Direct2D + SQLite FTS5。
- `Alt+V` 全局呼出、系统托盘、单实例、可选开机自启。
- FTS5 `trigram` 中文检索、5 个分类、虚拟滚动、WIC 高清缩略图。
- `Space` 图片/全文预览（缩放、拖拽）；Windows 原生 OCR。
- 默认「单击复制、双击粘贴」，可切换粘贴手势；`Shift+Enter` 纯文本粘贴。
- 默认永久保留历史；收藏、备注、自动排序、删除确认。
- 浅色/深色/跟随系统、EcoPaste 与 Fluent 两套 UI、字号缩放。
- 兼容 `EcoPaste.db`（EcoPaste 0.5.0），`--import-ecopaste` 只读导入、图片原子复制。
- 便携数据目录 `<exe>\data\`，无网络、无遥测。
