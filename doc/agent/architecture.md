# 架构速览

## 分层

- 前端：Vue 3 + Vuetify + Pinia，构建产物 `dist/`。
- `core/`（`hiwara-core`，平台无关 Rust crate）：代理策略 `proxy.rs`、本地网关 `gateway.rs`、HTTP 请求 `network.rs`、下载队列 `download.rs`、事件总线 `events.rs`、非 Tauri 宿主的 invoke 分发 `bridge.rs`。
  - feature `tauri-commands`：给核心函数附加 `#[tauri::command]`；
  - feature `bridge`：兼容版 / HarmonyOS NAPI 的 invoke 命令桥。
- `src-tauri/`：Tauri v2 主宿主，Windows 便携包启动前调用 `use_bundled_webview2()` 读取同级 `webview2/msedgewebview2.exe`（设置 `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER`）。
- `compat/`：旧版 Windows 兼容宿主（`hiwara-compat.exe`）+ Win32 原生窗口启动器 `scripts/compat/launcher.c` + `compat/web/compat-bridge.js`。
- `harmony-native/` + `harmony/`：HarmonyOS NAPI `cdylib` 与 ArkTS/ArkWeb HAP 工程；`scripts/package-harmony.mjs` 同步 `dist`、注入 `tauri-bridge.js` 并用 hvigorw 打包。

## 网络路径

WebView 与服务器的所有请求都经 Rust 层，CDP 验证口径为 `EXTERN=0`：

- 业务 API：`src/core/api/base.ts` → Tauri `invoke`（`get_https_request` / `post_https_request`）→ `core::network` → `core::proxy::client_builder()`。
- 图片 / 媒体：`src/utils/mediaProxy.ts` → 本地网关 `127.0.0.1:<port>/relay?url=<encoded>` → `core::gateway`。
- 兼容版前端通过 `compat-bridge.js` 把 `window.__TAURI_INTERNALS__.invoke` 重写为 `POST /api/compat/invoke`，由 `compat/src/main.rs` 调用 `core::bridge`；事件走 `/api/events`（SSE）。

## 旧版 Windows 兼容版

- `scripts/compat/prepare_compat_exe.py`（Win7/x64/x86）与 `prepare_compat_xp.py`（XP）把 `kernel32/ws2_32/bcrypt/ntdll` 的部分导入重定向到 `bx.dll`。
- `scripts/compat/hiwara_compat.c`（Win7 垫片）与 `hiwara_compat_xp.c`（XP 垫片）中的关键 API 均采用 `TRY_NATIVE_CALL` **系统原生优先**：Vista/Win7/Win10/Win11 直接转发原生实现，XP 才走 C 垫片。
  - 历史故障：无条件使用 C 垫片（`CancelIoEx` 退化为 `CancelIo`、`GetQueuedCompletionStatusEx` 只取单包并清 `Internal`、`WaitOnAddress` / `BCryptGenRandom` / `ProcessPrng` 自实现）会破坏 Tokio IOCP 与 rustls TLS，导致 Win10/11 上登录失败。改动垫片时必须保留原生优先分发。
- `scripts/compat/launcher.c` 负责 Win32 原生窗口、焦点路由与全屏同步；Win10+ 追加 `--js-flags=--jitless`（规避 Supermium 150 V8 JIT `__fastfail` 崩溃），内核启动带 `--no-proxy-server`。
- 便携包的 WebView2 FixedVersionRuntime 由 `scripts/lib/win-portable-deps.mjs` 从微软官方 CAB 下载并解压到 `.deps-cache/`。

## 目录注意事项

- `ohos/` 曾是 DevEco Studio `.idea` 缓存残留，已删除；鸿蒙真正代码在 `harmony/` 与 `harmony-native/`。
- `scripts/legacy/` 存放 8 个无引用旧打包脚本（归档未删除）；`scripts/setup-loong-sysroot.sh` 仍被 `docker/Dockerfile.loong64` 引用，必须保留原位。
