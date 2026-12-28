//! 代理配置（系统 / 手动 / 无代理三档）。
//!
//! 代理值有两个使用时机：
//! - 启动阶段：WebView 代理只在创建窗口时生效，因此必须在 `run()` 之前读文件；
//!   那时还没有 `AppHandle`，用 dirs 按 Tauri 的 app_config_dir 规则直接算路径。
//! - 运行阶段：命令读写同一份文件，reqwest 请求按当前内存态决定代理方式。

use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Url};

const PROXY_FILE_NAME: &str = "proxy.json";

// 回环地址不走代理：aria2 RPC 等本地服务若被转发出去会直接失效。
const NO_PROXY_HOSTS: &str = "localhost,127.0.0.1,::1";

const TEST_TARGET: &str = "https://api.iwara.tv/videos?limit=1";

/// 覆盖 additional_browser_args 时 wry 不再补它的默认参数，这里手动带齐再追加强制直连。
#[cfg(windows)]
pub const DIRECT_BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --no-proxy-server";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    /// 跟随系统或环境变量里的代理设置，默认模式
    #[default]
    System,
    /// 使用填写的代理地址
    Manual,
    /// 不使用任何代理
    Direct,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProxySettings {
    #[serde(default)]
    pub mode: ProxyMode,
    #[serde(default)]
    pub url: String,
}

impl ProxySettings {
    pub fn new(mode: ProxyMode, url: String) -> Self {
        Self { mode, url }
    }
}

#[derive(Debug, Serialize)]
pub struct ProxyTestResult {
    pub ok: bool,
    pub millis: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

static SETTINGS: Lazy<RwLock<ProxySettings>> = Lazy::new(|| RwLock::new(ProxySettings::default()));
static SHARED_HTTP_CLIENT: Lazy<RwLock<Option<reqwest::Client>>> = Lazy::new(|| RwLock::new(None));

/// 当前生效的代理配置（未加载时为默认值：系统代理）。
pub fn current() -> ProxySettings {
    SETTINGS.read().map(|s| s.clone()).unwrap_or_default()
}

/// 清空共享 HTTP 客户端缓存，使下次请求按最新代理配置重建连接池。
pub fn invalidate_shared_client() {
    if let Ok(mut guard) = SHARED_HTTP_CLIENT.write() {
        *guard = None;
    }
}

fn store(settings: ProxySettings) {
    if let Ok(mut guard) = SETTINGS.write() {
        *guard = settings;
    }
    invalidate_shared_client();
}

fn desktop_config_file(identifier: &str) -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join(identifier).join(PROXY_FILE_NAME))
}

fn app_config_file(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(PROXY_FILE_NAME))
}

/// 启动阶段读取配置，供 WebView 代理注入使用。
pub fn startup_settings(identifier: &str) -> ProxySettings {
    desktop_config_file(identifier)
        .map(|path| read_file(&path))
        .unwrap_or_default()
}

/// 应用启动后把磁盘配置载入内存，之后所有 reqwest 请求都按它走。
pub fn load_from_disk(app: &AppHandle) {
    let Some(path) = app_config_file(app) else {
        eprintln!("[proxy] 无法定位应用配置目录，代理配置未加载");
        return;
    };
    store(read_file(&path));
}

fn read_file(path: &Path) -> ProxySettings {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            eprintln!("[proxy] 解析 {} 失败: {error}", path.display());
            ProxySettings::default()
        }),
        Err(_) => ProxySettings::default(),
    }
}

fn write_file(path: &Path, settings: &ProxySettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建配置目录失败: {error}"))?;
    }
    let text =
        serde_json::to_string_pretty(settings).map_err(|error| format!("序列化代理配置失败: {error}"))?;
    std::fs::write(path, text).map_err(|error| format!("写入代理配置失败: {error}"))
}

/// 解析用户输入，缺协议时按 http 处理。
fn parse_url(raw: &str) -> Option<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let url = Url::parse(&with_scheme).ok()?;
    match url.scheme() {
        "http" | "https" | "socks5" | "socks5h" => {}
        _ => return None,
    }
    url.host_str()?;
    Some(url)
}

