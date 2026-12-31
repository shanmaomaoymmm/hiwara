//! 平台无关命令桥：把前端 Tauri invoke 命令映射到 hiwara-core。
//! 供老版 Windows compat 宿主与 HarmonyOS NAPI 宿主共同复用。

use crate::{download, events, gateway, network, proxy};
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteArguments, SqlitePool};
use sqlx::{Arguments, Column, Row, TypeInfo};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex, OnceLock};

pub static RUNTIME: Lazy<tokio::runtime::Runtime> = Lazy::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("创建 tokio 运行时失败")
});

pub static EVENT_SUBSCRIBERS: Lazy<Mutex<Vec<mpsc::SyncSender<String>>>> =
    Lazy::new(|| Mutex::new(Vec::new()));
pub static DB_POOLS: Lazy<Mutex<HashMap<String, SqlitePool>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
pub static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_config_dir(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    proxy::set_config_dir(dir.clone());
    let _ = CONFIG_DIR.set(dir);
}

pub static EVENT_QUEUE: Lazy<Mutex<VecDeque<String>>> = Lazy::new(|| Mutex::new(VecDeque::new()));

pub fn init_events() {
    events::set_emitter(|event, payload| {
        let line = json!({ "event": event, "payload": payload }).to_string();
        if let Ok(subs) = EVENT_SUBSCRIBERS.lock() {
            for sender in subs.iter() {
                let _ = sender.try_send(line.clone());
            }
        }
        if let Ok(mut queue) = EVENT_QUEUE.lock() {
            queue.push_back(line.clone());
            if queue.len() > 512 {
                queue.pop_front();
            }
        }
    });
    let _ = *RUNTIME;
}

pub fn take_events() -> Vec<String> {
    match EVENT_QUEUE.lock() {
        Ok(mut queue) => queue.drain(..).collect(),
        Err(_) => Vec::new(),
    }
}

fn arg_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("缺少字符串参数: {key}"))
}

fn arg_usize(args: &Value, key: &str) -> Result<usize, String> {
    args.get(key)
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .ok_or_else(|| format!("缺少数字参数: {key}"))
}

