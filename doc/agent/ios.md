# iOS 无 macOS/Xcode 构建与 vphone 验证

## 目标与约束

- 用户要求：完善项目代码与插件，运行到 iOS；本机已启用 vphone；参考 macOS 打包方式；**不使用 macOS 和 Xcode 编译 IPA，IPA 不需要签名和加密**。
- 产物：`release/hiwara_{version}_ios_arm64_unsigned.ipa`，未签名、未加密，arm64 iPhoneOS，最低 iOS 15.0。
- 宿主能力：Windows 经 WSL、Linux 原生均可构建；无需 macOS、Xcode、Apple ID、CocoaPods。

## 代码层改动（已落地）

| 文件 | 改动 |
| --- | --- |
| `tauri-plugin-mwebview/ios/Package.swift` | 改为 Tauri v2 官方 `ios-spm` 形式，依赖 `../.tauri/tauri-api` |
| `tauri-plugin-mwebview/ios/Sources/MWebviewPlugin.swift` | 改用 `SwiftRs / Tauri / UIKit / WebKit` 与 `Invoke.resolve`；补 `@_cdecl("init_plugin_mwebview")` |
| `tauri-plugin-device/ios/Sources/DevicePlugin.swift` | 补齐 Rust `run_mobile_plugin` 声明的全部 21 个命令对应 Swift 方法 |
| `tauri-plugin-device/ios/Sources/DevicePlugin/NavbarStyleHandler.swift` | 状态栏 overlay tag 与样式/颜色方法 |
| `tauri-plugin-device/ios/Sources/DevicePlugin/ToastHandler.swift` | 替换 iOS 15 废弃的 `UIApplication.shared.windows` |
| `tauri-plugin-device/ios/Sources/DevicePlugin/DeviceInfoHandler.swift` | 用 `-1` 未知电量与 `UIDevice.BatteryState` 数值判断，避免缺少 Swift 枚举别名 |
| `src-tauri/Info.ios.plist` | iOS Info.plist 配置（见下一行）；`bundle.ios` 不属于 Tauri 2.10.1 合法 schema，未写入 `tauri.conf.json`，iOS 最低版本 15.0 由 `scripts/ios/build.sh` 传给 clang/lld |
| `src-tauri/Info.ios.plist` | `NSAllowsLocalNetworking = true`，允许 WKWebView 访问 Rust 本地网关 `127.0.0.1:<port>`；`UIViewControllerBasedStatusBarAppearance = true` |
| `index.html` | viewport 补 `viewport-fit=cover`，使 `env(safe-area-inset-top/bottom)` 生效，前端顶栏绿色延伸进状态栏（与 Android 一致） |
| `tauri-plugin-device/ios/Sources/DevicePlugin/NavbarStyleHandler.swift` | 替换 `UIViewController.preferredStatusBarStyle` / `prefersStatusBarHidden`，让 `useAutoStatusBar` 下发的 `setStatusBarTextStyle('light'/'dark')` 与沉浸模式在 iOS 生效 |

Rust 侧 `core/src/proxy.rs` 的 `system_proxy_available()` 在 `android`/`ios` 返回 `false`：iOS 设置页只显示「无代理 / HTTP / SOCKS5」，无代理时隐藏地址与测试/保存按钮。已在 vphone 截屏确认。

## 工具链路线

macOS 交叉镜像（`/opt/MacOSX11.3.sdk` + `cargo zigbuild`）不能用于 iOS：缺少 clang 与 iPhoneOS SDK，且 iOS 需要 Swift 壳与插件编译。因此采用开源工具链：

- **Swift 5.8.1 Linux**（`download.swift.org`，Debian/Ubuntu 包；匹配社区 SDK 的 `swiftinterface` 版本）
- **iPhoneOS16.5.sdk**（`theos/sdks` release `master-146e41f`；如果 GitHub 不可达可用 `gh-proxy.com`）
- **SwiftRs `lib.swift`**（`Brendonovich/swift-rs` main，与 `swift-rs 1.0.7` 匹配）
- **Rust `aarch64-apple-ios`** staticlib，通过 `CC_aarch64_apple_ios` / `AR_...` / `xcrun` / `libtool` shim 让 cc-rs 找到 clang 与 SDK

所有内容缓存于 `$HOME/.local/opt/ios`，由 `scripts/ios/bootstrap.sh` 幂等准备。

### 为什么需要 `patch_sdk.py`

`theos/sdks` 面向 Objective-C，缺少 Apple Xcode SDK 中 `OS_dispatch_*` 类/协议的 `swift_name` 属性，导致 Linux `swiftc` 导入 `Dispatch` Clang 模块失败（找不到 `DispatchQueue`、`DispatchSourceProtocol` 等）。`scripts/ios/patch_sdk.py` 在本地 SDK 副本上（保留 `.orig`，可重复执行）：

