use hiwara_core::*;
use hiwara_core::download::{
    cancel_download, download_video, get_active_downloads, get_download_count, get_queue_length,
    get_queue_position, is_downloading, is_in_queue, is_paused, pause_download, remove_file,
    resume_download, unpause_download,
};
use hiwara_core::network::{
    delete_https_request, get_https_request, post_https_request, send_https_request,
    send_https_request_binary,
};

mod webview;
use webview::{inject_webview_script, inject_webview_initialization_script};

/// Windows 通用版便携包内置 WebView2 固定版本运行时（与 exe 同级的 webview2/ 目录）。
/// 必须在任何 Tauri/WebView 初始化之前设置该环境变量；系统已装常青版且无内置运行时时行为不变。
#[cfg(windows)]
fn use_bundled_webview2() {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };
    let dir = match exe.parent() {
        Some(d) => d.join("webview2"),
        None => return,
    };
    if !dir.join("msedgewebview2.exe").is_file() {
        return;
    }
    if std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").is_some() {
        return;
    }
    std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &dir);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(windows)]
    use_bundled_webview2();

    let mut context = tauri::generate_context!();

    // 部分 Windows 环境的 Edge WebView2 渲染进程在 AppContainer 沙箱下启动即崩溃
    // （Breadcrumbs: StartNav1 -> ERR_ABORTED -> RenderProcessGone），表现为窗口白屏。
    // 为 WebView2 追加 --no-sandbox，确保页面能稳定渲染。
    #[cfg(target_os = "windows")]
    for window in context.config_mut().app.windows.iter_mut() {
        let args = window.additional_browser_args.get_or_insert_with(String::new);
        if !args.contains("--no-sandbox") {
            if !args.is_empty() {
                args.push(' ');
            }
            args.push_str("--no-sandbox");
        }
    }

    // 启动 Rust 本地转发网关：专门承接「与远程服务器的通信」，
    // 由 proxy.rs 的四档策略统一决定直连或经系统 / HTTP / SOCKS5 代理转发。
    // 注意：主 WebView 加载的是应用自身页面（本地 devUrl / tauri.localhost），
    // 不能给它设置 proxy_url，否则本地页面、IPC、HMR 等通信也会被一并劫持。
    // 只有以下三类服务器通信会经 Rust 层：
    //   1) 业务 API / 图片：invoke -> network.rs -> proxy::client_builder()
    //   2) 媒体流：<video src="http://127.0.0.1:<port>/relay?url=...">
    //   3) 内嵌外站子 WebView：create_embedded_webview 单独绑定网关代理
    match gateway::start() {
        Ok(url) => eprintln!("[gateway] 本地转发网关已启动: {url}"),
        Err(error) => eprintln!("[gateway] 启动失败: {error}"),
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_sql::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_device::init())
        .plugin(tauri_plugin_mwebview::init())
        .setup(|app| {
            use tauri::{Emitter, Manager};
            let handle = app.handle().clone();
            events::set_emitter(move |event, payload| {
                let _ = handle.emit(event, payload);
            });
            if let Ok(dir) = app.path().app_config_dir() {
                proxy::set_config_dir(dir);
            }
            proxy::load_from_disk();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            greet,
            test,
            download_video,
            cancel_download,
            pause_download,
            resume_download,
            unpause_download,
            is_downloading,
            is_paused,
            get_active_downloads,
            get_download_count,
            get_queue_length,
            get_queue_position,
            remove_file,
            is_in_queue,
            send_https_request,
            get_https_request,
            post_https_request,
            delete_https_request,
            send_https_request_binary,
            inject_webview_script,
            inject_webview_initialization_script,
            proxy::get_proxy_settings,
            proxy::set_proxy_settings,
            proxy::test_proxy,
            proxy::system_proxy_available,
            get_gateway_url,
            wrap_media_url,
            create_embedded_webview
        ])
        .run(context)
        .expect("error while running tauri application");
}

/// 前端获取本地网关地址（例如拼接媒体转发地址）。
#[tauri::command]
fn get_gateway_url() -> String {
    gateway::url().unwrap_or("").to_string()
}

/// 将媒体直链包装为经 Rust 网关转发的本地地址。
#[tauri::command]
fn wrap_media_url(url: String) -> String {
    gateway::media_url(&url)
}

/// 桌面端创建内嵌子 WebView，并显式绑定本地网关代理，确保子页面也不直连服务器。
#[tauri::command]
fn create_embedded_webview(
    app: tauri::AppHandle,
    label: String,
    url: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    #[cfg(desktop)]
    {
        use tauri::{LogicalPosition, LogicalSize, Manager, WebviewUrl};
        let window = app
            .get_window("main")
            .or_else(|| app.windows().values().next().cloned())
            .ok_or_else(|| "找不到主窗口".to_string())?;
        let parsed = tauri::Url::parse(&url).map_err(|error| error.to_string())?;
        let mut builder = tauri::webview::WebviewBuilder::new(label, WebviewUrl::External(parsed))
            .focused(true);
        #[cfg(not(target_os = "macos"))]
        {
            builder = builder.transparent(true);
            // macOS WKWebView 无 per-webview 代理能力（且 macos-proxy 需要 macOS 14+），
            // 其他桌面端显式绑定本地网关，确保外站子 WebView 也不直连服务器。
            if let Some(gateway_url) = gateway::url() {
                let proxy_url = tauri::Url::parse(gateway_url).map_err(|error| error.to_string())?;
                builder = builder.proxy_url(proxy_url);
            }
        }
        window
            .add_child(
                builder,
                LogicalPosition::new(x, y),
                LogicalSize::new(width.max(1.0), height.max(1.0)),
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, label, url, x, y, width, height);
        Err("内嵌 WebView 仅桌面端支持".to_string())
    }
}

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[tauri::command]
fn test() -> String {
    "RUST\u{4ee3}\u{7801}\u{6d4b}\u{8bd5}".to_string()
}
