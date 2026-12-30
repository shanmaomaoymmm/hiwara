//! 代理配置（无代理 / 跟随系统 / HTTP / SOCKS5 四档）。
//!
//! 与远程服务器的通信——业务 API、图片、媒体流与内嵌外站网页——都经 Rust
//! 本地转发网关（见 `gateway.rs`）或 `client_builder()`，由这里的策略统一决定
//! 直连或走哪一层代理；应用自身的本地页面与 Tauri IPC 不受影响。
//! - 启动阶段：`load_from_disk()` 用 `AppHandle` 读取磁盘配置；
//! - 运行阶段：网关与自定义 HTTP 命令共用同一份内存态，改设置后立即生效。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::RwLock;
use std::time::{Duration, Instant};

use hyper_util::client::proxy::matcher::Matcher;
use once_cell::sync::Lazy;
use serde::{Deserialize, Deserializer, Serialize};
use url::Url;

const PROXY_FILE_NAME: &str = "proxy.json";

// 回环地址不走代理：aria2 RPC 等本地服务若被转发出去会直接失效。
pub const NO_PROXY_HOSTS: &str = "localhost,127.0.0.1,::1";

const TEST_TARGET: &str = "https://api.iwara.tv/videos?limit=1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    /// 不使用代理服务器，Rust 直连目标；移动端没有系统代理能力时作为默认模式
    Direct,
    /// 跟随系统或环境变量里的代理设置，桌面端默认模式
    System,
    /// HTTP 代理（CONNECT 隧道）
    Http,
    /// SOCKS5 代理
    Socks5,
}

impl Default for ProxyMode {
    fn default() -> Self {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            Self::Direct
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            // 桌面端只有在确实存在系统/环境代理时才默认跟随系统，否则默认直连，
            // 避免在没有系统代理功能的系统上显示「系统代理」却等同直连。
            if system_proxy_supported() {
                Self::System
            } else {
                Self::Direct
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ProxySettings {
    #[serde(default)]
    pub mode: ProxyMode,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

/// 兼容 PR #27 写入的旧配置：mode = "manual" 时按 URL 协议拆分为 http / socks5。
impl<'de> Deserialize<'de> for ProxySettings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            #[serde(default)]
            mode: String,
            #[serde(default)]
            url: String,
            #[serde(default)]
            username: String,
            #[serde(default)]
            password: String,
        }
        let raw = Raw::deserialize(deserializer)?;
        let (mode, url) = match raw.mode.as_str() {
            "manual" => {
                let mode = if raw.url.trim().to_ascii_lowercase().starts_with("socks5") {
                    ProxyMode::Socks5
                } else {
                    ProxyMode::Http
                };
                (mode, raw.url)
            }
            "direct" => (ProxyMode::Direct, raw.url),
            "http" => (ProxyMode::Http, raw.url),
            "socks5" => (ProxyMode::Socks5, raw.url),
            _ => (ProxyMode::System, raw.url),
        };
        Ok(Self {
            mode,
            url,
            username: raw.username,
            password: raw.password,
        })
    }
}

impl ProxySettings {
    #[cfg(test)]
    pub fn new(mode: ProxyMode, url: String) -> Self {
        Self::with_auth(mode, url, String::new(), String::new())
    }