pub fn normalize(raw: &str) -> Option<String> {
    parse_url(raw).map(|url| url.to_string())
}

/// WebView 只认 http / socks5 且必须带端口；只有手动模式返回地址，其它模式由调用方跳过注入。
pub fn webview_proxy_url(settings: &ProxySettings) -> Option<Url> {
    if settings.mode != ProxyMode::Manual {
        return None;
    }
    let url = parse_url(&settings.url)?;
    if !matches!(url.scheme(), "http" | "socks5") {
        return None;
    }
    url.port()?;
    Some(url)
}

/// 无代理模式下需要让 WebView 强制直连；系统模式不干预。
pub fn webview_forces_direct(settings: &ProxySettings) -> bool {
    settings.mode == ProxyMode::Direct
}

fn apply_proxy(builder: reqwest::ClientBuilder, settings: &ProxySettings) -> reqwest::ClientBuilder {
    match settings.mode {
        // reqwest 默认就会读取系统与环境变量里的代理
        ProxyMode::System => builder,
        ProxyMode::Direct => builder.no_proxy(),
        ProxyMode::Manual => {
            let Some(url) = parse_url(&settings.url) else {
                eprintln!("[proxy] 代理地址无法解析，按直连处理: {}", settings.url);
                return builder.no_proxy();
            };
            match reqwest::Proxy::all(url) {
                Ok(proxy) => {
                    builder.proxy(proxy.no_proxy(reqwest::NoProxy::from_string(NO_PROXY_HOSTS)))
                }
                Err(error) => {
                    eprintln!("[proxy] 代理不可用，按直连处理: {error}");
                    builder.no_proxy()
                }
            }
        }
    }
}

/// 按当前代理配置创建 reqwest 客户端构造器。
pub fn client_builder() -> reqwest::ClientBuilder {
    apply_proxy(reqwest::Client::builder(), &current())
}

/// 获取复用的共享 HTTP 客户端（复用 TCP/TLS/HTTP2 连接池；代理配置变更时自动重建）。
pub fn shared_http_client() -> Result<reqwest::Client, String> {
    if let Ok(guard) = SHARED_HTTP_CLIENT.read() {
        if let Some(client) = guard.as_ref() {
            return Ok(client.clone());
        }
    }

    let client = client_builder()
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {}", e))?;

    if let Ok(mut guard) = SHARED_HTTP_CLIENT.write() {
        *guard = Some(client.clone());
    }
    Ok(client)
}

fn client_builder_with(settings: &ProxySettings) -> reqwest::ClientBuilder {
    apply_proxy(reqwest::Client::builder(), settings)
}

#[tauri::command]
pub fn get_proxy_settings() -> ProxySettings {
    current()
}

#[tauri::command]
pub fn set_proxy_settings(
    app: AppHandle,
    mode: ProxyMode,
    url: String,
) -> Result<ProxySettings, String> {
    let normalized = if url.trim().is_empty() {
        String::new()
    } else {
        normalize(&url).ok_or_else(|| {
            "代理地址格式不正确，需要带端口号的 http 或 socks5 地址".to_string()
        })?
    };
    if mode == ProxyMode::Manual && normalized.is_empty() {
        return Err("手动代理模式必须填写代理地址".to_string());
    }
    let settings = ProxySettings::new(mode, normalized);
    let path = app_config_file(&app).ok_or_else(|| "无法定位应用配置目录".to_string())?;
    write_file(&path, &settings)?;
    store(settings.clone());
    Ok(settings)
}

