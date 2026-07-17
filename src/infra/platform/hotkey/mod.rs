//! 全局热键：平台接口 + 通用逻辑。
//!
//! 平台特定实现（如 Windows WH_KEYBOARD_LL）在对应平台模块中。
//!
//! TODO: 方案 B - 平台抽象 trait
//!
//! 当需要支持多平台时，可以将热键抽象为 trait：
//!
//! ```rust
//! pub trait HotkeyManager {
//!     fn start(&self, config: &HotkeyConfig, tap_threshold: u64) -> mpsc::UnboundedReceiver<HotkeyEvent>;
//!     fn update_config(&self, config: HotkeyConfig);
//!     fn update_tap_threshold(&self, threshold: u64);
//!     fn stop(&self);
//! }
//!
//! // 每个平台实现自己的 HotkeyManager
//! pub struct WindowsHotkeyManager { /* WH_KEYBOARD_LL */ }
//! pub struct MacosHotkeyManager { /* CGEventTap */ }
//! pub struct LinuxHotkeyManager { /* X11/Wayland */ }
//! ```

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};
use std::time::Instant;

use tokio::sync::mpsc;

use crate::app::config::HotkeyConfig;
use crate::domain::chord::ChordBinding;

/// 热键事件（由 hook 线程发往主线程）。
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum HotkeyEvent {
    /// 主热键触发（tap），附带触发时刻用于延迟测量。
    Tap(Instant),
    /// 全局 Chord 动作触发（跨窗口、无需主窗焦点）。
    /// `String` 为动作 id（如 `"screenshot"`）。
    GlobalChord(String),
}

/// 热键运行时状态(配置 + tap 阈值 + 全局 Chord 绑定 + 事件发送端)。
///
/// Win32 hook 回调(`windows.rs::ll_proc`)运行在 OS 直接调用的 C 函数里,无法接收
/// `&self`,只能访问进程级全局。故这里用单一 `OnceLock<HotkeyRuntime>` 收敛——
/// 把原先四散的 config / sender / tap_threshold 三个全局合并(见 0.2 设计 §1.6)。
/// 对外暴露的访问函数(get_current_config / get_tap_threshold / send_event 等)签名不变,
/// 回调与 command 层无需改动。
struct HotkeyRuntime {
    config: RwLock<HotkeyConfig>,
    tap_threshold: RwLock<u64>,
    /// 动作 id → ChordBinding，作为全局快捷键在 LL hook 中匹配。
    /// 与 Chord 模式的前端监听独立：这里不需要主窗焦点即可触发。
    global_chords: RwLock<HashMap<String, ChordBinding>>,
    sender: mpsc::UnboundedSender<HotkeyEvent>,
}

static RUNTIME: OnceLock<HotkeyRuntime> = OnceLock::new();

// 平台特定实现
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "windows")]
pub use windows::{start_hook_thread, is_alt_down};

// 快捷键录制
mod recorder;
pub use recorder::record_hotkey_blocking;

/// 启动热键线程，返回事件接收端。
pub fn start(
    config: HotkeyConfig,
    tap_threshold: u64,
    global_chords: HashMap<String, ChordBinding>,
) -> mpsc::UnboundedReceiver<HotkeyEvent> {
    let (tx, rx) = mpsc::unbounded_channel::<HotkeyEvent>();

    // 初始化运行时状态(config / tap_threshold / global_chords / sender 合并为单一全局)
    let _ = RUNTIME.set(HotkeyRuntime {
        config: RwLock::new(config),
        tap_threshold: RwLock::new(tap_threshold),
        global_chords: RwLock::new(global_chords),
        sender: tx,
    });

    // 启动平台特定的钩子线程
    start_hook_thread();

    rx
}

/// 更新热键配置（线程安全）。
pub fn update_config(config: HotkeyConfig) {
    if let Some(rt) = RUNTIME.get() {
        if let Ok(mut guard) = rt.config.write() {
            *guard = config;
        }
    }
}

/// 更新 tap 阈值（线程安全）。
pub fn update_tap_threshold(threshold: u64) {
    if let Some(rt) = RUNTIME.get() {
        if let Ok(mut guard) = rt.tap_threshold.write() {
            *guard = threshold;
        }
    }
}

/// 更新全局 Chord 绑定（线程安全）。设置页保存时调用。
pub fn update_global_chords(chords: HashMap<String, ChordBinding>) {
    if let Some(rt) = RUNTIME.get() {
        if let Ok(mut guard) = rt.global_chords.write() {
            *guard = chords;
        }
    }
}

/// 获取当前热键配置（供平台模块调用）。
pub fn get_current_config() -> HotkeyConfig {
    RUNTIME
        .get()
        .and_then(|rt| rt.config.read().ok().map(|g| g.clone()))
        .unwrap_or_default()
}

/// 获取当前 tap 阈值（供平台模块调用）。
pub fn get_tap_threshold() -> u64 {
    RUNTIME
        .get()
        .and_then(|rt| rt.tap_threshold.read().ok().map(|g| *g))
        .unwrap_or(300)
}

/// 获取当前全局 Chord 绑定快照（供平台模块调用）。
pub fn get_global_chords() -> HashMap<String, ChordBinding> {
    RUNTIME
        .get()
        .and_then(|rt| rt.global_chords.read().ok().map(|g| g.clone()))
        .unwrap_or_default()
}

/// 发送热键事件（供平台模块调用）。
pub fn send_event(event: HotkeyEvent) {
    if let Some(rt) = RUNTIME.get() {
        let _ = rt.sender.send(event);
    }
}
