//! EcoRust 核心库：100% 兼容 EcoPaste.db 的纯 Rust 原生低内存剪贴板引擎。

pub mod config;
pub mod db;
pub mod importer;
pub mod model;

#[cfg(windows)]
pub mod autostart;
#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
pub mod image_cache;
#[cfg(windows)]
pub mod ocr;
#[cfg(windows)]
pub mod theme;
#[cfg(windows)]
pub mod ui;
#[cfg(windows)]
pub mod app;
