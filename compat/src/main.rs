//! Hiwara 兼容宿主：纯本机回环服务（老版 Windows XP / Vista / Win7）。
//!
//! 与 bilibili-download 的兼容架构一致：
//!   - `hiwara-desktop.exe`（无 CRT 纯 C 启动器）负责拉起本服务、Supermium 内核与原生窗口；
//!   - 本程序只通过 `std::net::TcpListener` 在 127.0.0.1 提供本地页面与桥接 API，
//!     不依赖 tokio/mio 的 Winsock 路径，兼容 XP 的 socket 行为；
//!   - 复用 `hiwara-core` 的全部 Rust 业务逻辑（代理、网关、网络请求、下载队列、事件总线）。
//!   - GUI 子系统启动，由启动器以 CREATE_NO_WINDOW + SW_HIDE 拉起，绝不弹黑窗。

#![cfg_attr(windows, windows_subsystem = "windows")]

use hiwara_core::{download, events, gateway, network, proxy};
use once_cell::sync::Lazy;
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteArguments, SqlitePool};
use sqlx::{Arguments, Column, Row, TypeInfo};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

static RUNTIME: Lazy<tokio::runtime::Runtime> = Lazy::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("创建 tokio 运行时失败")
});

static EVENT_SUB_ID: AtomicU64 = AtomicU64::new(1);
static EVENT_SUBSCRIBERS: Lazy<Mutex<Vec<(u64, mpsc::SyncSender<String>)>>> =
    Lazy::new(|| Mutex::new(Vec::new()));
static DB_POOLS: Lazy<Mutex<HashMap<String, SqlitePool>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
static WEB_DIR: OnceLock<PathBuf> = OnceLock::new();
static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();

const BRIDGE_JS: &str = include_str!("../web/compat-bridge.js");

fn main() {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let web_dir = std::env::var_os("HIWARA_WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| exe_dir.join("web"));
    let _ = WEB_DIR.set(web_dir);

    // 与 Tauri app_config_dir() 在 Windows 上保持一致（%APPDATA%\com.qisato.hiwara），
    // 避免通用版与兼容版的代理设置读到不同目录。
    let config_dir = std::env::var_os("HIWARA_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let base = std::env::var_os("APPDATA")
                .or_else(|| std::env::var_os("LOCALAPPDATA"))
                .map(PathBuf::from)
                .unwrap_or_else(|| exe_dir.clone());
            base.join("com.qisato.hiwara")
        });
    let _ = std::fs::create_dir_all(&config_dir);
    proxy::set_config_dir(config_dir.clone());
    let _ = CONFIG_DIR.set(config_dir.clone());
    proxy::load_from_disk();

    match gateway::start() {
        Ok(url) => eprintln!("[hiwara-compat] gateway started: {url}"),
        Err(error) => eprintln!("[hiwara-compat] gateway failed: {error}"),
    }

    events::set_emitter(|event, payload| {
        let line = json!({ "event": event, "payload": payload }).to_string();
        if let Ok(mut subs) = EVENT_SUBSCRIBERS.lock() {
            // 顺带清理已断开的 SSE 订阅，避免旧连接累积拖慢事件分发
            subs.retain(|(_, sender)| {
                !matches!(
                    sender.try_send(line.clone()),
                    Err(mpsc::TrySendError::Disconnected(_))
                )
            });
        }
    });

    // 提前初始化运行时，使 download_video 的 tokio::spawn 有稳定上下文
    let _ = *RUNTIME;

    let args: Vec<String> = std::env::args().collect();
    let requested_port = parse_arg(&args, "--port").and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
    let port_file = parse_arg(&args, "--port-file").map(PathBuf::from);

    let listener = match TcpListener::bind(("127.0.0.1", requested_port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("[hiwara-compat] bind failed: {e}");
            std::process::exit(1);
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let origin = format!("http://127.0.0.1:{port}");
    eprintln!("[hiwara-compat] bridge: {origin}");

    // 通知启动器本机回环端口已就绪
    if let Some(path) = port_file {
        if let Err(e) = std::fs::write(&path, port.to_string()) {
            eprintln!("[hiwara-compat] write port file failed: {e}");
        }
    }

    // 写入内核偏好，彻底关闭自动翻译等内置功能（部分 Supermium 版本不响应 --disable-features=Translate）
    // 路径与 launcher.c 的 --user-data-dir 保持一致
    prepare_browser_profile(&config_dir.join("webview"));

    let server_origin = origin.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(stream) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
                    let server_origin = server_origin.clone();
                    let _ = std::thread::Builder::new()
                        .name("hiwara-compat-http".into())
                        .spawn(move || {
                            if let Err(e) = handle_connection(stream, &server_origin) {
                                eprintln!("[hiwara-compat] conn error: {e}");
                            }
                        });
                }
                Err(_) => break,
            }
        }
    });

    // 由 hiwara-desktop.exe 管理生命周期；子进程在窗口关闭时被终止。
    loop {
        thread::park();
    }
}

