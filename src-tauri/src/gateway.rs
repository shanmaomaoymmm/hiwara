//! Rust 本地转发网关（仅用于「与远程服务器的通信」）。
//!
//! 主 WebView 加载应用自身页面与 IPC，不经过本网关；只有以下服务器流量进入：
//! - 内嵌外站子 WebView 的 proxy_url 指向本网关，由 `proxy::route_for` 按
//!   「无代理 / 系统 / HTTP / SOCKS5」决定直连或经代理转发，HTTPS 用 CONNECT
//!   隧道透传，不需要 MITM 证书；
//! - 媒体元素请求 `/relay?url=<encoded>`，由 Rust 用 reqwest 转发并透传 Range
//!   请求头，移动端（不支持 WebView proxy_url）同样走这条路径。
//!
//! 本机 / 回环目标一律拒绝，避免自环或误代理本地服务。

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, Shutdown, TcpListener, TcpStream};
use std::sync::OnceLock;
use std::time::Duration;

use tauri::Url;

use crate::proxy::{self, ProxyRoute};

static GATEWAY_URL: OnceLock<String> = OnceLock::new();
const MAX_HEAD_BYTES: usize = 64 * 1024;

/// 网关地址，供创建子 WebView 与前端媒体地址使用。
pub fn url() -> Option<&'static str> {
    GATEWAY_URL.get().map(String::as_str)
}

/// 在启动阶段绑定随机回环端口并后台 accept；必须早于 Tauri 构建窗口配置调用。
pub fn start() -> Result<String, String> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|error| format!("启动本地转发网关失败: {error}"))?;
    let addr = listener.local_addr().map_err(|error| error.to_string())?;
    let gateway_url = format!("http://{addr}");
    let _ = GATEWAY_URL.set(gateway_url.clone());

    std::thread::Builder::new()
        .name("hiwara-gateway".into())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        let _ = std::thread::Builder::new()
                            .name("hiwara-gateway-conn".into())
                            .spawn(move || handle(stream));
                    }
                    Err(_) => break,
                }
            }
        })
        .map_err(|error| error.to_string())?;

    Ok(gateway_url)
}

/// 将原始媒体 URL 包装成经 Rust 转发的本地地址。
pub fn media_url(original: &str) -> String {
    match url() {
        Some(base) => format!("{base}/relay?url={}", percent_encode(original)),
        None => original.to_string(),
    }
}

fn percent_encode(raw: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(raw.len());
    for &byte in raw.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

fn handle(mut client: TcpStream) {
    let _ = client.set_nodelay(true);
    let _ = client.set_read_timeout(Some(Duration::from_secs(30)));

    let (head, rest) = match read_head(&mut client) {
        Ok(value) => value,
        Err(_) => return,
    };
    let head_text = String::from_utf8_lossy(&head).to_string();
    let mut lines = head_text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let headers: Vec<String> = lines
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    let _ = client.set_read_timeout(None);

    if method.eq_ignore_ascii_case("CONNECT") {
        let Some((host, port)) = parse_host_port(target, 443) else {
            return;
        };
        if proxy::is_local_target(&host) {
            let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
            return;
        }
        eprintln!("[gateway] CONNECT {host}:{port}");
        let route = proxy::route_for(&host, port, true, &proxy::current());
        let upstream = match connect_upstream(&route, &host, port) {
            Ok(stream) => stream,
            Err(error) => {
                eprintln!("[gateway] CONNECT {host}:{port} 失败: {error}");
                let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
                return;
            }
        };
        if client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .is_err()
        {
            return;
        }
        relay(client, upstream);
        return;
    }

    if method.is_empty() || target.is_empty() {
        return;
    }

    // 媒体转发端点：WebView 只连本地，由 Rust 按当前代理策略转发。
    if target.starts_with("/relay?") || target.starts_with("/relay ") {
        serve_relay(&mut client, target, &headers, &rest);
        return;
    }

    let Some((host, port, origin_form)) = parse_http_target(target, &headers) else {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    if proxy::is_local_target(&host) {
        let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    eprintln!("[gateway] HTTP {method} http://{host}:{port}{origin_form}");
    let route = proxy::route_for(&host, port, false, &proxy::current());
    let mut upstream = match connect_http_upstream(&route, &host, port) {
        Ok(stream) => stream,
        Err(error) => {
            eprintln!("[gateway] HTTP {host}:{port} 失败: {error}");
            let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
            return;
        }
    };
    let forward = build_http_head(method, &origin_form, &headers, &host, port, &route);
    if upstream.write_all(forward.as_bytes()).is_err() {
        return;
    }
    if !rest.is_empty() && upstream.write_all(&rest).is_err() {
        return;
    }
    relay(client, upstream);
}

fn read_head(stream: &mut TcpStream) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let mut buf = Vec::with_capacity(2048);
    let mut byte = [0u8; 1];
    loop {
        if buf.len() > MAX_HEAD_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "请求头过大"));
        }
        stream.read_exact(&mut byte)?;
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            return Ok((buf.clone(), Vec::new()));
        }
    }
}

