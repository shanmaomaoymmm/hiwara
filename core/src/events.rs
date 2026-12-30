//! 与宿主无关的事件总线。
//! Tauri 启动时把 `app.emit` 注册进来；compat / 鸿蒙等宿主把 SSE 或 NAPI 推送注册进来，
//! 下载队列等业务代码只需调用 `emit()`，不再直接依赖 `tauri::AppHandle`。

use once_cell::sync::Lazy;
use std::sync::{Arc, RwLock};

type Emitter = dyn Fn(&str, serde_json::Value) + Send + Sync + 'static;

static EMITTER: Lazy<RwLock<Option<Arc<Emitter>>>> = Lazy::new(|| RwLock::new(None));

pub fn set_emitter<F>(emitter: F)
where
    F: Fn(&str, serde_json::Value) + Send + Sync + 'static,
{
    if let Ok(mut guard) = EMITTER.write() {
        *guard = Some(Arc::new(emitter));
    }
}

pub fn emit(event: &str, payload: serde_json::Value) {
    let current = match EMITTER.read() {
        Ok(guard) => guard.clone(),
        Err(_) => return,
    };
    if let Some(emitter) = current {
        emitter(event, payload);
    }
}
