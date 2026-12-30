//! Hiwara 平台无关 Rust 核心。
//!
//! 供 Tauri 桌面/移动端、老版 Windows compat 宿主、HarmonyOS NAPI 宿主共同复用，
//! 不依赖任何 GUI 框架。所有与远程服务器的通信均经 `proxy` 的四档策略，
//! WebView 只访问本地 `gateway`。

#[cfg(feature = "bridge")]
pub mod bridge;
pub mod download;
pub mod events;
pub mod gateway;
pub mod network;
pub mod proxy;