fn parse_host_port(input: &str, default_port: u16) -> Option<(String, u16)> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    if let Some(rest) = input.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        let port = tail
            .strip_prefix(':')
            .and_then(|value| value.parse().ok())
            .unwrap_or(default_port);
        return Some((host.to_string(), port));
    }
    if let Some((host, port_str)) = input.rsplit_once(':') {
        if let Ok(port) = port_str.parse::<u16>() {
            return Some((host.to_string(), port));
        }
    }
    Some((input.to_string(), default_port))
}

fn format_host_port(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn parse_http_target(target: &str, headers: &[String]) -> Option<(String, u16, String)> {
    for scheme in ["http://", "https://"] {
        if let Some(rest) = target.strip_prefix(scheme) {
            let (authority, path) = match rest.find('/') {
                Some(pos) => (&rest[..pos], &rest[pos..]),
                None => (rest, "/"),
            };
            let (host, port) = parse_host_port(authority, if scheme.starts_with("https") { 443 } else { 80 })?;
            return Some((host, port, path.to_string()));
        }
    }
    let host_header = headers.iter().find_map(|header| {
        let (name, value) = header.split_once(':')?;
        if name.eq_ignore_ascii_case("host") {
            Some(value.trim().to_string())
        } else {
            None
        }
    })?;
    let (host, port) = parse_host_port(&host_header, 80)?;
    Some((host, port, target.to_string()))
}

fn build_http_head(
    method: &str,
    origin_form: &str,
    headers: &[String],
    host: &str,
    port: u16,
    route: &ProxyRoute,
) -> String {
    // 直连 HTTP 代理时用绝对形式请求行（不先 CONNECT）；
    // SOCKS5 与直连使用 origin-form。
    let use_absolute = matches!(route, ProxyRoute::HttpProxy { .. });
    let request_target = if use_absolute {
        let authority = if port == 80 {
            if host.contains(':') && !host.starts_with('[') {
                format!("[{host}]")
            } else {
                host.to_string()
            }
        } else {
            format_host_port(host, port)
        };
        format!("http://{authority}{origin_form}")
    } else {
        origin_form.to_string()
    };
    let mut out = format!("{method} {request_target} HTTP/1.1\r\n");
    let mut has_host = false;
    for header in headers {
        let lower = header.to_ascii_lowercase();
        if lower.starts_with("connection:")
            || lower.starts_with("proxy-connection:")
            || lower.starts_with("keep-alive:")
            || lower.starts_with("proxy-authorization:")
            || lower.starts_with("upgrade-insecure-requests:")
        {
            continue;
        }
        if lower.starts_with("host:") {
            has_host = true;
        }
        out.push_str(header);
        out.push_str("\r\n");
    }
    if !has_host {
        out.push_str(&format!("Host: {}\r\n", format_host_port(host, port)));
    }
    out.push_str("Connection: close\r\n");
    if let ProxyRoute::HttpProxy {
        auth: Some(auth), ..
    } = route
    {
        out.push_str(&format!("Proxy-Authorization: {auth}\r\n"));
    }
    out.push_str("\r\n");
    out
}

/// 明文 HTTP 请求的上游连接：走 HTTP 代理时直接连代理并发送绝对形式请求，
/// 不能再发 CONNECT（CONNECT 隧道内只允许 origin-form，否则上游会解析失败）。
fn connect_http_upstream(route: &ProxyRoute, host: &str, port: u16) -> io::Result<TcpStream> {
    match route {
        ProxyRoute::HttpProxy {
            host: proxy_host,
            port: proxy_port,
            ..
        } => {
            let stream = TcpStream::connect((proxy_host.as_str(), *proxy_port))?;
            let _ = stream.set_nodelay(true);
            Ok(stream)
        }
        _ => connect_upstream(route, host, port),
    }
}

fn connect_upstream(route: &ProxyRoute, host: &str, port: u16) -> io::Result<TcpStream> {
    match route {
        ProxyRoute::Direct => TcpStream::connect((host, port)),
        ProxyRoute::HttpProxy {
            host: proxy_host,
            port: proxy_port,
            auth,
        } => {
            let mut upstream = TcpStream::connect((proxy_host.as_str(), *proxy_port))?;
            let _ = upstream.set_nodelay(true);
            let authority = format_host_port(host, port);
            let mut request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
            if let Some(auth) = auth {
                request.push_str(&format!("Proxy-Authorization: {auth}\r\n"));
            }
            request.push_str("\r\n");
            upstream.write_all(request.as_bytes())?;
            let response = read_head(&mut upstream)?;
            let status = String::from_utf8_lossy(&response.0);
            let line = status.lines().next().unwrap_or("");
            if !line.contains(" 200") {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("HTTP 代理拒绝 CONNECT: {}", line.trim()),
                ));
            }
            Ok(upstream)
        }
        ProxyRoute::Socks5Proxy {
            host: proxy_host,
            port: proxy_port,
            username,
            password,
        } => {
            let mut upstream = TcpStream::connect((proxy_host.as_str(), *proxy_port))?;
            let _ = upstream.set_nodelay(true);
            socks5_handshake(
                &mut upstream,
                host,
                port,
                username.as_deref(),
                password.as_deref(),
            )?;
            Ok(upstream)
        }
    }
}

