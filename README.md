<h1 align="center">EcoRust</h1>

<p align="center">
  <strong>极速、极低内存占用的 Windows 原生剪贴板管理器。</strong><br>
  按下 <code>Alt+V</code> 呼出，搜索、预览、粘贴一气呵成；单进程，零 WebView2。
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache_2.0-22272e?style=flat-square" alt="License"></a>
  <a href="https://github.com/waw666waw666/EcoRust/releases/latest"><img src="https://img.shields.io/github/v/release/waw666waw666/EcoRust?style=flat-square&amp;color=4F6EF7" alt="Release"></a>
  <img src="https://img.shields.io/badge/Windows_10%2F11_x64-0078D4?style=flat-square&amp;logo=windows11&amp;logoColor=white" alt="Platform">
  <img src="https://img.shields.io/badge/Rust-2021-E43717?style=flat-square&amp;logo=rust&amp;logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/Native_Rust_%2F_Direct2D-111827?style=flat-square" alt="Native Rust">
  <a href="https://github.com/waw666waw666/EcoRust/actions/workflows/build.yml"><img src="https://github.com/waw666waw666/EcoRust/actions/workflows/build.yml/badge.svg" alt="Build"></a>
</p>

<p align="center">
  <a href="README.md">简体中文</a> |
  <a href="README_EN.md">English</a>
</p>

<p align="center">
  <img src="assets/screenshots/ecorust-main-demo.png" alt="EcoRust 主界面" width="380">
</p>

<p align="center">
  <a href="#核心特性">核心特性</a> ·
  <a href="#界面预览">界面预览</a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="#项目结构">项目结构</a> ·
  <a href="#许可协议与第三方声明">许可协议</a>
</p>

---

## 缘起与致谢

EcoRust 是一个独立实现的 Windows 原生剪贴板管理器：**全部代码用 Rust 从零编写**，直接调用 Win32、Direct2D、DirectWrite、WIC 与 SQLite FTS5，不依赖 WebView2、Electron 或 Tauri。