pub fn dispatch(cmd: &str, args: &Value) -> Result<Value, String> {
    // ---- Rust 核心：下载队列 ----
    match cmd {
        "download_video" => {
            let url = arg_str(args, "url")?;
            let file_path = arg_str(args, "file_path")?;
            let download_id = arg_str(args, "download_id")?;
            let max_concurrent = arg_usize(args, "max_concurrent")?;
            let is_ai = args.get("is_ai").and_then(Value::as_bool);
            return RUNTIME.block_on(download::download_video(
                url, file_path, download_id, max_concurrent, is_ai,
            )).map(Value::String);
        }
        "pause_download" => {
            download::pause_download(arg_str(args, "download_id")?, arg_usize(args, "max_concurrent")?);
            return Ok(Value::Null);
        }
        "unpause_download" => {
            download::unpause_download(arg_str(args, "download_id")?);
            return Ok(Value::Null);
        }
        "cancel_download" => {
            download::cancel_download(arg_str(args, "download_id")?);
            return Ok(Value::Null);
        }
        "resume_download" => {
            let id = arg_str(args, "download_id")?;
            let max = arg_usize(args, "max_concurrent")?;
            return RUNTIME.block_on(download::resume_download(id, max)).map(Value::String);
        }
        "is_downloading" => return Ok(json!(download::is_downloading(arg_str(args, "download_id")?))),
        "is_paused" => return Ok(json!(download::is_paused(arg_str(args, "download_id")?))),
        "get_active_downloads" => return Ok(json!(download::get_active_downloads())),
        "get_download_count" => return Ok(json!(download::get_download_count())),
        "get_queue_length" => return Ok(json!(download::get_queue_length())),
        "get_queue_position" => return Ok(json!(download::get_queue_position(arg_str(args, "download_id")?))),
        "remove_file" => {
            download::remove_file(arg_str(args, "file_path")?)?;
            return Ok(Value::Null);
        }
        "is_in_queue" => return Ok(json!(download::is_in_queue(arg_str(args, "download_id")?))),

        // ---- Rust 核心：业务 API / 代理 / 网关 ----
        "send_https_request" => {
            let params: network::RequestParams = serde_json::from_value(args.clone())
                .map_err(|e| format!("请求参数错误: {e}"))?;
            return RUNTIME.block_on(network::send_https_request(params)).map(|r| json!(r));
        }
        "send_https_request_binary" => {
            let params: network::RequestParams = serde_json::from_value(args.clone())
                .map_err(|e| format!("请求参数错误: {e}"))?;
            return RUNTIME.block_on(network::send_https_request_binary(params)).map(|r| json!(r));
        }
        "get_https_request" => {
            let url = arg_str(args, "url")?;
            let headers = parse_headers(args);
            return RUNTIME.block_on(network::get_https_request(url, headers)).map(|r| json!(r));
        }
        "post_https_request" => {
            let url = arg_str(args, "url")?;
            let body = args.get("body").and_then(Value::as_str).map(str::to_string);
            let headers = parse_headers(args);
            return RUNTIME.block_on(network::post_https_request(url, body, headers)).map(|r| json!(r));
        }
        "delete_https_request" => {
            let url = arg_str(args, "url")?;
            let headers = parse_headers(args);
            return RUNTIME.block_on(network::delete_https_request(url, headers)).map(|r| json!(r));
        }
        "get_proxy_settings" => return Ok(json!(proxy::get_proxy_settings())),
        "set_proxy_settings" => {
            let mode = serde_json::from_value(args.get("mode").cloned().unwrap_or(json!("direct")))
                .map_err(|e| format!("代理模式错误: {e}"))?;
            let url = args.get("url").and_then(Value::as_str).unwrap_or("").to_string();
            let username = args.get("username").and_then(Value::as_str).map(str::to_string);
            let password = args.get("password").and_then(Value::as_str).map(str::to_string);
            return proxy::set_proxy_settings(mode, url, username, password).map(|s| json!(s));
        }
        "test_proxy" => {
            let mode = serde_json::from_value(args.get("mode").cloned().unwrap_or(json!("direct")))
                .map_err(|e| format!("代理模式错误: {e}"))?;
            let url = args.get("url").and_then(Value::as_str).unwrap_or("").to_string();
            let username = args.get("username").and_then(Value::as_str).map(str::to_string);
            let password = args.get("password").and_then(Value::as_str).map(str::to_string);
            return Ok(json!(RUNTIME.block_on(proxy::test_proxy(mode, url, username, password))));
        }
        "system_proxy_available" => return Ok(json!(proxy::system_proxy_available())),
        "get_gateway_url" => return Ok(json!(gateway::url().unwrap_or(""))),
        "wrap_media_url" => return Ok(json!(gateway::media_url(&arg_str(args, "url")?))),
        "greet" => return Ok(json!(format!("Hello, {}! You've been greeted from Rust!", arg_str(args, "name")?))),
        "test" => return Ok(json!("RUST代码测试")),

        // ---- 本地事件表（由 SSE 推送事件） ----
        "plugin:event|listen" | "plugin:event|unlisten" | "plugin:event|emit" => return Ok(Value::Null),

        // ---- 路径插件 ----
        "plugin:path|resolve_directory" => return resolve_directory(args),
        "plugin:path|join" | "plugin:path|resolve" => {
            let paths: Vec<String> = serde_json::from_value(args.get("paths").cloned().unwrap_or(json!([])))
                .map_err(|e| e.to_string())?;
            let mut result = PathBuf::new();
            for p in paths.iter() {
                if Path::new(p).is_absolute() { result = PathBuf::from(p); }
                else { result.push(p); }
            }
            return Ok(json!(result.to_string_lossy().to_string()));
        }
        "plugin:path|sep" => return Ok(json!(std::path::MAIN_SEPARATOR.to_string())),
        "plugin:path|dirname" => {
            let p = PathBuf::from(arg_str(args, "path")?);
            return Ok(json!(p.parent().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()));
        }
        "plugin:path|basename" => {
            let p = PathBuf::from(arg_str(args, "path")?);
            return Ok(json!(p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()));
        }
        "plugin:path|is_absolute" => return Ok(json!(Path::new(&arg_str(args, "path")?).is_absolute())),
        "plugin:path|extname" => {
            let p = PathBuf::from(arg_str(args, "path")?);
            return Ok(json!(p.extension().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()));
        }
        "plugin:path|normalize" => return Ok(json!(PathBuf::from(arg_str(args, "path")?).to_string_lossy().to_string())),
        "sep" => return Ok(json!(std::path::MAIN_SEPARATOR.to_string())),

        // ---- SQL 插件 ----
        "plugin:sql|load" => return sql_load(args),
        "plugin:sql|execute" => return sql_execute(args),
        "plugin:sql|select" => return sql_select(args),
        "plugin:sql|close" => {
            let db = arg_str(args, "db")?;
            if let Ok(mut pools) = DB_POOLS.lock() {
                pools.remove(&db);
            }
            return Ok(json!(true));
        }

        // ---- 桌面端不涉及的移动端 / 窗口命令：优雅降级 ----
        _ if cmd.starts_with("plugin:device|") => return Ok(json!({ "success": true })),
        _ if cmd.starts_with("plugin:mwebview|") => return Ok(json!({ "success": true })),
        _ if cmd.starts_with("plugin:window|") => return Ok(Value::Null),
        _ if cmd.starts_with("plugin:notification|") => return Ok(Value::Null),
        _ if cmd.starts_with("plugin:process|") => return Ok(Value::Null),
        _ if cmd.starts_with("plugin:opener|") => return Ok(Value::Null),
        _ if cmd.starts_with("plugin:dialog|") => return Ok(Value::Null),
        _ if cmd == "create_embedded_webview"
            || cmd == "inject_webview_script"
            || cmd == "inject_webview_initialization_script" => return Ok(Value::Null),
        _ => Err(format!("未实现的兼容命令: {cmd}")),
    }
}

fn parse_headers(args: &Value) -> Option<std::collections::HashMap<String, String>> {
    args.get("headers")
        .and_then(Value::as_object)
        .map(|map| map.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect())
}