fn socks5_handshake(
    stream: &mut TcpStream,
    host: &str,
    port: u16,
    username: Option<&str>,
    password: Option<&str>,
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    let has_auth = username.is_some() && password.is_some();
    let greeting: Vec<u8> = if has_auth {
        vec![0x05, 0x02, 0x00, 0x02]
    } else {
        vec![0x05, 0x01, 0x00]
    };
    stream.write_all(&greeting)?;
    let mut answer = [0u8; 2];
    stream.read_exact(&mut answer)?;
    if answer[0] != 0x05 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "非 SOCKS5 代理"));
    }
    match answer[1] {
        0x00 => {}
        0x02 if has_auth => {
            let user = username.unwrap_or("");
            let pass = password.unwrap_or("");
            let mut auth = vec![0x01, user.len() as u8];
            auth.extend_from_slice(user.as_bytes());
            auth.push(pass.len() as u8);
            auth.extend_from_slice(pass.as_bytes());
            stream.write_all(&auth)?;
            let mut status = [0u8; 2];
            stream.read_exact(&mut status)?;
            if status[1] != 0x00 {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "SOCKS5 认证失败"));
            }
        }
        0xff => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "SOCKS5 代理不支持任何认证方式",
            ))
        }
        other => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("SOCKS5 认证方式不受支持: {other}"),
            ))
        }
    }

    let mut request = vec![0x05, 0x01, 0x00];
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        request.push(0x01);
        request.extend_from_slice(&ip.octets());
    } else if let Ok(ip) = host.parse::<Ipv6Addr>() {
        request.push(0x04);
        request.extend_from_slice(&ip.octets());
    } else {
        let bytes = host.as_bytes();
        if bytes.len() > 255 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "域名过长"));
        }
        request.push(0x03);
        request.push(bytes.len() as u8);
        request.extend_from_slice(bytes);
    }
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request)?;

    let mut header = [0u8; 4];
    stream.read_exact(&mut header)?;
    if header[0] != 0x05 || header[1] != 0x00 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("SOCKS5 连接失败，回复码 {}", header[1]),
        ));
    }
    match header[3] {
        0x01 => {
            let mut addr = [0u8; 4];
            stream.read_exact(&mut addr)?;
        }
        0x04 => {
            let mut addr = [0u8; 16];
            stream.read_exact(&mut addr)?;
        }
        0x03 => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len)?;
            let mut addr = vec![0u8; len[0] as usize];
            stream.read_exact(&mut addr)?;
        }
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("SOCKS5 返回未知地址类型: {other}"),
            ))
        }
    }
    let mut bound_port = [0u8; 2];
    stream.read_exact(&mut bound_port)?;
    stream.set_read_timeout(None)?;
    Ok(())
}

