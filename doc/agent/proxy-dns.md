# 代理与 DNS 语义

## 四档模式（`core/src/proxy.rs::ProxyMode`）

| 模式 | 客户端行为 | 网关行为 | DNS 解析 |
| --- | --- | --- | --- |
| `Direct` 无代理 | `no_proxy()`，直连 | `TcpStream::connect((host, port))` | 操作系统解析器（含系统 hosts） |
| `System` 跟随系统 | `Matcher::from_system()` 系统/环境代理 | 同左 | 系统未配代理即直连；配了则由系统代理接管 |
| `Http` | reqwest HTTP 代理（支持 Basic 认证） | HTTP 绝对请求行 / CONNECT 隧道 | 由代理解析目标域名 |
| `Socks5` | reqwest SOCKS5（支持账号密码） | RFC1928 `ATYP=DOMAINNAME` | 由代理解析目标域名 |

**核心原则：应用不注入自定义 hosts 规则。** `core/src/hosts.rs` 与 `apply_hosts()` 已删除：
- 直连时操作系统解析器自动读系统 hosts，应用无需介入；
- 经代理时代理协议规定由代理解析域名，本机 hosts 天然不生效；要让它生效就必须直连。
- 网关的 CONNECT / 绝对形式 HTTP / SOCKS5 握手一律发送原始域名，不得替换为 IP。

## 平台能力与默认模式（勿混淆）

- `system_proxy_available()`（公开 invoke）：表示**平台是否具备「跟随系统代理」功能**。桌面端恒 `true`，Android / iOS 为 `false`。UI 仅据此决定是否显示该选项，与当前系统是否配置了代理无关。
- 默认模式优先级：桌面端第一默认恒为 `System`（跟随系统；系统未配代理时即等同直连），与当前系统是否实际配置了代理无关；不具备系统代理能力的 Android / iOS 以第二默认 `Direct`（无代理）回落。
- `normalize_for_platform()`：移动端把 `System` 归一为 `Direct`；桌面端保留 `System`，不在保存时悄悄改写成 `Direct`。

## 配置目录与数据库

- 真源：通用版 Tauri `app_config_dir()` 与兼容版 `compat/src/main.rs` 均使用 `%APPDATA%/com.qisato.hiwara/proxy.json`，两版设置互通；调试时可用环境变量 `HIWARA_CONFIG_DIR` 覆盖（仅兼容版）。网关启动早期即读取该文件，不依赖前端 SQLite 初始化。
- 数据库镜像：SQLite `database.db` 的 `setup` 表含 `proxy_mode`、`proxy_url`、`proxy_username`、`proxy_password` 四列（旧库由 `migrateTable` 自动补齐）。启动时 `setupStore().syncProxyFromRust()` 以 Rust 生效值校准数据库；代理页每次保存成功后调用 `setup.saveProxySettings()` 同步写入数据库。设置页展示值直接来自 `setupStore`，避免 keep-alive 旧值。

## 设置页行为（`src/views/setup/proxy.vue`、`src/views/setup.vue`）

- `systemAvailable` = `invoke('system_proxy_available')`，桌面端显示四个选项，顺序为「跟随系统 / 无代理 / HTTP / SOCKS5」。
- 选中 `direct` 或 `system`：无需地址与账号密码，**不显示「测试连接」「保存」按钮**，选择即调用 `set_proxy_settings` 保存生效，并清空测试结果。
- 选中 `http` 或 `socks5`：显示地址、用户名、密码输入框与两个按钮（测试连接 / 保存）；保存后 `applySettings` 回填。
- **静默保存**：切换模式或保存成功不弹 Toast，避免原生 Toast 增删子视图触发 WebView 布局重算而干扰 `router.back()`；仅校验/保存失败时提示错误。代理页同时调用 `useAutoStatusBar({ cssVar: '--color-primary-90' })`，并对 `goBack` 做 400ms 防重入；登录页调用 `useAutoStatusBar({ cssVar: '--color-bg-page' })`，保证从绿色顶栏返回后状态栏文字恢复深色。

## 排查要点

- 若「跟随系统」选项消失：先查 `system_proxy_available` 是否被误改为「检测当前系统是否配置代理」，而不是平台能力。
- 若兼容版登录失败而通用版正常：优先对比未垫片化的 `.orig` 与带 `bx.dll` 的 exe 对 `https://api.iwara.tv/videos?limit=1` 的结果，确认是否为垫片拦截 TLS/IOCP；不要先怀疑 hosts。
- CDP 网络分类记录器：`scripts/cdp-network-logger.mjs`（`IPC / LOCAL / RELAY / EXTERN`，预期 `EXTERN=0`）。