    pub fn with_auth(mode: ProxyMode, url: String, username: String, password: String) -> Self {
        Self {
            mode,
            url,
            username,
            password,
        }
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

/// 网关为一次连接选出的上游出口。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyRoute {
    /// Rust 与目标服务器直接建立 TCP 连接
    Direct,
    /// 通过 HTTP 代理（CONNECT / 绝对形式请求）
    HttpProxy {
        host: String,
        port: u16,
        auth: Option<String>,
    },
    /// 通过 SOCKS5 代理（RFC 1928）
    Socks5Proxy {
        host: String,
        port: u16,
        username: Option<String>,
        password: Option<String>,
    },
}

static SETTINGS: Lazy<RwLock<ProxySettings>> = Lazy::new(|| RwLock::new(ProxySettings::default()));

/// 当前生效的代理配置（未加载时为平台默认模式）。
pub fn current() -> ProxySettings {
    SETTINGS.read().map(|s| s.clone()).unwrap_or_default()
}

fn store(settings: ProxySettings) {
    if let Ok(mut guard) = SETTINGS.write() {
        *guard = settings;
    }
}

/// 宿主注入的配置目录（Tauri 用 app_config_dir，compat / 鸿蒙用各自的应用数据目录）。
static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_config_dir(dir: PathBuf) {
    let _ = CONFIG_DIR.set(dir);
}

fn app_config_file() -> Option<PathBuf> {
    CONFIG_DIR.get().map(|dir| dir.join(PROXY_FILE_NAME))
}

/// 应用启动后把磁盘配置载入内存，之后所有请求都按它走。
pub fn load_from_disk() {
    let Some(path) = app_config_file() else {
        eprintln!("[proxy] 无法定位应用配置目录，代理配置未加载");
        return;
    };
    store(read_file(&path));
}

fn read_file(path: &Path) -> ProxySettings {
    let settings = match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            eprintln!("[proxy] 解析 {} 失败: {error}", path.display());
            ProxySettings::default()
        }),
        Err(_) => ProxySettings::default(),
    };
    normalize_for_platform(settings)
}

/// 平台不支持系统代理时，把历史配置里残留的 system 回落为 direct，
/// 避免设置页显示「系统代理」而实际等同直连。
#[allow(unused_variables)]
fn normalize_for_platform(settings: ProxySettings) -> ProxySettings {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        if settings.mode == ProxyMode::System {
            return ProxySettings {
                mode: ProxyMode::Direct,
                ..settings
            };
        }
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        if settings.mode == ProxyMode::System && !system_proxy_supported() {
            return ProxySettings {
                mode: ProxyMode::Direct,
                ..settings
            };
        }
    }
    settings
}

fn write_file(path: &Path, settings: &ProxySettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建配置目录失败: {error}"))?;
    }
    let text =
        serde_json::to_string_pretty(settings).map_err(|error| format!("序列化代理配置失败: {error}"))?;
    std::fs::write(path, text).map_err(|error| format!("写入配置文件失败: {error}"))
}

/// 解析用户输入的代理地址，按所选模式补全协议并要求带端口。
pub fn parse_url(raw: &str, mode: ProxyMode) -> Option<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (scheme, rest) = if let Some(pos) = trimmed.find("://") {
        (&trimmed[..pos], &trimmed[pos + 3..])
    } else {
        match mode {
            ProxyMode::Socks5 => ("socks5", trimmed),
            _ => ("http", trimmed),
        }
    };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https" | "socks5" | "socks5h") {
        return None;
    }
    if rest.is_empty() || rest.contains('/') || rest.contains('?') || rest.contains('#') {
        return None;
    }
    let normalized_scheme = if scheme.eq_ignore_ascii_case("socks5h") {
        "socks5"
    } else if scheme.eq_ignore_ascii_case("https") {
        "http"
    } else {
        scheme
    };
    let url = Url::parse(&format!("{normalized_scheme}://{rest}")).ok()?;
    url.host_str()?;
    url.port()?;
    Some(url)
}

pub fn normalize(raw: &str, mode: ProxyMode) -> Option<String> {
    parse_url(raw, mode).map(|url| url.to_string())
}

/// 解析代理地址并合并独立的账号密码字段；若地址里已内嵌凭据则以地址为准。
fn parse_proxy_url(settings: &ProxySettings) -> Option<Url> {
    let mut url = parse_url(&settings.url, settings.mode)?;
    if url.username().is_empty() && !settings.username.trim().is_empty() {
        let _ = url.set_username(settings.username.trim());
        if !settings.password.is_empty() {
            let _ = url.set_password(Some(&settings.password));
        }
    }
    Some(url)
}

fn is_loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    matches!(host, "localhost" | "127.0.0.1" | "::1")
        || host.starts_with("127.")
        || host == "0:0:0:0:0:0:0:1"
}