fn resolve_directory(args: &Value) -> Result<Value, String> {
    let dir = args.get("directory").and_then(Value::as_u64).unwrap_or(0) as u32;
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("AppData").join("Local"));
    let roaming = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("AppData").join("Roaming"));
    let app = CONFIG_DIR.get().cloned().unwrap_or_else(|| local.join("com.qisato.hiwara"));
    let path = match dir {
        1 => home.join("Music"),
        2 => local.join("Temp"),
        3 => roaming,
        4 => roaming,
        5 => local,
        6 => home.join("Documents"),
        7 => home.join("Downloads"),
        8 => home.join("Pictures"),
        9 => home.join("Public"),
        10 => home.join("Videos"),
        11 => std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or(home),
        12 => std::env::temp_dir(),
        13 | 14 | 15 => app.clone(),
        16 => app.join("cache"),
        17 => app.join("logs"),
        18 => home.join("Desktop"),
        _ => app,
    };
    let _ = std::fs::create_dir_all(&path);
    Ok(json!(path.to_string_lossy().to_string()))
}

fn sql_load(args: &Value) -> Result<Value, String> {
    let db = arg_str(args, "db")?;
    let file = db.strip_prefix("sqlite:").unwrap_or(&db);
    let path = if Path::new(file).is_absolute() {
        PathBuf::from(file)
    } else if let Some(dir) = CONFIG_DIR.get() {
        dir.join(file)
    } else {
        PathBuf::from(file)
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let pool = RUNTIME.block_on(async {
        SqlitePool::connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        ).await
    }).map_err(|e| format!("打开数据库失败: {e}"))?;
    if let Ok(mut pools) = DB_POOLS.lock() {
        pools.insert(db.clone(), pool);
    }
    Ok(json!(db))
}

fn sql_arguments(values: &[Value]) -> Result<SqliteArguments<'static>, String> {
    let mut args = SqliteArguments::default();
    for v in values {
        match v {
            Value::Null => { let _ = args.add(None::<String>); }
            Value::Bool(b) => { let _ = args.add(*b as i64); }
            Value::Number(n) => {
                if let Some(i) = n.as_i64() { let _ = args.add(i); }
                else if let Some(f) = n.as_f64() { let _ = args.add(f); }
                else { let _ = args.add(None::<String>); }
            }
            Value::String(s) => { let _ = args.add(s.clone()); }
            other => { let _ = args.add(other.to_string()); }
        }
    }
    Ok(args)
}

fn sql_execute(args: &Value) -> Result<Value, String> {
    let db = arg_str(args, "db")?;
    let query = arg_str(args, "query")?;
    let values: Vec<Value> = serde_json::from_value(args.get("values").cloned().unwrap_or(json!([])))
        .map_err(|e| e.to_string())?;
    let pool = {
        let pools = DB_POOLS.lock().map_err(|e| e.to_string())?;
        pools.get(&db).cloned().ok_or_else(|| format!("数据库未加载: {db}"))?
    };
    let bind = sql_arguments(&values)?;
    let result = RUNTIME.block_on(async {
        sqlx::query_with(&query, bind).execute(&pool).await
    }).map_err(|e| format!("SQL 执行失败: {e}"))?;
    Ok(json!([result.rows_affected(), result.last_insert_rowid()]))
}

fn sql_select(args: &Value) -> Result<Value, String> {
    let db = arg_str(args, "db")?;
    let query = arg_str(args, "query")?;
    let values: Vec<Value> = serde_json::from_value(args.get("values").cloned().unwrap_or(json!([])))
        .map_err(|e| e.to_string())?;
    let pool = {
        let pools = DB_POOLS.lock().map_err(|e| e.to_string())?;
        pools.get(&db).cloned().ok_or_else(|| format!("数据库未加载: {db}"))?
    };
    let bind = sql_arguments(&values)?;
    let rows = RUNTIME.block_on(async {
        sqlx::query_with(&query, bind).fetch_all(&pool).await
    }).map_err(|e| format!("SQL 查询失败: {e}"))?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut obj = serde_json::Map::new();
        for col in row.columns() {
            let name = col.name();
            let val: Value = match col.type_info().name() {
                "TEXT" | "VARCHAR" | "NULL" => row.try_get::<Option<String>, _>(name)
                    .ok().flatten().map(Value::String).unwrap_or(Value::Null),
                "INTEGER" => row.try_get::<Option<i64>, _>(name)
                    .ok().flatten().map(|v| json!(v)).unwrap_or(Value::Null),
                "REAL" | "FLOAT" => row.try_get::<Option<f64>, _>(name)
                    .ok().flatten().map(|v| json!(v)).unwrap_or(Value::Null),
                "BLOB" => row.try_get::<Option<Vec<u8>>, _>(name)
                    .ok().flatten().map(|b| json!(b)).unwrap_or(Value::Null),
                _ => row.try_get::<Option<String>, _>(name)
                    .ok().flatten().map(Value::String).unwrap_or(Value::Null),
            };
            obj.insert(name.to_string(), val);
        }
        out.push(Value::Object(obj));
    }
    Ok(json!(out))
}