产品形态与交互习惯参考了 [ayangweb/EcoPaste](https://github.com/ayangweb/EcoPaste) `v0.5.0`（Apache-2.0），并兼容其 `EcoPaste.db` 数据格式，便于只读迁入既有历史。本项目**未包含 EcoPaste 的源代码或视觉素材**，与 EcoPaste 官方**无隶属或背书关系**；[NOTICE](NOTICE) 保留了对该项目的致谢与说明。

---

## 为什么选择 EcoRust

- **真·原生**：单进程 Rust + Win32 + Direct2D，零 WebView2、零 Electron。
- **真·轻量**：约 1.9 MB 的单个 `ecorust.exe`，隐窗回收后常驻私有内存约 11 MB。
- **真·本地**：历史、图片、缩略图、配置都在程序目录的 `data/` 下；无网络请求、无遥测。
- **无缝迁移**：100% 兼容 EcoPaste 0.5.0 的 `EcoPaste.db` 表结构，只读导入，源库零改动。
- **为中文优化**：SQLite FTS5 `trigram` 中文检索、微软雅黑 UI、中文输入法组合输入。

---

## 数据对比

| 指标 | EcoPaste 0.5.0（原版） | EcoRust 0.1.0（本项目） |
| --- | --- | --- |
| 技术形态 | Tauri + WebView2，多进程 | **单进程 Rust + Win32 + Direct2D，零 WebView2** |
| 运行内存（快照） | 9 个进程（含 `msedgewebview2.exe`）合计 **991–1040 MB** Private | 隐窗待机 **11.04 MB** Private（0.28 MB WorkingSet）；展开面板 **30.19 MB** Private / 32.21 MB WorkingSet |
| 复测内存（2026-12-24） | — | 隐藏态 **27.44 MB** Private / 3.02 MB WorkingSet |
| 发行物体积 | 未测 | 单文件 exe 约 **1.9 MB** |
| 13,514 条历史打开耗时 | 未测 | **53.4 ms** |
| 中文检索（3 字 / 4 字） | 未测 | P50 **1.32 ms / 1.15 ms** |
| 分页查询 / 分类计数 | 未测 | P50 **0.76–0.99 ms / 0.78 ms** |
| 英文长 token 检索 | 未测 | P50 **21–97 ms**（见「已知不足」） |
| 数据兼容 | 自有 `EcoPaste.db` | **100% 兼容**；实测只读导入 13,514 条 + 3,142 张图（766.3 MB），源库零改动 |

> **测量说明**：EcoPaste 数据来自 2026-12-19/20 同机运行快照（9 个相关进程 Private 合计）；EcoRust 数据来自同机独立进程实测（隐窗 3 秒回收后 / 展开面板 / 2026-12-24 复测）与 13,514 条历史库检索压测。两者**不是受控同条件基准**，仅用于说明数量级差异，不构成性能承诺。

---

## 核心特性

| 模块 | 能力 |
| --- | --- |
| 呼出与常驻 | 全局热键 `Alt+V` 呼出/隐藏；系统托盘常驻；单实例互斥；开机自启可选 |
| 检索 | SQLite FTS5 `trigram` 全文检索，支持中文；`Ctrl+F` 聚焦搜索框；5 个分类（全部 / 文本 / 图片 / 文件 / 收藏） |
| 列表 | 虚拟滚动；文本卡片自动多行省略；WIC `Fant` 高质量等比缩略图（不裁切、不糊图） |
| 预览 | 选中条目按 `Space` 打开高清图片 / 全文预览，支持滚轮缩放与拖拽平移；`Esc`/`Space` 关闭 |
| 粘贴 | 默认「单击复制、双击粘贴」，可切换单击直接粘贴或双击粘贴；`Enter` 粘贴选中项，`Shift+Enter` 纯文本粘贴 |
| OCR | Windows 原生 `Windows.Media.Ocr` 本地中英文识图；可开关 |
| 历史管理 | 默认永久保留；可设保留条数/天数；自动置顶排序；收藏；备注；删除二次确认 |
| 外观 | 浅色 / 深色 / 跟随系统；EcoPaste 风格与 Fluent 风格两套 UI；字号 85%–135% 缩放；窗口位置与尺寸记忆 |
| 数据导入 | 兼容 EcoPaste 0.5.0 `EcoPaste.db`；`--import-ecopaste <数据目录>` 只读导入，可按最新比例抽样；图片原子复制 |
| 便携与隐私 | 数据默认落在 `<exe>\data\`，可用 `--data-dir` 覆盖；无网络代码；错误日志只记录错误信息 |

---

## 界面预览

| 主面板（浅色） | 主面板（深色） |
| --- | --- |
| ![主面板浅色](assets/screenshots/main-light.png) | ![主面板深色](assets/screenshots/main-dark.png) |
| 图片分类与高清缩略图 | 偏好设置 · 剪贴板页 |
| ![图片分类](assets/screenshots/image-tab.png) | ![偏好设置 · 剪贴板页](assets/screenshots/ecorust-settings-clipboard.png) |

> 截图展示界面和条目。

---

## 快速开始

### 1. 下载运行

1. 前往 [Releases](https://github.com/waw666waw666/EcoRust/releases/latest) 下载 `EcoRust-<version>-win-x64.zip` 并解压到任意目录。
2. 双击 `ecorust.exe`，程序最小化常驻托盘。
3. 按 **`Alt+V`** 呼出面板。

### 2. 从 EcoPaste 只读迁入历史

先退出正在运行的 EcoRust，然后执行（路径换成包含 `EcoPaste.db` 与 `images\` 的 EcoPaste 数据目录）：

```powershell
.\ecorust.exe --import-ecopaste "C:\你的 EcoPaste 数据目录" --ratio 1.0
```

- `--ratio 1.0` 表示全量导入，`--ratio 0.3` 表示只导入最新 30%。
- 源 `EcoPaste.db` 与图片全程只读，**不会修改或删除源数据**。
- 如需在 EcoRust 正在运行时导入，可指定独立数据目录：`--data-dir "D:\EcoRustData"`。

### 3. 便携数据目录

默认数据目录为 `<ecorust.exe 所在目录>\data\`：

```text
data/
├── EcoPaste.db     # 历史记录（兼容 EcoPaste schema + FTS5 索引）
├── images/         # 原始图片
├── thumbs/         # 缩略图缓存
├── config.toml     # 配置
└── ecorust.log     # 仅记录错误
```

---

## 快捷键

| 快捷键 | 功能 |
| --- | --- |
| `Alt+V` | 呼出 / 隐藏主面板（可在设置中修改） |
| `Ctrl+F` | 聚焦搜索框 |
| `Tab` | 切换到下一个分类 |
| `↑` / `↓` | 选择条目 |
| `Enter` | 粘贴选中条目（`Shift+Enter` 纯文本粘贴） |
| `Space` | 打开选中条目的预览；预览中再按一次关闭 |
| `Ctrl+D` | 收藏 / 取消收藏选中条目 |
| `Delete` | 删除选中条目（默认需二次确认） |
| `Esc` | 关闭预览 / 清空搜索 / 隐藏窗口 |
| `Home` | 回到列表顶部 |
| 预览中 `Enter` | 复制当前预览条目 |

---

## 从源码构建

环境要求：64 位 Windows 10/11、Rust Stable（MSVC 工具链）、Visual Studio Build Tools 与 Windows 10/11 SDK（`rc.exe`）。

```powershell
# 类型检查
.\build.ps1 -Mode check

# 运行单元与回归测试
.\build.ps1 -Mode test

# 编译 Release（产出 target\release\ecorust.exe）
.\build.ps1 -Mode release

# 编译并部署（默认 dist\EcoRust，可用 -DeployDir 指定）
.\build.ps1 -Mode deploy -DeployDir "D:\Tools\EcoRust"
```

也可以直接使用 Cargo：

```powershell
cargo test --lib --bins --locked
cargo build --release --locked --bin ecorust
```

> 说明：`build.ps1` 各模式当前不传 `--locked`；上面的直接 Cargo 示例使用 `--locked`。使用 `--locked` 时，如果 `Cargo.lock` 缺失或需要更新，Cargo 会报错，而不会创建或更新锁文件。

---

## 项目结构

```text
EcoRust/
├── .github/workflows/build.yml
├── assets/
│   ├── ecorust.ico
│   ├── ecorust.manifest
│   ├── ecorust.rc
│   └── screenshots/
├── examples/
│   └── stress_probe.rs
├── src/
│   ├── ui/
│   │   ├── layout.rs
│   │   ├── lightbox.rs
│   │   ├── mod.rs
│   │   ├── renderer.rs
│   │   └── settings_ui.rs
│   ├── app.rs
│   ├── autostart.rs
│   ├── clipboard.rs
│   ├── config.rs
│   ├── db.rs
│   ├── image_cache.rs
│   ├── importer.rs
│   ├── lib.rs
│   ├── main.rs
│   ├── model.rs
│   ├── ocr.rs
│   └── theme.rs
├── .gitignore
├── build.ps1
├── build.rs
├── Cargo.toml
├── Cargo.lock
├── CHANGELOG.md
├── LICENSE
├── NOTICE
├── THIRD-PARTY-NOTICES.txt
├── README.md
└── README_EN.md
```

核心模块职责：

| 模块 | 职责 |
| --- | --- |
| `src/main.rs` | CLI 解析、单实例、导入模式、启动 GUI |
| `src/app.rs` | Win32 主窗、全局热键、托盘、事件循环、偏好窗生命周期 |
| `src/ui/` | Direct2D 渲染、虚拟列表、状态机、预览、偏好设置 UI |
| `src/db.rs` | `history` 表兼容、FTS5 `trigram` 索引、分页、收藏、去重 |
| `src/importer.rs` | `EcoPaste.db` 只读导入、图片原子复制 |
| `src/clipboard.rs` | 剪贴板监听与防自循环、粘贴按键注入 |
| `src/image_cache.rs` | WIC 缩略图、磁盘缓存、内存 LRU |
| `src/ocr.rs` | Windows 原生 OCR 封装 |
| `src/config.rs` | 便携路径解析与 TOML 配置（原子写入） |
| `src/autostart.rs` | 开机自启与单实例互斥 |
| `src/theme.rs` | 浅色 / 深色配色令牌 |

---

## 数据与隐私

- **不联网**：依赖中不含 HTTP 客户端，代码没有任何网络请求或遥测。
- **纯本地**：历史、图片、缩略图、配置全部保存在本地 `data/` 目录。
- **导入只读**：从 EcoPaste 导入时不会写入源数据库或源图片目录。
- **OCR 本地执行**：使用 Windows 自带 OCR 引擎，不上传图片。
- **日志最小化**：`ecorust.log` 仅记录初始化/运行错误，不记录剪贴板正文。

---

## 已知不足

- 仅支持 Windows 10/11 x64。
- 功能定位为「精简版」：不包含 EcoPaste 的悬浮球、批量管理、双栏分组、云同步等重功能。
- 英文长 token 的 FTS 检索延迟高于中文短词（13,514 条库 P50 约 21–97 ms），后续可继续优化。
- 截图与测试数据不代表所有真实用户数据规模下的场景。

---

## 许可协议与第三方声明

本项目采用 **Apache License 2.0** 开源，完整条款见 [LICENSE](LICENSE)。

- 界面与交互参考：[ayangweb/EcoPaste](https://github.com/ayangweb/EcoPaste) `v0.5.0`（Apache-2.0），未包含其源代码或视觉素材，详见 [NOTICE](NOTICE)。
- 第三方 Rust 依赖与 bundled SQLite 的许可/通知文本见 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)，完整依赖解析见 [Cargo.lock](Cargo.lock)。
- 本项目与 EcoPaste 官方无隶属关系。