/// 本机 / 回环地址：既绕过代理，也禁止进入服务器转发网关，避免自环或代理本地服务。
pub fn is_local_target(host: &str) -> bool {
    is_loopback(host) || host.eq_ignore_ascii_case("localhost")
}

/// 为一次目标连接决定上游出口，供 gateway 与 network 共用。
pub fn route_for(host: &str, port: u16, is_https: bool, settings: &ProxySettings) -> ProxyRoute {
    if is_local_target(host) {
        return ProxyRoute::Direct;
    }
    match settings.mode {
        ProxyMode::Direct => ProxyRoute::Direct,
        ProxyMode::Http | ProxyMode::Socks5 => {
            let Some(url) = parse_proxy_url(settings) else {
                return ProxyRoute::Direct;
            };
            let Some(proxy_host) = url.host_str() else {
                return ProxyRoute::Direct;
            };
            let proxy_port = url.port().unwrap_or(match settings.mode {
                ProxyMode::Socks5 => 1080,
                _ => 80,
            });
            let (username, password) = decode_userinfo(&url);
            if settings.mode == ProxyMode::Socks5 || url.scheme() == "socks5" {
                ProxyRoute::Socks5Proxy {
                    host: proxy_host.to_string(),
                    port: proxy_port,
                    username,
                    password,
                }
            } else {
                ProxyRoute::HttpProxy {
                    host: proxy_host.to_string(),
                    port: proxy_port,
                    auth: basic_auth_header(username.as_deref(), password.as_deref()),
                }
            }
        }
        ProxyMode::System => {
            let scheme = if is_https { "https" } else { "http" };
            let target = format!("{scheme}://{host}:{port}");
            let Ok(uri) = http::Uri::try_from(target) else {
                return ProxyRoute::Direct;
            };
            let Some(intercept) = Matcher::from_system().intercept(&uri) else {
                return ProxyRoute::Direct;
            };
            let proxy_uri = intercept.uri();
            let Some(proxy_host) = proxy_uri.host() else {
                return ProxyRoute::Direct;
            };
            let proxy_port = proxy_uri.port_u16().unwrap_or(if is_https { 443 } else { 80 });
            let (username, password) = match intercept.raw_auth() {
                Some((user, pass)) => (Some(user.to_string()), Some(pass.to_string())),
                None => (None, None),
            };
            if matches!(proxy_uri.scheme_str(), Some("socks5" | "socks5h")) {
                ProxyRoute::Socks5Proxy {
                    host: proxy_host.to_string(),
                    port: proxy_port,
                    username,
                    password,
                }
            } else {
                ProxyRoute::HttpProxy {
                    host: proxy_host.to_string(),
                    port: proxy_port,
                    auth: intercept.basic_auth().map(|value| value.to_str().unwrap_or("").to_string()),
                }
            }
        }
    }
}

fn decode_userinfo(url: &Url) -> (Option<String>, Option<String>) {
    if url.username().is_empty() {
        return (None, None);
    }
    (
        Some(url.username().to_string()),
        url.password().map(str::to_string),
    )
}

/// 生成 Proxy-Authorization Basic 头（不引入额外 base64 依赖）。
fn basic_auth_header(username: Option<&str>, password: Option<&str>) -> Option<String> {
    let (Some(user), Some(pass)) = (username, password) else {
        return None;
    };
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let raw = format!("{user}:{pass}");
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 63) as usize] as char);
        out.push(TABLE[((triple >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 63) as usize] as char
        } else {
            '='
        });
    }
    Some(format!("Basic {out}"))
}

