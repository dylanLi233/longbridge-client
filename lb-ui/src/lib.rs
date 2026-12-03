//! lb-ui 库入口：把 UI 模块暴露给集成测试（`tests/snapshots.rs` 视觉快照）。
//! 可执行文件在 `main.rs`，共用同一份源码 —— 模块只在这里声明一次。

/// 布局对齐调试输出：`LB_UI_LAYOUT_DEBUG=1` 时才打印（官方 DockArea 比对用）。
#[macro_export]
macro_rules! layout_dbg {
    ($($arg:tt)*) => {
        if std::env::var_os("LB_UI_LAYOUT_DEBUG").is_some() {
            eprintln!($($arg)*);
        }
    };
}

mod layout_store;
pub mod pages;
#[cfg(test)]
mod ui_tests;
mod panels;
pub mod prefs;
pub mod store;
pub mod theme;
pub mod tray;
pub mod workspace;