1. 扫描 SDK 头文件所有 `*_DECL*` 名称，生成 `OS_SWIFT_NAME_MAP` / `OS_SWIFT_PROTOCOL_MAP` 宏表，含 `DispatchIO` / `DispatchSourceUserDataAdd` / `__SecTrust` 等特例；
2. 在 `OS_OBJECT_DECL_BASE` / `OS_OBJECT_DECL_PROTOCOL` 上附加 `__attribute__((swift_name(...)))`；
3. 补 `__dispatch_autorelease_frequency_t`、`__dispatch_source_type_t`、`OSLogType`、`OSSignpostType` 别名；
4. 为 `OS_dispatch_group` 补 `enter`/`leave` ObjC 方法桥接；
5. 将 Swift 工具链的 clang 内置头复制到 SDK `usr/include`。

Tauri iOS API 的 `Logger.swift` 使用 `os.log`，在社区 SDK 下不可用；`scripts/ios/build.sh` 在临时副本中替换为 `NSLog`（仅作用于构建产物，不改第三方源码）。

## 构建管线（`scripts/ios/build.sh`）

1. Rust：`cargo rustc --release --target aarch64-apple-ios -p hiwara --lib --crate-type staticlib --features tauri/custom-protocol` → `libhiwara_lib.a`（已内嵌 `dist/` 前端资源）
2. Swift 静态库（按依赖顺序）：`SwiftRs` → `Tauri` → `DevicePlugin` / `MWebviewPlugin` / `DialogPlugin` / `NotificationPlugin` / `OpenerPlugin`。官方 `tauri-plugin-sql` 与 `tauri-plugin-process` 在 iOS 无 Swift 源码；Rust 静态库导出 `init_plugin_{device,dialog,mwebview,notification,opener}` 共 5 个入口，一一对应。
3. `main.mm` 仅调用 `start_app()`；空桩 `__swift_FORCE_LOAD_$_swiftCompatibility56` 满足 Swift 5.8 兼容库 force-load 引用。
4. `ld64.lld -arch arm64 -platform_version ios 15.0 16.4` 链接，校验 Mach-O `LC_BUILD_VERSION platform=2 (iOS), minos=15.0`。
5. 从 `src-tauri/icons/ios/AppIcon-*.png` 复制 15 个标准尺寸图标到 `Payload/<App>.app`，在 `Info.plist` 中声明 `CFBundleIcons` / `CFBundleIcons~ipad`（无 Xcode 不生成 `Assets.car`，由系统按 PNG 实际尺寸匹配；不含仅 iPad 重复变体 `@2x-1.png`）；合并 `src-tauri/Info.ios.plist` 后以 Python `zipfile` 保留 `0755` 权限打包 IPA。

入口：
- Windows：`npm run package:ios` → `scripts/ios/build.ps1` → WSL `build.sh`；加 `-Install` 或 `npm run ios:install` 安装到 vphone。
- Linux/WSL：`bash scripts/ios/bootstrap.sh && bash scripts/ios/build.sh`；`--skip-rust` 复用 Rust 静态库，`--skip-bootstrap` 跳过环境准备。

## vphone 验证结果

`vphone-ctl.ps1 -Install <ipa> -Launch com.qisato.hiwara` 直接安装成功（未签名、未加密），`frontmost_verified: true`，`pid` 持续存活。屏幕截图确认：

- 登录页中文与绿色主题正常渲染，WebView 加载内嵌前端正常；
- 点击「代理设置」可进入设置页，仅显示「无代理 / HTTP 代理 / SOCKS5 代理」，无代理时无多余按钮，说明 Vue ↔ Rust IPC 与插件栈正常；
- 主屏幕 Hiwara 图标为项目绿色 AppIcon，非系统默认图标（已核对 IPA 内 15 个 `AppIcon-*.png` 与 plist 声明）；
- 状态栏配色与 Android 对齐：登录页白底为黑色状态栏文字，语言页绿色顶栏延伸至状态栏且文字为白色。

注意：vphone 空闲会自动锁屏导致截屏纯黑，此时先用 `-Unlock` 再 `-Rpc apps.launch -Params '{\"bundle_id\":\"com.qisato.hiwara\"}'`。

## 已知边界

- 产物未签名，仅适用于越狱 iOS / vphone；无法直接安装到未越狱真机（需要 Apple 开发者签名）。
- 使用社区 iPhoneOS16.5 SDK 与 Swift 5.8.1，不调用 iOS 17+ 新 API；`minimumSystemVersion` 为 15.0。
- 图标直接以 `AppIcon-*.png` + `CFBundleIcons` 声明（非 `Assets.xcassets` / `Assets.car`），安装与桌面/设置图标正常；如需上架 App Store 仍需 `Assets.xcassets` 与签名。
- `src-tauri/icons/ios/AppIcon-*.png` 由 `scripts/ios/gen-icons.py` 从原始矢量稿 `edit/logo-_2.0.svg` 渲染，不裁切成品位图：等比外扩 `viewBox` 并同步扩展背景/裁剪矩形（默认 `scale=0.8`，菱形宽度约 57%，四周留舒适边距），保留全部原始路径、渐变与阴影；用本机 Chrome/Edge headless 渲染 1024×1024 不透明 RGB 母版后重采样出全套尺寸，圆角由 iOS 系统自行裁切。`public/logo-square_2.0.svg` 为小主体版（约 43%），`edit/logo-_2.0.svg` 为大主体版（约 71%），取值居中。