fn parse_arg(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// 在启动内核前写入用户目录偏好，屏蔽自动翻译等自带功能。
fn prepare_browser_profile(user_data: &Path) {
    let pref = user_data.join("Default").join("Preferences");
    if let Some(parent) = pref.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut root: Value = std::fs::read(&pref)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = root.as_object_mut() {
        obj.insert("translate".into(), json!({ "enabled": false }));
        obj.insert("translate_blocked_languages".into(), json!(["en", "ja", "ko", "ru", "fr", "de", "es"]));
        obj.insert("translate_accepted_count".into(), json!({}));
        obj.insert("translate_denied_count_for_language".into(), json!({}));
        obj.insert("credentials_enable_service".into(), json!(false));
    }
    if let Ok(text) = serde_json::to_string(&root) {
        let _ = std::fs::write(&pref, text);
    }
}

fn handle_connection(mut stream: TcpStream, origin: &str) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut header_end = None;
    let mut content_length = 0usize;
    loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(text) = find_header_end(&buf) {
            if header_end.is_none() {
                for line in text.lines() {
                    if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        content_length = rest.trim().parse().unwrap_or(0);
                    }
                }
                header_end = Some(text.len() + 4);
            }
            if buf.len() >= header_end.unwrap() + content_length {
                break;
            }
        }
        if buf.len() > 8 * 1024 * 1024 {
            break;
        }
    }
    let head_end = match header_end {
        Some(v) if v <= buf.len() => v,
        _ => return Ok(()),
    };
    let head = String::from_utf8_lossy(&buf[..head_end - 4]).to_string();
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let raw_path = parts.next().unwrap_or("/");
    let path = raw_path.split('?').next().unwrap_or("/");
    let body = &buf[head_end..(head_end + content_length).min(buf.len())];

    if std::env::var_os("HIWARA_DEBUG_HTTP").is_some() {
        eprintln!("[http] {method} {path}");
    }
    match (method, path) {
        ("POST", "/api/compat/invoke") => {
            let response = match serde_json::from_slice::<Value>(body) {
                Ok(req) => {
                    let cmd = req.get("cmd").and_then(Value::as_str).unwrap_or("").to_string();
                    let args = req.get("args").cloned().unwrap_or(json!({}));
                    match dispatch(&cmd, &args) {
                        Ok(data) => json!({ "ok": true, "data": data }),
                        Err(error) => json!({ "ok": false, "error": error }),
                    }
                }
                Err(error) => json!({ "ok": false, "error": format!("请求格式错误: {error}") }),
            };
            write_json(&mut stream, 200, &response)?;
        }
        ("GET", "/api/events") => {
            let (tx, rx) = mpsc::sync_channel::<String>(64);
            let sub_id = EVENT_SUB_ID.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut subs) = EVENT_SUBSCRIBERS.lock() {
                subs.push((sub_id, tx));
            }
            let response = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nAccess-Control-Allow-Origin: *\r\n\r\nretry: 1000\r\n\n";
            if stream.write_all(response.as_bytes()).is_err() {
                if let Ok(mut subs) = EVENT_SUBSCRIBERS.lock() {
                    subs.retain(|(id, _)| *id != sub_id);
                }
                return Ok(());
            }
            let _ = stream.flush();
            while let Ok(line) = rx.recv() {
                let frame = format!("data: {line}\n\n");
                if stream.write_all(frame.as_bytes()).is_err() {
                    break;
                }
                let _ = stream.flush();
            }
            if let Ok(mut subs) = EVENT_SUBSCRIBERS.lock() {
                subs.retain(|(id, _)| *id != sub_id);
            }
        }
        ("GET", "/api/compat/state") => {
            write_json(&mut stream, 200, &json!({ "ok": true, "origin": origin }))?;
        }
        ("GET", "/compat-bridge.js") => {
            write_bytes(&mut stream, 200, "application/javascript; charset=utf-8", BRIDGE_JS.as_bytes())?;
        }
        ("GET", "/app.ico") => {
            let icon = WEB_DIR.get()
                .and_then(|p| p.parent())
                .map(|p| p.join("app.ico"));
            if let Some(icon) = icon {
                if let Ok(bytes) = std::fs::read(&icon) {
                    return write_bytes(&mut stream, 200, "image/x-icon", &bytes);
                }
            }
            write_json(&mut stream, 404, &json!({ "ok": false, "error": "not found" }))?;
        }
        ("GET", _) => serve_static(&mut stream, path)?,
        _ => write_json(&mut stream, 404, &json!({ "ok": false, "error": "not found" }))?,
    }
    Ok(())
}