/// 构造转发请求头：透传 Range/UA 等，并按 i.iwara.tv 防盗链规则补齐 Referer/X-Site。
fn relay_request_headers(headers: &[String], original_url: &Url) -> Vec<(&'static str, String)> {
    const DEFAULT_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
    let mut out: Vec<(&'static str, String)> = vec![("Accept", "*/*".into())];
    let mut referer: Option<String> = None;
    let mut origin: Option<String> = None;
    let mut user_agent: Option<String> = None;
    for header in headers {
        let Some((name, value)) = header.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "range" => out.push(("Range", value.to_string())),
            "if-range" => out.push(("If-Range", value.to_string())),
            "accept-language" => out.push(("Accept-Language", value.to_string())),
            "user-agent" => user_agent = Some(value.to_string()),
            "referer" => referer = Some(value.to_string()),
            "origin" => origin = Some(value.to_string()),
            _ => {}
        }
    }
    out.push(("User-Agent", user_agent.unwrap_or_else(|| DEFAULT_UA.into())));

    let host = original_url.host_str().unwrap_or("");
    let host_of = |value: &str| {
        Url::parse(value)
            .ok()
            .and_then(|url| url.host_str().map(str::to_string))
    };
    let is_iwara_host = |host: &str| {
        host == "iwara.tv"
            || host.ends_with(".iwara.tv")
            || host == "iwara.ai"
            || host.ends_with(".iwara.ai")
    };
    if host.contains("iwara.tv") || host.contains("iwara.ai") {
        let is_ai = referer
            .as_deref()
            .or(origin.as_deref())
            .is_some_and(|value| value.contains("iwara.ai"))
            || host.contains("iwara.ai");
        let (site_referer, site) = if is_ai {
            ("https://www.iwara.ai/", "www.iwara.ai")
        } else {
            ("https://www.iwara.tv/", "www.iwara.tv")
        };
        // 本地 devUrl / tauri:// 页面的 Referer 不能透传给 iwara，否则防盗链会返回 403
        let trusted_referer = referer.filter(|value| host_of(value).is_some_and(|h| is_iwara_host(&h)));
        out.push((
            "Referer",
            trusted_referer.unwrap_or_else(|| site_referer.into()),
        ));
        out.push(("X-Site", site.into()));
    } else if let Some(referer) = referer {
        if host_of(&referer)
            .is_some_and(|value| !proxy::is_local_target(&value) && !is_iwara_host(&value))
        {
            out.push(("Referer", referer));
        }
    }
    out
}