/// 按指定模式试探能否拿到 iwara API 的 HTTP 响应。
/// 只要拿到响应（401/403/429 都算）就说明链路通，407 表示代理要求认证。
#[tauri::command]
pub async fn test_proxy(mode: ProxyMode, url: String) -> ProxyTestResult {
    let settings = ProxySettings::new(mode, url);
    let started = Instant::now();
    let client = match client_builder_with(&settings)
        .timeout(Duration::from_secs(10))
        .connect_timeout(Duration::from_secs(8))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            return ProxyTestResult {
                ok: false,
                millis: 0,
                status: None,
                error: Some(format!("创建客户端失败: {error}")),
            }
        }
    };

    match client
        .get(TEST_TARGET)
        .header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
        )
        .header("Accept", "application/json")
        .send()
        .await
    {
        Ok(response) => {
            let status = response.status().as_u16();
            if status == 407 {
                ProxyTestResult {
                    ok: false,
                    millis: started.elapsed().as_millis() as u64,
                    status: Some(status),
                    error: Some("代理要求认证，当前设置项不支持账号密码".to_string()),
                }
            } else {
                ProxyTestResult {
                    ok: true,
                    millis: started.elapsed().as_millis() as u64,
                    status: Some(status),
                    error: None,
                }
            }
        }
        Err(error) => ProxyTestResult {
            ok: false,
            millis: started.elapsed().as_millis() as u64,
            status: None,
            error: Some(error.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// 本地离线代理：不回真实流量，只把 CONNECT 的目标地址交给测试线程。
    /// 隧道里没有真实 TLS，请求本身必然失败，测试只关心代理有没有被用上。
    fn spawn_offline_connect_proxy() -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                if let Ok(n) = stream.read(&mut buf) {
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let target = head
                        .lines()
                        .next()
                        .unwrap_or("")
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("")
                        .to_string();
                    let _ = tx.send(target);
                    let _ = stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n");
                }
            }
        });
        (format!("http://127.0.0.1:{port}"), rx)
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    // 改环境变量会影响进程内并发跑的其它测试，涉及环境变量的测试串行执行
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct EnvGuard {
        saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    }

    impl EnvGuard {
        fn apply(pairs: &[(&'static str, Option<&str>)]) -> Self {
            let mut saved = Vec::new();
            for (key, value) in pairs {
                saved.push((*key, std::env::var_os(key)));
                match value {
                    Some(value) => std::env::set_var(key, value),
                    None => std::env::remove_var(key),
                }
            }
            Self { saved }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (key, value) in self.saved.drain(..) {
                match value {
                    Some(value) => std::env::set_var(key, value),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    fn env_manual_proxy() -> Option<String> {
        std::env::var("HIWARA_TEST_MANUAL_PROXY")
            .ok()
            .filter(|value| !value.trim().is_empty())
    }

    fn no_proxy_enabled() -> bool {
        std::env::var("HIWARA_TEST_NO_PROXY")
            .map(|value| value.trim() == "1")
            .unwrap_or(false)
    }

    fn real_client(settings: &ProxySettings) -> reqwest::Client {
        client_builder_with(settings)
            .timeout(Duration::from_secs(10))
            .connect_timeout(Duration::from_secs(8))
            .build()
            .expect("创建客户端失败")
    }

    fn request_target(client: &reqwest::Client) -> reqwest::Response {
        runtime()
            .block_on(async { client.get(TEST_TARGET).send().await })
            .expect("真实请求失败")
    }

    /// 离线测试：不依赖真实代理和 API 响应；覆盖协议补全、WebView 地址选择、CONNECT 走向、回环绕过。
    #[test]
    fn offline_proxy_parsing_and_routing() {
        assert_eq!(
            normalize("proxy.example:8080").as_deref(),
            Some("http://proxy.example:8080/")
        );
        assert_eq!(
            normalize("socks5://proxy.example:8080").as_deref(),
            Some("socks5://proxy.example:8080")
        );
        assert_eq!(normalize("ftp://proxy.example:8080"), None);

        let webview = |mode: ProxyMode, url: &str| {
            webview_proxy_url(&ProxySettings::new(mode, url.to_string()))
        };
        assert!(webview(ProxyMode::Manual, "http://proxy.example:8080").is_some());
        assert!(webview(ProxyMode::Manual, "socks5://proxy.example:8080").is_some());
        assert!(webview(ProxyMode::System, "http://proxy.example:8080").is_none());
        assert!(webview(ProxyMode::Direct, "http://proxy.example:8080").is_none());
        assert!(webview(ProxyMode::Manual, "https://proxy.example:8080").is_none());
        assert!(webview(ProxyMode::Manual, "http://proxy.example").is_none());
        assert!(webview_forces_direct(&ProxySettings::new(ProxyMode::Direct, String::new())));
        assert!(!webview_forces_direct(&ProxySettings::default()));

        let (proxy_url, rx) = spawn_offline_connect_proxy();
        let manual = client_builder_with(&ProxySettings::new(ProxyMode::Manual, proxy_url))
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        runtime().block_on(async {
            let _ = manual.get("https://api.iwara.tv/").send().await;
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).expect("请求没有经过代理"),
            "api.iwara.tv:443"
        );

        let (proxy_url, rx) = spawn_offline_connect_proxy();
        let manual = client_builder_with(&ProxySettings::new(ProxyMode::Manual, proxy_url))
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        runtime().block_on(async {
            let _ = manual.get("http://127.0.0.1:1/").send().await;
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(500)).is_err(),
            "回环地址不应经过代理"
        );

        let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (proxy_url, rx) = spawn_offline_connect_proxy();
        let env = EnvGuard::apply(&[
            ("HTTPS_PROXY", Some(proxy_url.as_str())),
            ("ALL_PROXY", None),
            ("HTTP_PROXY", None),
        ]);
        let system = client_builder_with(&ProxySettings::default())
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        runtime().block_on(async {
            let _ = system.get("https://api.iwara.tv/").send().await;
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).expect("系统代理模式没有读取环境变量代理"),
            "api.iwara.tv:443"
        );
        drop(env);

        let (proxy_url, rx) = spawn_offline_connect_proxy();
        let _env = EnvGuard::apply(&[
            ("HTTPS_PROXY", Some(proxy_url.as_str())),
            ("ALL_PROXY", None),
            ("HTTP_PROXY", None),
        ]);
        let direct = client_builder_with(&ProxySettings::new(ProxyMode::Direct, String::new()))
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        runtime().block_on(async {
            let _ = direct.get("https://api.iwara.tv/").send().await;
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(500)).is_err(),
            "无代理模式不应读取系统代理"
        );
    }

    /// 需要真实手动代理：未设置 HIWARA_TEST_MANUAL_PROXY 时为空测试。
    #[test]
    fn real_manual_proxy() {
        let Some(proxy) = env_manual_proxy() else {
            eprintln!("跳过：未设置 HIWARA_TEST_MANUAL_PROXY");
            return;
        };
        let response = request_target(&real_client(&ProxySettings::new(ProxyMode::Manual, proxy)));
        assert_ne!(response.status().as_u16(), 407, "代理要求认证");
    }

    /// 测试者需要自行配置系统代理；未配置时，system 模式等同于无代理。
    #[test]
    fn real_system_proxy() {
        let response = request_target(&real_client(&ProxySettings::default()));
        assert_ne!(response.status().as_u16(), 407, "系统代理要求认证");
    }

    /// 真实无代理：设置 HIWARA_TEST_NO_PROXY=1 后运行；直连失败本身就是需要覆盖的失败场景。
    #[test]
    fn real_direct() {
        if !no_proxy_enabled() {
            eprintln!("跳过：未设置 HIWARA_TEST_NO_PROXY=1");
            return;
        }
        let settings = ProxySettings::new(ProxyMode::Direct, String::new());
        let response = request_target(&real_client(&settings));
        assert_ne!(response.status().as_u16(), 407);
    }

    /// 需要真实手动代理，并自行配置系统代理；未设置 HIWARA_TEST_MANUAL_PROXY 时为空测试。
    /// 依次在手动与 system 之间切换并连续请求；代理接线由 offline_proxy_parsing_and_routing 覆盖。
    #[test]
    fn real_switch_manual_and_system() {
        let Some(proxy) = env_manual_proxy() else {
            eprintln!("跳过：未设置 HIWARA_TEST_MANUAL_PROXY");
            return;
        };
        for round in 1..=2 {
            let manual =
                request_target(&real_client(&ProxySettings::new(ProxyMode::Manual, proxy.clone())));
            assert_ne!(manual.status().as_u16(), 407, "第 {round} 轮手动代理请求失败");
            let system = request_target(&real_client(&ProxySettings::default()));
            assert_ne!(system.status().as_u16(), 407, "第 {round} 轮 system 请求失败");
        }
    }
}