fn find_header_end(buf: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(buf).ok()?;
    let pos = text.find("\r\n\r\n")?;
    Some(&text[..pos])
}

fn write_json(stream: &mut TcpStream, status: u16, value: &Value) -> std::io::Result<()> {
    let body = value.to_string();
    write_bytes(stream, status, "application/json; charset=utf-8", body.as_bytes())
}

fn write_bytes(stream: &mut TcpStream, status: u16, mime: &str, body: &[u8]) -> std::io::Result<()> {
    write_bytes_with_cache(stream, status, mime, body, "no-store")
}

fn write_bytes_with_cache(
    stream: &mut TcpStream,
    status: u16,
    mime: &str,
    body: &[u8],
    cache_control: &str,
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: {cache_control}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    let _ = stream.flush();
    Ok(())
}

fn mime_for(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".html") || lower.ends_with(".htm") { "text/html; charset=utf-8" }
    else if lower.ends_with(".js") || lower.ends_with(".mjs") { "application/javascript; charset=utf-8" }
    else if lower.ends_with(".css") { "text/css; charset=utf-8" }
    else if lower.ends_with(".json") { "application/json; charset=utf-8" }
    else if lower.ends_with(".svg") { "image/svg+xml" }
    else if lower.ends_with(".png") { "image/png" }
    else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") { "image/jpeg" }
    else if lower.ends_with(".gif") { "image/gif" }
    else if lower.ends_with(".webp") { "image/webp" }
    else if lower.ends_with(".ttf") { "font/ttf" }
    else if lower.ends_with(".woff2") { "font/woff2" }
    else if lower.ends_with(".ico") { "image/x-icon" }
    else if lower.ends_with(".mp4") { "video/mp4" }
    else if lower.ends_with(".wasm") { "application/wasm" }
    else { "application/octet-stream" }
}

fn serve_static(stream: &mut TcpStream, path: &str) -> std::io::Result<()> {
    let web = WEB_DIR.get().map(PathBuf::as_path).unwrap_or(Path::new("web"));
    let rel = path.trim_start_matches('/');
    let rel = if rel.is_empty() { "index.html" } else { rel };
    let target = web.join(rel);
    if !target.starts_with(web) || !target.is_file() {
        return write_json(stream, 404, &json!({ "ok": false, "error": "not found" }));
    }
    let content = std::fs::read(&target)?;
    if rel == "index.html" {
        let mut html = String::from_utf8_lossy(&content).to_string();
        html = replace_title_and_icon(&html);
        if !html.contains("/compat-bridge.js") {
            let marker = "<script type=\"module\"";
            if let Some(pos) = html.find(marker) {
                let injection = "<script src=\"/compat-bridge.js\"></script>\n    ";
                html.insert_str(pos, injection);
            }
        }
        return write_bytes(stream, 200, mime_for(rel), html.as_bytes());
    }
    write_bytes_with_cache(stream, 200, mime_for(rel), &content, "public, max-age=86400")
}

fn replace_title_and_icon(html: &str) -> String {
    let mut out = html.to_string();
    if let Some(start) = out.find("<title>") {
        if let Some(end) = out[start..].find("</title>") {
            let end = start + end + "</title>".len();
            out.replace_range(start..end, "<title>Hiwara</title>");
        }
    }
    let lower = out.to_ascii_lowercase();
    if let Some(start) = lower.find("<link rel=\"icon\"") {
        if let Some(end) = lower[start..].find('>') {
            let end = start + end + 1;
            out.replace_range(
                start..end,
                "<link rel=\"icon\" type=\"image/x-icon\" href=\"/app.ico\" />",
            );
        }
    }
    out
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

fn dispatch(cmd: &str, args: &Value) -> Result<Value, String> {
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