/// 媒体转发：`GET /relay?url=<encoded>`，透传 Range 与关键响应头。
fn serve_relay(client: &mut TcpStream, target: &str, headers: &[String], rest: &[u8]) {
    let parsed = match Url::parse(&format!("http://127.0.0.1{target}")) {
        Ok(url) => url,
        Err(_) => return,
    };
    let Some(original) = parsed.query_pairs().find(|(k, _)| k == "url").map(|(_, v)| v.into_owned()) else {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    let Ok(original_url) = Url::parse(&original) else {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    if !matches!(original_url.scheme(), "http" | "https")
        || original_url
            .host_str()
            .is_none_or(proxy::is_local_target)
    {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    let forward_headers = relay_request_headers(headers, &original_url);

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(_) => return,
    };
    let result = runtime.block_on(async {
        // 不设总超时：视频流是长连接，30s 总超时会截断播放；只限制建立连接的时间。
        let mut request = proxy::client_builder()
            .connect_timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?
            .get(original_url);
        for (name, value) in forward_headers {
            request = request.header(name, value);
        }
        request.send().await.map_err(|e| e.to_string())
    });

    let mut response = match result {
        Ok(response) => response,
        Err(error) => {
            eprintln!("[gateway] 媒体转发失败: {error}");
            let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
            return;
        }
    };

    let status = response.status();
    let mut head = format!("HTTP/1.1 {} {}\r\n", status.as_u16(), status.canonical_reason().unwrap_or("OK"));
    for name in [
        "content-type",
        "content-length",
        "content-range",
        "accept-ranges",
        "etag",
        "last-modified",
        "cache-control",
    ] {
        if let Some(value) = response.headers().get(name).and_then(|v| v.to_str().ok()) {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    head.push_str("Connection: close\r\n\r\n");
    if client.write_all(head.as_bytes()).is_err() {
        return;
    }
    // 若请求体还有剩余字节（本端点只处理 GET），忽略即可。
    let _ = rest.len();

    runtime.block_on(async {
        while let Some(chunk) = response.chunk().await.transpose() {
            match chunk {
                Ok(bytes) => {
                    if client.write_all(&bytes).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
    let _ = client.flush();
}

fn relay(mut client: TcpStream, mut upstream: TcpStream) {
    let _ = client.set_read_timeout(None);
    let _ = upstream.set_read_timeout(None);
    let (mut c2u_r, mut c2u_w) = match (client.try_clone(), upstream.try_clone()) {
        (Ok(r), Ok(w)) => (r, w),
        _ => return,
    };
    let task = std::thread::spawn(move || {
        let _ = io::copy(&mut c2u_r, &mut c2u_w);
        let _ = c2u_w.shutdown(Shutdown::Write);
    });
    let _ = io::copy(&mut upstream, &mut client);
    let _ = client.shutdown(Shutdown::Write);
    let _ = task.join();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_host_port_and_target() {
        assert_eq!(parse_host_port("api.iwara.tv:443", 80), Some(("api.iwara.tv".into(), 443)));
        assert_eq!(parse_host_port("[::1]:6800", 80), Some(("::1".into(), 6800)));
        assert_eq!(parse_host_port("api.iwara.tv", 443), Some(("api.iwara.tv".into(), 443)));
        assert_eq!(
            parse_http_target("http://api.iwara.tv/videos?limit=1", &[]),
            Some(("api.iwara.tv".into(), 80, "/videos?limit=1".into()))
        );
        assert_eq!(
            parse_http_target("/videos?limit=1", &["Host: api.iwara.tv".into()]),
            Some(("api.iwara.tv".into(), 80, "/videos?limit=1".into()))
        );
    }

    #[test]
    fn media_url_wraps_original() {
        let encoded = percent_encode("https://filesq.iwara.tv/a?x=1&y=2");
        assert_eq!(encoded, "https%3A%2F%2Ffilesq.iwara.tv%2Fa%3Fx%3D1%26y%3D2");
    }

    #[test]
    fn direct_http_forward() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
            );
        });
        let mut upstream = connect_upstream(&ProxyRoute::Direct, "127.0.0.1", port).unwrap();
        upstream
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        upstream.read_to_string(&mut response).unwrap();
        assert!(response.contains("200 OK"), "{response}");
        assert!(response.ends_with("hello"), "{response}");
    }

    #[test]
    fn http_proxy_connect() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (head, _) = read_head(&mut stream).unwrap();
            let _ = tx.send(String::from_utf8_lossy(&head).to_string());
            let _ = stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\nZ");
        });
        let route = ProxyRoute::HttpProxy {
            host: "127.0.0.1".into(),
            port,
            auth: Some("Basic dXNlcjpwYXNz".into()),
        };
        let mut upstream = connect_upstream(&route, "api.iwara.tv", 443).unwrap();
        let request = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(request.starts_with("CONNECT api.iwara.tv:443 HTTP/1.1"), "{request}");
        assert!(request.contains("Proxy-Authorization: Basic dXNlcjpwYXNz"), "{request}");
        let mut byte = [0u8; 1];
        upstream.read_exact(&mut byte).unwrap();
        assert_eq!(byte[0], b'Z');
    }

    #[test]
    fn http_proxy_uses_absolute_form_without_connect() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (head, _) = read_head(&mut stream).unwrap();
            let _ = tx.send(String::from_utf8_lossy(&head).to_string());
            let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n");
        });
        let route = ProxyRoute::HttpProxy {
            host: "127.0.0.1".into(),
            port,
            auth: Some("Basic dXNlcjpwYXNz".into()),
        };
        let mut upstream = connect_http_upstream(&route, "api.iwara.tv", 80).unwrap();
        let head = build_http_head(
            "GET",
            "/videos?limit=1",
            &["Host: api.iwara.tv".into(), "Connection: keep-alive".into()],
            "api.iwara.tv",
            80,
            &route,
        );
        upstream.write_all(head.as_bytes()).unwrap();
        let received = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(received.starts_with("GET http://api.iwara.tv/videos?limit=1 HTTP/1.1"), "{received}");
        assert!(received.contains("Proxy-Authorization: Basic dXNlcjpwYXNz"), "{received}");
        assert!(!received.to_ascii_lowercase().contains("connection: keep-alive"), "{received}");
    }

    #[test]
    fn relay_headers_add_iwara_referer_and_keep_range() {
        let url = Url::parse("https://i.iwara.tv/image/thumbnail/abc/abc.jpg").unwrap();
        let headers = vec![
            "Range: bytes=0-1023".into(),
            "Referer: http://127.0.0.1:1420/".into(),
            "User-Agent: TestAgent/1.0".into(),
            "Cookie: secret=1".into(),
        ];
        let out = relay_request_headers(&headers, &url);
        assert!(out.contains(&("Range", "bytes=0-1023".into())));
        assert!(out.contains(&("Referer", "https://www.iwara.tv/".into())));
        assert!(out.contains(&("X-Site", "www.iwara.tv".into())));
        assert!(out.contains(&("User-Agent", "TestAgent/1.0".into())));
        assert!(!out.iter().any(|(name, _)| name.eq_ignore_ascii_case("cookie")));
    }

    #[test]
    fn socks5_connect_handshake() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut greeting = [0u8; 4];
            stream.read_exact(&mut greeting).unwrap();
            assert_eq!(&greeting[..3], &[0x05, 0x02, 0x00]);
            stream.write_all(&[0x05, 0x02]).unwrap();
            let mut auth = [0u8; 2];
            stream.read_exact(&mut auth).unwrap();
            assert_eq!(auth[0], 0x01);
            let mut user = vec![0u8; auth[1] as usize];
            stream.read_exact(&mut user).unwrap();
            let mut pass_len = [0u8; 1];
            stream.read_exact(&mut pass_len).unwrap();
            let mut pass = vec![0u8; pass_len[0] as usize];
            stream.read_exact(&mut pass).unwrap();
            let _ = tx.send((String::from_utf8(user).unwrap(), String::from_utf8(pass).unwrap()));
            stream.write_all(&[0x01, 0x00]).unwrap();

            let mut header = [0u8; 4];
            stream.read_exact(&mut header).unwrap();
            assert_eq!(&header, &[0x05, 0x01, 0x00, 0x03]);
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).unwrap();
            let mut host = vec![0u8; len[0] as usize];
            stream.read_exact(&mut host).unwrap();
            let mut port_bytes = [0u8; 2];
            stream.read_exact(&mut port_bytes).unwrap();
            let _ = tx.send((String::from_utf8(host).unwrap(), format!("{}", u16::from_be_bytes(port_bytes))));
            stream.write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0]).unwrap();
            let _ = stream.write_all(b"Z");
        });
        let mut upstream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        super::socks5_handshake(&mut upstream, "api.iwara.tv", 443, Some("u"), Some("p")).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), ("u".into(), "p".into()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), ("api.iwara.tv".into(), "443".into()));
        let mut byte = [0u8; 1];
        upstream.read_exact(&mut byte).unwrap();
        assert_eq!(byte[0], b'Z');
    }
}
