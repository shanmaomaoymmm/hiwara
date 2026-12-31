# Hiwara

![GitHub](https://img.shields.io/github/license/shanmaomaoymmm/hiwara)
![GitHub release (latest by date including pre-releases)](https://img.shields.io/github/v/release/shanmaomaoymmm/hiwara?include_prereleases)
![GitHub issues](https://img.shields.io/github/issues/shanmaomaoymmm/hiwara)
![GitHub repo size](https://img.shields.io/github/repo-size/shanmaomaoymmm/hiwara)
![GitHub Repo stars](https://img.shields.io/github/stars/shanmaomaoymmm/hiwara?style=social)

🕹️ 基于 Tauri v2 的跨平台Iwara客户端 | Iwara for Tauri v2

此应用兼容最新版Iwara网站，桌面端支持Windows、MacOS、Linux，移动端支持Android和iOS，使用Tauri、Vue和Typescript编写。后期计划支持鸿蒙系统。  
This app is compatible with the latest Iwara website. It supports Windows, macOS, and Linux on desktop, and Android and iOS on mobile. Built with Tauri, Vue, and TypeScript. Plans to support HarmonyOS in the future.

<img src="./app-icon.png" width="200px">

## 📱 支持平台 | Supported Platforms

* Windows
* MacOS
* Linux
* Android
* iOS

## 🛠️ 环境搭建 | Development environment setup

### Rust 环境搭建 | Rust Environment Setup

访问以下链接查看如何搭建Rust环境。  
You can refer to the following links to set up the Rust environment.

<https://rust-lang.org/>

### Nodejs 环境搭建 | Nodejs Environment Setup

访问以下链接查看如何搭建Nodejs环境。  
You can refer to the following links to set up the Nodejs environment.

<https://nodejs.org>


### Tauri 环境搭建 | Tauri Environment Setup

访问以下链接查看如何搭建Tauri环境。  
Visit the following links to set up the Tauri environment.

<https://tauri.app/zh-cn/start/prerequisites/>

### Android 环境搭建 | Android Environment Setup

安装Android Studio并安装以下SDK工具  
Install Android Studio and install the following SDK tools

* Android SDK Platform
* Android SDK Platform-Tools
* NDK (Side by side)
* Android SDK Build-Tools
* Android SDK Command-line Tools

设置 `JAVA_HOME` 环境变量  
Set the `JAVA_HOME` environment variable

```bash
# Linux
export JAVA_HOME=/opt/android-studio/jbr

# MacOS
export JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home"

# Windows
[System.Environment]::SetEnvironmentVariable("JAVA_HOME", "C:\Program Files\Android\Android Studio\jbr", "User")
```

配置 `ANDROID_HOME` 和 `NDK_HOME` 环境变量  
Set `ANDROID_HOME` and `NDK_HOME` environment variables

```bash
#Linux
export ANDROID_HOME="$HOME/Android/Sdk"
export NDK_HOME="$ANDROID_HOME/ndk/$(ls -1 $ANDROID_HOME/ndk)"

#MacOS
export ANDROID_HOME="$HOME/Library/Android/sdk"
export NDK_HOME="$ANDROID_HOME/ndk/$(ls -1 $ANDROID_HOME/ndk)"

#Windows
[System.Environment]::SetEnvironmentVariable("ANDROID_HOME", "$env:LocalAppData\Android\Sdk", "User")
$VERSION = Get-ChildItem -Name "$env:LocalAppData\Android\Sdk\ndk"
[System.Environment]::SetEnvironmentVariable("NDK_HOME", "$env:LocalAppData\Android\Sdk\ndk\$VERSION", "User")
```

使用 `rustup` 添加 Android 编译目标  
Add the Android targets with `rustup`

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
```

### iOS 环境搭建 | iOS environment setup

> 不依赖 macOS / Xcode 的未签名 IPA 构建方式见下方「iOS 无 Xcode 打包」章节。  
> For the Xcode-free unsigned IPA path, see "iOS without Xcode" under Packaging below.

安装 Xcode 和 Homebrew  
Install Xcode and Homebrew

<https://developer.apple.com/xcode/>  
<https://brew.sh/>

使用 Homebrew 安装 Cocoapods  
Install Cocoapods using Homebrew

```bash
brew install cocoapods
```

在终端中使用 `rustup` 将 iOS 添加为编译目标  
Add the iOS targets with `rustup` in Terminal

```bash
rustup target add aarch64-apple-ios x86_64-apple-ios aarch64-apple-ios-sim
```

## 📲 运行 | Running

在项目的根目录下执行以下命令安装依赖  
Run the following command to install dependencies

```bash
npm install
```

运行程序  
Run the program

```bash
npx tauri dev
```

连接手机后，使用以下命令运行到移动端  
After connecting the phone, run the following command to run to the mobile phone

```bash
# Android
npx tauri android run
```

## 📦 打包App | Packaging App

### 统一入口与宿主能力 | Unified entry & host capability

打包统一由 [`scripts/package-all.mjs`](scripts/package-all.mjs) 调度（矩阵定义见 [`scripts/lib/package-matrix.mjs`](scripts/lib/package-matrix.mjs)，环境预检见 [`scripts/lib/package-env.mjs`](scripts/lib/package-env.mjs)）：

```bash
npm run package:check    # 仅环境预检（依赖需预先安装，脚本不自动安装）
npm run package:dry-run  # 打印矩阵与待执行命令，不构建
npm run package:all      # 打包全部支持组合，并生成 release/SHA256SUMS
npm run package:linux    # 只打指定平台：win / wincompat / linux / macos / android / harmony
```

**Windows 与 Linux 打包入口分离，能力不对称：**
- Windows 宿主：原生入口 [`package_app_windows.ps1`](package_app_windows.ps1)（ps1）+ [`package_app_android.ps1`](package_app_android.ps1)；安装 WSL + WSL 内 Docker 与 Linux 依赖后，可经 WSL 打包 Linux / macOS。
- Linux 宿主：原生入口 [`package_app_linux_docker.sh`](package_app_linux_docker.sh) 等（sh）；缺少 MSVC / NSIS / WiX / WebView2 CAB / Gradle，**无法打包 Windows 与 Android**（统一入口会自动跳过并说明原因）。

### Windows & Android

Windows 原生打包入口为 [`package_app_windows.ps1`](package_app_windows.ps1)，Android 为 [`package_app_android.ps1`](package_app_android.ps1)：

```powershell
.\package_app_windows.ps1 --arch x64 --bundle nsis msi portable portable-noenv
.\package_app_android.ps1
```

**Windows 手动打包 | Manual Windows build：**

```powershell
npx tauri build --target x86_64-pc-windows-msvc    # x64
npx tauri build --target aarch64-pc-windows-msvc   # ARM64
npx tauri build --target i686-pc-windows-msvc      # x86
```

**Android 手动打包 | Manual Android build：**

```bash
# 开发调试（连接手机后）/ Run on connected device
npx tauri android run

# 打包 APK / Build APK
npm run tauri android build -- --apk --split-per-abi
```

> Android 打包前需先完成 Android 环境搭建（见上方环境搭建章节）  
> Android build requires the Android environment setup (see the setup section above)

---

### Linux

#### Docker 打包 | Docker packaging

Docker 打包脚本 [`package_app_linux_docker.sh`](package_app_linux_docker.sh) 在隔离环境中构建，无需安装本地系统依赖，支持多架构一键打包。
The [`package_app_linux_docker.sh`](package_app_linux_docker.sh) script builds in an isolated environment without local system dependencies, supporting multi-architecture one-click packaging.

**支持的架构 | Supported architectures：**

| 架构 | Dockerfile | 构建方式 | Build type | 输出目录 | Output dir |
|------|-----------|---------|------------|---------|------------|
| amd64 | [`docker/Dockerfile.x64`](docker/Dockerfile.x64) | 原生编译 | Native | `docker/release/amd64/` |
| ARM64 | [`docker/Dockerfile.arm64`](docker/Dockerfile.arm64) | 交叉编译 | Cross-compile | `docker/release/arm64/` |
| RISC-V 64 | [`docker/Dockerfile.riscv64`](docker/Dockerfile.riscv64) | 交叉编译 | Cross-compile | `docker/release/riscv64/` |

**基本使用 | Basic usage：**

```bash
# amd64 + ARM64 all formats (default)
./package_app_linux_docker.sh

# Specify architectures and bundle formats
./package_app_linux_docker.sh --arch amd64 arm64 --bundle deb rpm

# Build only amd64 deb package
./package_app_linux_docker.sh --arch amd64 --bundle deb

# Build only RISC-V 64
./package_app_linux_docker.sh --arch riscv64
```

**离线构建（不连 Docker Hub）| Offline build (no Docker Hub)：**

基础镜像通过 `debootstrap` 从 USTC 镜像本地构建，无需从 Docker Hub 拉取。
The base image is built locally via `debootstrap` from USTC mirror, no Docker Hub required.

```bash
# First run: automatically builds the local base image
./package_app_linux_docker.sh --local-base

# Force rebuild all images (including base image)
./package_app_linux_docker.sh --local-base -f
```

**基础镜像来源优先级 | Base image priority：**

1. 本地已有 `debian:trixie-slim` → 直接使用
   Local `debian:trixie-slim` exists → use directly
2. `--local-base` → 通过 `debootstrap` 从 USTC 构建
   `--local-base` → build via `debootstrap` from USTC mirror
3. 以上都不满足 → 从 Docker Hub 拉取
   Otherwise → pull from Docker Hub

> 依赖详见 [`docker/setup-docker-base.sh`](docker/setup-docker-base.sh) 和 Dockerfile 中的 apt 安装步骤。
> See [`docker/setup-docker-base.sh`](docker/setup-docker-base.sh) and the apt install steps in the Dockerfiles for details.

#### AppImage / tar.gz 打包 | AppImage & tar.gz packaging

[`package_app_linux_appimage_targz.sh`](package_app_linux_appimage_targz.sh) 基于已有 `.deb` 产物组装标准 type-2 AppImage 与便携 tar.gz，一次产出**两个变体**：`linux`（与 deb/rpm 一致，不内嵌依赖）和 `linux-full`（内嵌 WebKitGTK 4.1 / GTK3 及其整条依赖链共 225 个共享库）。全程离线，不依赖 tauri 打包时从 GitHub 下载 linuxdeploy / AppRun。
The [`package_app_linux_appimage_targz.sh`](package_app_linux_appimage_targz.sh) script assembles a standard type-2 AppImage and a portable tar.gz from the existing `.deb` artifacts and produces **two variants**: `linux` (no bundled deps, same as deb/rpm) and `linux-full` (bundles WebKitGTK 4.1 / GTK3 plus their full chain, 225 shared libraries). Everything runs offline, without tauri downloading linuxdeploy / AppRun from GitHub.

```bash
# 三个架构（amd64 / arm64 / riscv64）
./package_app_linux_appimage_targz.sh

# 指定架构
./package_app_linux_appimage_targz.sh --arch amd64 arm64

# 只要其中一个变体（linux = 不内嵌依赖；linux-full = 内嵌全部依赖）
./package_app_linux_appimage_targz.sh --variant linux-full

# Windows 下通过 WSL 执行
wsl -d Debian -- bash -lc "cd '$(wslpath -a .)' && bash package_app_linux_appimage_targz.sh --arch amd64 arm64"
```

输出 | Output：

| 文件 | 说明 | Description |
|------|------|-------------|
| `release/hiwara_{version}_linux_{arch}.AppImage` | type-2 AppImage，不内嵌依赖（同 deb/rpm） | type-2 AppImage, no bundled deps (same as deb/rpm) |
| `release/hiwara_{version}_linux_{arch}.tar.gz` | 便携包，不内嵌依赖 | portable archive, no bundled deps |
| `release/hiwara_{version}_linux-full_{arch}.AppImage` | type-2 AppImage，**内嵌全部运行时依赖** | type-2 AppImage with **all runtime deps bundled** |
| `release/hiwara_{version}_linux-full_{arch}.tar.gz` | 便携包，**内嵌全部运行时依赖** | portable archive with **all runtime deps bundled** |

> 两个变体都复用 `.deb` 的文件布局（`usr/bin/hiwara` + `usr/lib/Hiwara`）。`linux` 与 deb/rpm 一致，要求宿主装 `libwebkit2gtk-4.1-0`、`libgtk-3-0`；`linux-full` 内嵌 WebKitGTK 4.1、GTK3、GLib、ICU、GStreamer 插件、gio TLS 模块、glib schema、WebKit helper 进程等（225 个共享库），宿主只需 glibc 与显卡/音频驱动栈。
> Both variants reuse the `.deb` layout (`usr/bin/hiwara` + `usr/lib/Hiwara`). `linux` matches deb/rpm and requires `libwebkit2gtk-4.1-0` + `libgtk-3-0` on the host; `linux-full` bundles WebKitGTK 4.1, GTK3, GLib, ICU, GStreamer plugins, gio TLS modules, glib schemas and the WebKit helper processes (225 shared libraries), so the host only supplies glibc plus the graphics/audio driver stack.

> 体积较大的「现下现用」文件不入库（见 [.gitignore](.gitignore)）：官方 AppImage runtime、交叉编译出的 `runtime-riscv64`、以及 libfuse/squashfuse 源码包与 type2-runtime 源码，首次构建时由 [fetch-runtimes.sh](docker/config/appimage/fetch-runtimes.sh) / [fetch-sources.sh](docker/config/appimage/fetch-sources.sh) 自动下载并校验 SHA256。
> Large 「fetch on demand」 assets are not committed (see [.gitignore](.gitignore)): the official AppImage runtimes, the cross-built `runtime-riscv64`, the libfuse/squashfuse source tarballs and type2-runtime sources. They are downloaded and SHA256-verified on first build by [fetch-runtimes.sh](docker/config/appimage/fetch-runtimes.sh) / [fetch-sources.sh](docker/config/appimage/fetch-sources.sh).

**产物命名约定 | Artifact naming**

| 平台 | 架构后缀 | 示例 |
|------|----------|------|
| Linux | `i386` / `amd64` / `arm64` / `riscv64` / `loong64` | `hiwara_0.3.9_linux_amd64_portable-full.AppImage` |
| Android | `armhf` / `arm64` / `i386` / `amd64` | `hiwara_0.3.9_android_arm64.apk` |
| Windows / 兼容版 | `x86` / `x64` / `arm64` | `hiwara_0.3.9_win_x64_setup.exe`、`hiwara_0.3.9_wincompat_x86_setup.exe` |
| macOS | `amd64` / `arm64` / `universal` | `hiwara_0.3.9_macos_universal_setup.dmg` |

#### RISC-V AppImage（附加脚本）| RISC-V AppImage (add-on script)

AppImage 官方 type2-runtime 只发布 x86_64/i686/armhf/aarch64，riscv64 支持仍 open（[AppImage/type2-runtime#156](https://github.com/AppImage/type2-runtime/issues/156)），tauri bundler 也直接报 `Unsupported architecture: Riscv64`。在官方支持到来之前，附加脚本 [`package_app_linux_riscv64_appimage.sh`](package_app_linux_riscv64_appimage.sh) 用上游同一份 `runtime.c` + libfuse 3.15.0（上游补丁）+ squashfuse 0.5.2 源码，通过 Debian 的 riscv64 交叉工具链自行编译 `runtime-riscv64`，再组装标准 type-2 AppImage。

Upstream only ships type2-runtime for x86_64/i686/armhf/aarch64 (riscv64 support is still open: [type2-runtime#156](https://github.com/AppImage/type2-runtime/issues/156)) and tauri bundler errors with `Unsupported architecture: Riscv64`. Until then, the add-on script builds `runtime-riscv64` from the same upstream `runtime.c` + libfuse 3.15.0 (upstream patch) + squashfuse 0.5.2 with Debian's riscv64 cross toolchain, then assembles a standard type-2 AppImage.

`package_app_linux_appimage_targz.sh` 打包 riscv64 时会自动调用它，通常无需单独执行：
`package_app_linux_appimage_targz.sh` calls it automatically when packaging riscv64, so manual invocation is usually unnecessary:

```bash
# 由主脚本自动调用；也可单独运行
./package_app_linux_riscv64_appimage.sh

# 强制重新交叉编译 runtime
./package_app_linux_riscv64_appimage.sh -F

# 只出 AppImage / 跳过 qemu 结构校验
./package_app_linux_riscv64_appimage.sh --no-tar --no-verify
```

| 文件 | 作用 | Purpose |
|------|------|---------|
| [`package_app_linux_riscv64_appimage.sh`](package_app_linux_riscv64_appimage.sh) | 附加脚本：确保 runtime + 打包 RISC-V AppImage | add-on script: ensure runtime + build RISC-V AppImage |
| [`docker/Dockerfile.riscv64-runtime`](docker/Dockerfile.riscv64-runtime) | riscv64 交叉编译环境（工具链 + qemu-user） | riscv64 cross toolchain + qemu-user |
| [`docker/appimage/build-riscv64-runtime.sh`](docker/appimage/build-riscv64-runtime.sh) | 容器内编译 runtime（libfuse → squashfuse → runtime.c） | in-container runtime build |
| [`docker/appimage/verify-riscv64-appimage.sh`](docker/appimage/verify-riscv64-appimage.sh) | 容器内用 qemu 校验 AppImage（ELF/squashfs/提取） | qemu-based validation |
| `docker/config/appimage/src/` | 上游源码缓存（离线构建用） | cached upstream sources for offline builds |

> 产物结构与其它架构一致：`ELF(riscv64) + squashfs(zstd)`，魔数 `AI\x02`。校验通过 qemu-riscv64 实跑 runtime 并完整解包 squashfs；**GUI 启动仍需在 RISC-V 真机上验证**（本机无 riscv64 的 webkit2gtk 运行库）。
> Same structure as other architectures: `ELF(riscv64) + squashfs(zstd)` with the `AI\x02` magic. Validation runs the runtime under qemu-riscv64 and fully extracts the squashfs; **GUI startup still needs verification on real RISC-V hardware** (no riscv64 webkit2gtk runtime available here).


#### 手动打包 | Manual packaging

**安装 Linux 构建依赖 | Install build dependencies：**

```bash
# Debian / Ubuntu
sudo apt install -y \
  libwebkit2gtk-4.1-dev libxdo-dev \
  libayatana-appindicator3-dev librsvg2-dev libssl-dev

# Fedora
sudo dnf install webkit2gtk4.1-devel xdo-devel \
  libappindicator-gtk3-devel librsvg2-devel openssl-devel

# Arch
sudo pacman -S webkit2gtk-4.1 xdo libappindicator-gtk3 librsvg openssl
```

**构建 | Build：**

```bash
npm install
npm run build

# 默认当前架构 / Current architecture
npx tauri build

# 指定架构和格式 / Specify target and bundle format
npx tauri build --target x86_64-unknown-linux-gnu --bundles "deb,rpm,appimage"
npx tauri build --target aarch64-unknown-linux-gnu --bundles "deb,rpm,appimage"
```

**支持格式 | Supported bundle formats：**

| 格式 | 说明 | Description |
|---|---|---|
| `deb` | Debian/Ubuntu 安装包 | Debian/Ubuntu package |
| `rpm` | Fedora/RHEL 安装包 | Fedora/RHEL package |
| `appimage` | 便携式应用 | Portable application |

> Linux 打包依赖详见 [Tauri Linux Prerequisites](https://tauri.app/zh-cn/start/prerequisites/#linux)

---

### macOS

#### 交叉打包（推荐） | Cross packaging (recommended)

macOS 包由 [`scripts/macos/build.sh`](scripts/macos/build.sh) 在 `hiwara-macos-builder:local` 容器内用 `cargo-zigbuild` 交叉编译，并用 `rcodesign` 合并 Universal（dmg / zip）；Windows 宿主经 WSL + Docker 执行，Linux 宿主直接经 Docker 执行。

```bash
npm run package:macos
```

产出 `hiwara_{version}_macos_{amd64|arm64|universal}_setup.dmg` 与 `_portable.zip`。

#### 手动打包 | Manual packaging

手动打包步骤详见 [`doc/macos-packaging-manual.md`](doc/macos-packaging-manual.md)  
See [`doc/macos-packaging-manual.md`](doc/macos-packaging-manual.md) for manual packaging steps.

**快速命令 | Quick commands：**

```bash
# 构建指定架构 / Build for specific architecture
npx tauri build --target x86_64-apple-darwin       # Intel
npx tauri build --target aarch64-apple-darwin      # Apple Silicon

# 合并 Universal Binary / Create Universal Binary
lipo -create \
    src-tauri/target/x86_64-apple-darwin/release/hiwara \
    src-tauri/target/aarch64-apple-darwin/release/hiwara \
    -output path/to/universal/hiwara

# 创建 DMG / Create DMG
hdiutil create -volname "Hiwara" -srcfolder Hiwara.app -ov -format UDZO Hiwara-universal.dmg
```

### iOS 无 Xcode 打包 | iOS without Xcode (unsigned IPA)

在 Windows（经 WSL）或 Linux 上直接构建未签名、未加密的 arm64 iOS IPA，适用于越狱设备 / vphone：
`scripts/ios/bootstrap.sh` 准备开源 Swift 5.8.1 + 社区 iPhoneOS16.5 SDK 与 `swift_name` 补丁，
`scripts/ios/build.sh` 依次编译 Rust `aarch64-apple-ios` staticlib、SwiftRs / Tauri iOS API / 各插件 Swift 静态库，链接 Mach-O 后打包为 `release/hiwara_{version}_ios_arm64_unsigned.ipa`。

```bash
# Windows（需要 WSL + Rust + Node.js）
npm run package:ios
# 仅安装已有 IPA 到 vphone 并启动
npm run ios:install

# WSL / Linux 直接执行
bash scripts/ios/bootstrap.sh
bash scripts/ios/build.sh
```

详细原理、依赖与排查见 [`doc/agent/ios.md`](doc/agent/ios.md)。

## 🌐 网络与代理 | Network & Proxy

所有与远程服务器的通信（业务 API、图片、媒体流、内嵌外站网页）均经 Rust 层统一转发，WebView 不直连外部服务器。代理提供四档模式：

| 模式 | 行为 | DNS 解析 |
| --- | --- | --- |
| 无代理（直连） | Rust 直连目标 | 操作系统解析器（含系统 hosts） |
| 跟随系统 | 遵循系统 / 环境变量代理设置；未配置时等同直连 | 由系统代理是否接管解析决定 |
| HTTP 代理 | 绝对请求行 / CONNECT 隧道，支持账号密码 | 由所选代理解析目标域名 |
| SOCKS5 代理 | RFC1928 握手，支持账号密码 | 由所选代理解析目标域名 |

- 「跟随系统」选项只在具备该系统功能的平台（桌面端）显示，与当前是否已经配置代理无关；移动端默认直连。
- 应用不注入自定义 hosts 规则：直连天然遵循系统 hosts；一旦经代理，域名解析由代理协议本身决定。
- 桌面通用版与旧版 Windows 兼容版共用 `%APPDATA%/com.qisato.hiwara/proxy.json`，设置互相同步。

## 🗓️ 开发进度 | Development progress

* ✅ 登录 | Login
* ✅ 订阅列表 | Subscriptions
* ✅ 视频列表 | Video list
* ✅ 插画列表 | Image list
* ✅ 视频播放 | Video playback
* ✅ 插画查看 | Image viewer
* ✅ 个人主页 | User profile
* ✅ 空间查看 | Space view
* ✅ 搜索 | Search
* ✅ 关注、订阅、收藏、评论 | Follow, subscribe, favorite, comment
* ✅ 分析及外链下载 | Analysis and external link downloads
* ⬜ 播放列表 | Playlist
* ✅ 历史记录 | History
* ✅ 关注列表 | Following list
* ✅ 粉丝列表 | Followers list
* ✅ 设置 | Settings
* ✅ 桌面端适配 | Desktop adaptation
* ✅ 平板电脑适配 | Tablet adaptation
* ✅ 暗黑模式 | Dark mode
* ✅ 离线缓存及下载 | Offline caching and downloading
* ✅ 论坛浏览 | Forum browsing
* ✅ 论坛发帖 | Forum posting
* ✅ 多语言支持 | Multi-language support
* ✅ Aria2支持 | Aria2 support
* ✅ 代理设置 | Proxy settings
* ⬜ DLAN支持 | DLNA support
* ⬜ DoH 支持 | DoH support
* ✅ 鸿蒙系统支持 | HarmonyOS support
* 🛑 视频上传 | Video upload
* 🛑 插画上传 | Illustration upload

\* 标⬜表示当前功能计划但未完成，标✅表示当前功能已实现，标🛑表示该功能暂不考虑。  
\* ⬜ indicates planned but incomplete features, ✅ indicates completed features, 🛑 indicates features not currently considered.

## 🌏 语言适配 | Multilingual support

* 简体中文 | 简体中文 | Chinese Simplified
* 繁体中文 | 繁體中文 | Chinese Traditional
* 英语 | English | English
* 日语 | 日本語 | Japanese
* 韩语 | 한국어 | Korean
* 法语 | Français | French
* 西班牙语 | Español | Spanish
* 葡萄牙语 | Português | Portuguese
* 德语 | Deutsch | German
* 意大利语 | Italiano | Italian
* 俄语 | Русский | Russian
* 乌克兰语 | Українська | Ukrainian
* 泰语 | ภาษาไทย | Thai
* 越南语 | Tiếng Việt | Vietnamese
* 高棉语 | ភាសាខ្មែរ | Khmer
* 印地语 | हिन्दी | Hindi
* 阿拉伯语 | العربية | Arabic
* 希伯来语 | עברית | Hebrew
* 藏文 | བོད་ཡིག | Tibetan
* 维吾尔语 | ئۇيغۇر تىلى | Uyghur
* 哈萨克语 | қазақ тілі | Kazakh
* 蒙古语 | монгол хэл | Mongolian

## 📕 旧版本 | Old version

以下为旧版 Hiwara 项目链接  
Links to old versions of the Hiwara project
 
v1: <https://github.com/shanmaomaoymmm/hiwara/tree/uniapp>  
v2: <https://github.com/shanmaomaoymmm/hiwara_v2>

⚠ 注意:旧版因性能和安全问题已停止维护。  
⚠ Note: The old version is no longer maintained due to performance and security issues.

## 📘 参考文档 | Reference document

<https://tauri.app/>  
<https://vuetifyjs.com/>  
<https://fontawesome.com/>