fn apply_proxy(builder: reqwest::ClientBuilder, settings: &ProxySettings) -> reqwest::ClientBuilder {
    match settings.mode {
        // reqwest 开启 system-proxy feature 后会读取系统/环境变量代理
        ProxyMode::System => builder,
        ProxyMode::Direct => builder.no_proxy(),
        ProxyMode::Http | ProxyMode::Socks5 => {
            let Some(url) = parse_proxy_url(settings) else {
                eprintln!("[proxy] 代理地址无法解析，按直连处理: {}", settings.url);
                return builder.no_proxy();
            };
            match reqwest::Proxy::all(url) {
                Ok(proxy) => {
                    let no_proxy = std::env::var("NO_PROXY")
                        .or_else(|_| std::env::var("no_proxy"))
                        .unwrap_or_default();
                    let skip = if no_proxy.is_empty() {
                        NO_PROXY_HOSTS.to_string()
                    } else {
                        format!("{NO_PROXY_HOSTS},{no_proxy}")
                    };
                    builder.proxy(proxy.no_proxy(reqwest::NoProxy::from_string(&skip)))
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
/// 域名解析完全交给操作系统 DNS（含系统 hosts）：直连时由 OS 解析，
/// 走系统 / HTTP / SOCKS5 代理时由所选代理解析，应用不额外注入解析结果。
pub fn client_builder() -> reqwest::ClientBuilder {
    apply_proxy(reqwest::Client::builder(), &current())
}

fn client_builder_with(settings: &ProxySettings) -> reqwest::ClientBuilder {
    apply_proxy(reqwest::Client::builder(), settings)
}

#[cfg_attr(feature = "tauri-commands", tauri::command)]
pub fn get_proxy_settings() -> ProxySettings {
    normalize_for_platform(current())
}

/// 当前平台 / 环境是否存在可用的系统代理；移动端及未配置系统代理时返回 false。
#[cfg_attr(feature = "tauri-commands", tauri::command)]
pub fn system_proxy_available() -> bool {
    system_proxy_supported()
}

fn system_proxy_supported() -> bool {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        false
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let matcher = Matcher::from_system();
        ["http://api.iwara.tv:80", "https://api.iwara.tv:443"]
            .iter()
            .any(|target| {
                http::Uri::try_from(*target)
                    .ok()
                    .and_then(|uri| matcher.intercept(&uri))
                    .is_some()
            })
    }
}

#[cfg_attr(feature = "tauri-commands", tauri::command)]
pub fn set_proxy_settings(
    mode: ProxyMode,
    url: String,
    username: Option<String>,
    password: Option<String>,
) -> Result<ProxySettings, String> {
    let normalized = if url.trim().is_empty() {
        String::new()
    } else {
        normalize(&url, mode).ok_or_else(|| {
            "代理地址格式不正确，需要带端口号的 http 或 socks5 地址".to_string()
        })?
    };
    if matches!(mode, ProxyMode::Http | ProxyMode::Socks5) && normalized.is_empty() {
        return Err("HTTP / SOCKS5 代理模式必须填写代理地址".to_string());
    }
    let settings = normalize_for_platform(ProxySettings::with_auth(
        mode,
        normalized,
        username.unwrap_or_default().trim().to_string(),
        password.unwrap_or_default(),
    ));
    let path = app_config_file().ok_or_else(|| "无法定位应用配置目录".to_string())?;
    write_file(&path, &settings)?;
    store(settings.clone());
    Ok(settings)
}

/// 按指定模式试探能否拿到 iwara API 的 HTTP 响应。
/// 只要拿到响应（401/403/429 都算）就说明链路通，407 表示代理要求认证。
#[cfg_attr(feature = "tauri-commands", tauri::command)]
pub async fn test_proxy(
    mode: ProxyMode,
    url: String,
    username: Option<String>,
    password: Option<String>,
) -> ProxyTestResult {
    let settings = ProxySettings::with_auth(
        mode,
        url,
        username.unwrap_or_default().trim().to_string(),
        password.unwrap_or_default(),
    );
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
                    error: Some("代理要求认证，请检查账号密码".to_string()),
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

    #[test]
    fn auth_fields_apply_to_http_and_socks5() {
        let http = ProxySettings::with_auth(
            ProxyMode::Http,
            "http://proxy.example:8080".into(),
            "alice".into(),
            "s3cr3t".into(),
        );
        assert_eq!(
            route_for("api.iwara.tv", 443, true, &http),
            ProxyRoute::HttpProxy {
                host: "proxy.example".into(),
                port: 8080,
                auth: basic_auth_header(Some("alice"), Some("s3cr3t")),
            }
        );
        let socks = ProxySettings::with_auth(
            ProxyMode::Socks5,
            "socks5://proxy.example:1080".into(),
            "bob".into(),
            "pass".into(),
        );
        assert_eq!(
            route_for("api.iwara.tv", 443, true, &socks),
            ProxyRoute::Socks5Proxy {
                host: "proxy.example".into(),
                port: 1080,
                username: Some("bob".into()),
                password: Some("pass".into()),
            }
        );
        // 不填账号密码即为无认证
        let anonymous = ProxySettings::new(ProxyMode::Http, "http://proxy.example:8080".into());
        assert_eq!(
            route_for("api.iwara.tv", 443, true, &anonymous),
            ProxyRoute::HttpProxy {
                host: "proxy.example".into(),
                port: 8080,
                auth: None,
            }
        );
        // 旧配置把凭据直接写进 URL 时仍生效
        let embedded = ProxySettings::new(
            ProxyMode::Http,
            "http://alice:s3cr3t@proxy.example:8080".into(),
        );
        assert_eq!(
            route_for("api.iwara.tv", 443, true, &embedded),
            ProxyRoute::HttpProxy {
                host: "proxy.example".into(),
                port: 8080,
                auth: basic_auth_header(Some("alice"), Some("s3cr3t")),
            }
        );
        // 兼容旧配置文件：缺少 username/password 字段时反序列化为空
        let legacy: ProxySettings =
            serde_json::from_str(r#"{"mode":"http","url":"http://proxy.example:8080"}"#).unwrap();
        assert!(legacy.username.is_empty() && legacy.password.is_empty());
    }

    #[test]
    fn http_proxy_sends_basic_auth() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                if let Ok(n) = stream.read(&mut buf) {
                    let _ = tx.send(String::from_utf8_lossy(&buf[..n]).to_string());
                }
            }
        });
        let settings = ProxySettings::with_auth(
            ProxyMode::Http,
            format!("http://127.0.0.1:{port}"),
            "alice".into(),
            "s3cr3t".into(),
        );
        let client = client_builder_with(&settings)
            .timeout(Duration::from_secs(2))
            .connect_timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let _ = runtime().block_on(async { client.get("https://api.iwara.tv/").send().await });
        let head = rx
            .recv_timeout(Duration::from_secs(3))
            .expect("代理未收到 CONNECT 请求");
        let expected = basic_auth_header(Some("alice"), Some("s3cr3t")).unwrap();
        assert!(head.contains(&expected), "缺少代理认证头: {head}");
    }
    use std::net::TcpListener;
    use std::sync::mpsc;

    /// 本地离线代理：不回真实流量，只把 CONNECT 的目标地址交给测试线程。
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

    #[test]
    fn default_and_normalize_follow_platform_capability() {
        let supported = system_proxy_supported();
        assert_eq!(
            ProxyMode::default(),
            if supported {
                ProxyMode::System
            } else {
                ProxyMode::Direct
            }
        );
        let legacy = ProxySettings::new(ProxyMode::System, String::new());
        assert_eq!(
            normalize_for_platform(legacy).mode,
            if supported {
                ProxyMode::System
            } else {
                ProxyMode::Direct
            }
        );
    }

    #[test]
    fn offline_proxy_parsing_and_routing() {
        assert_eq!(
            normalize("proxy.example:8080", ProxyMode::Http).as_deref(),
            Some("http://proxy.example:8080/")
        );
        assert_eq!(
            normalize("proxy.example:1080", ProxyMode::Socks5).as_deref(),
            Some("socks5://proxy.example:1080")
        );
        assert_eq!(
            normalize("socks5://proxy.example:1080", ProxyMode::Http).as_deref(),
            Some("socks5://proxy.example:1080")
        );
        assert_eq!(normalize("ftp://proxy.example:8080", ProxyMode::Http), None);
        assert_eq!(normalize("proxy.example", ProxyMode::Http), None);

        // 兼容旧版 manual 配置
        let legacy_http: ProxySettings =
            serde_json::from_str(r#"{"mode":"manual","url":"http://proxy.example:8080"}"#).unwrap();
        assert_eq!(legacy_http.mode, ProxyMode::Http);
        let legacy_socks: ProxySettings =
            serde_json::from_str(r#"{"mode":"manual","url":"socks5://proxy.example:1080"}"#).unwrap();
        assert_eq!(legacy_socks.mode, ProxyMode::Socks5);

        let http_settings = ProxySettings::new(ProxyMode::Http, "http://proxy.example:8080".into());
        assert_eq!(
            route_for("api.iwara.tv", 443, true, &http_settings),
            ProxyRoute::HttpProxy {
                host: "proxy.example".into(),
                port: 8080,
                auth: None,
            }
        );
        assert_eq!(
            route_for("127.0.0.1", 6800, false, &http_settings),
            ProxyRoute::Direct
        );
        let socks_settings = ProxySettings::new(ProxyMode::Socks5, "socks5://proxy.example:1080".into());
        assert_eq!(
            route_for("api.iwara.tv", 443, true, &socks_settings),
            ProxyRoute::Socks5Proxy {
                host: "proxy.example".into(),
                port: 1080,
                username: None,
                password: None,
            }
        );
        // 系统模式的路由取决于运行机器的系统/环境代理，这里只校验它会读取代理；
        // 具体端口在下面的环境变量用例里断言。

        let (proxy_url, rx) = spawn_offline_connect_proxy();
        let http = client_builder_with(&ProxySettings::new(ProxyMode::Http, proxy_url))
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        runtime().block_on(async {
            let _ = http.get("https://api.iwara.tv/").send().await;
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).expect("请求没有经过代理"),
            "api.iwara.tv:443"
        );

        let (proxy_url, rx) = spawn_offline_connect_proxy();
        let http = client_builder_with(&ProxySettings::new(ProxyMode::Http, proxy_url))
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        runtime().block_on(async {
            let _ = http.get("http://127.0.0.1:1/").send().await;
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(500)).is_err(),
            "回环地址不应经过代理"
        );

        let _guard = ENV_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (proxy_url, rx) = spawn_offline_connect_proxy();
        let _env = EnvGuard::apply(&[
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
        assert!(matches!(
            route_for("api.iwara.tv", 443, true, &ProxySettings::default()),
            ProxyRoute::HttpProxy { host, .. } if host == "127.0.0.1"
        ));
        drop(_env);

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
        assert_eq!(
            route_for("api.iwara.tv", 443, true, &ProxySettings::new(ProxyMode::Direct, String::new())),
            ProxyRoute::Direct
        );
    }

    #[test]
    fn real_manual_proxy() {
        let Some(proxy) = env_manual_proxy() else {
            eprintln!("跳过：未设置 HIWARA_TEST_MANUAL_PROXY");
            return;
        };
        let settings = if proxy.to_ascii_lowercase().starts_with("socks5") {
            ProxySettings::new(ProxyMode::Socks5, proxy)
        } else {
            ProxySettings::new(ProxyMode::Http, proxy)
        };
        let response = request_target(&real_client(&settings));
        assert_ne!(response.status().as_u16(), 407, "代理要求认证");
    }

    #[test]
    fn real_system_proxy() {
        let response = request_target(&real_client(&ProxySettings::default()));
        assert_ne!(response.status().as_u16(), 407, "系统代理要求认证");
    }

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

    #[test]
    fn real_switch_manual_and_system() {
        let Some(proxy) = env_manual_proxy() else {
            eprintln!("跳过：未设置 HIWARA_TEST_MANUAL_PROXY");
            return;
        };
        let settings = if proxy.to_ascii_lowercase().starts_with("socks5") {
            ProxySettings::new(ProxyMode::Socks5, proxy)
        } else {
            ProxySettings::new(ProxyMode::Http, proxy)
        };
        for round in 1..=2 {
            let manual = request_target(&real_client(&settings));
            assert_ne!(manual.status().as_u16(), 407, "第 {round} 轮代理请求失败");
            let system = request_target(&real_client(&ProxySettings::default()));
            assert_ne!(system.status().as_u16(), 407, "第 {round} 轮 system 请求失败");
        }
    }
}
