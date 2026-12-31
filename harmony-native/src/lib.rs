//! HarmonyOS 进程内原生桥。
//!
//! 把桌面端 Vue dist 的 `window.__TAURI_INTERNALS__.invoke(cmd, args)` 经
//! ArkTS JSProxy -> NAPI 直接派发到 `hiwara_core::bridge::dispatch`，
//! 使所有服务器通信、代理、下载与数据库操作都在 Rust 层完成。

use hiwara_core::bridge as core_bridge;
use hiwara_core::gateway;
use napi_derive_ohos::napi;
use serde_json::Value;

fn ensure_runtime() {
    core_bridge::init_events();
}

/// 宿主必须最先调用：注入应用私有目录，代理配置、数据库与下载默认落在此目录。
#[napi]
pub fn set_data_dir(path: String) -> napi_ohos::Result<()> {
    let dir = std::path::PathBuf::from(&path);
    core_bridge::set_config_dir(dir);
    ensure_runtime();
    match gateway::start() {
        Ok(url) => eprintln!("[hiwara-native] gateway started: {url}"),
        Err(error) => eprintln!("[hiwara-native] gateway failed: {error}"),
    }
    Ok(())
}

/// 同步命令派发，返回 JSON 字符串 envelope（与 compat 桥一致）。
#[napi]
pub fn invoke(cmd: String, args_json: String) -> napi_ohos::Result<String> {
    ensure_runtime();
    let args: Value = serde_json::from_str(&args_json)
        .map_err(|e| napi_ohos::Error::from_reason(format!("参数不是合法 JSON: {e}")))?;
    match core_bridge::dispatch(&cmd, &args) {
        Ok(data) => Ok(serde_json::json!({ "ok": true, "data": data }).to_string()),
        Err(error) => Ok(serde_json::json!({ "ok": false, "error": error }).to_string()),
    }
}

/// 取走 Rust 事件队列中待推送的事件（JSON 字符串数组），由 ArkTS 定时泵回 WebView。
#[napi]
pub fn take_events() -> napi_ohos::Result<Vec<String>> {
    ensure_runtime();
    Ok(core_bridge::take_events())
}
