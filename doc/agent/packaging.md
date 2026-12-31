# 打包体系速查

## 入口与宿主能力（非对称，勿合并为单一跨宿主入口）

- 统一调度：`scripts/package-all.mjs`；矩阵 `scripts/lib/package-matrix.mjs`；环境预检与安装指引 `scripts/lib/package-env.mjs`；npm 快捷命令 `package:all/check/dry-run/win/wincompat/linux/macos/android/harmony`。
- **Windows 宿主（ps1 入口）**：`package_app_windows.ps1`、`package_app_android.ps1`；安装 WSL + WSL 内 Docker 与 Linux 依赖后可经 WSL 打 Linux / macOS / iOS 包，因此 49 项支持组合全部可打（11 个底层步骤）。
- **Linux 宿主（sh 入口）**：`package_app_linux_docker.sh`、`package_app_linux_appimage_targz.sh`、`package_app_linux_riscv64_appimage.sh`；缺少 MSVC / NSIS / WiX / WebView2 CAB / Gradle，自动跳过 `win` / `wincompat` / `android`（26 项支持、7 个底层步骤）。
- 纯 Windows 原生打包（`--platform win`）不要求 WSL；WSL 只在需要打 Linux/macOS 包时必需。

## 产物与校验

- 目标产物命名由 `scripts/lib/package-matrix.mjs::artifactName()` 定义，输出至 `release/`，统一生成 `release/SHA256SUMS`。
- 0.3.9 支持矩阵为 **49 项**（48 项桌面/移动 + iOS 未签名未加密 IPA `hiwara_0.3.9_ios_arm64_unsigned.ipa`）；明确跳过的 14 项组合在矩阵中带原因：`wincompat/arm64` 3 项（Supermium 无 arm64）、`linux/armhf` 5 项（缺交叉 sysroot）、非 arm64 的 `tgz-hw` 5 项（海思仅 arm64）、`linux/loong64/rpm` 与 `appimage-full`（rpmbuild 无 loongarch64 支持、无官方 loong64 AppImage runtime）。
- iOS 纳入统一入口：`--platform ios`（Windows 宿主经 `scripts/ios/build.ps1`，Linux 宿主直接 `bash scripts/ios/build.sh`），`SHA256SUMS` 的汇总正则含 `.ipa`；`npm run package:ios` 即走统一矩阵。无 Xcode 构建细节见 `doc/agent/ios.md`。
- 校验命令：`cd release && sha256sum -c SHA256SUMS`。

## 缓存与忽略规则

- `.deps-cache/` 存放 WebView2 FixedVersionRuntime 的 CAB 与三架构解压目录（约 3.7 GB），已在 `.gitignore` 与 `.dockerignore` 排除，但本地必须保留以复用。
- `release/`、各 `target/`、`scripts/compat/*.{dll,def,exe,obj,exp,lib,xpbak}`、`harmony/.hvigor/`、`harmony/entry/build/` 等均已忽略。
- `scripts/compat/` 的 `.dll/.def/.exe/.obj/.exp/.lib` 由 `build-xp-shim.bat` 与 `build-compat.mjs` 自动生成，不入库。

## Docker 镜像体积约束（勿回退）

- 四个主构建 Dockerfile（`Dockerfile.x64/i386/arm64/riscv64`）必须保持瘦上下文 + BuildKit 分层：`.dockerignore` 排除 `**/target/`、`**/node_modules/`、`src-tauri/gen/android/`、`src-tauri/gen/schemas/`、`.workbuddy/`、`harmony/`、`dist/`、`tmp/`、`release/`、`*.log`；禁止删减这些规则，否则单次上下文会把 7–10 GB 编译产物带进镜像层。
- 并发打包时 Docker 上下文传输可能变慢（/mnt/c 走 9p 且与其他打包线抢 I/O，实测 `transferring context` 从 6 s 涨到 114 s），属正常现象；`release/` 已在 `.dockerignore` 排除，上下文稳定在约 34 MB，无需再改规则。
- 不要给这四份 Dockerfile 加 `# syntax=docker/dockerfile:1.x` 指令头：离线/受限网络下拉取前端镜像会超时导致构建失败。`RUN --mount=type=cache` 由 `package_app_linux_docker.sh` 导出的 `DOCKER_BUILDKIT=1` 生效，无需外置 syntax 前端。
- 构建与产物拷贝必须合并进同一个 `RUN` 层，cargo registry/git 与 `src-tauri/target` 走 `--mount=type=cache`；`docker build` 带 `--force-rm`，避免堆积悬空镜像。
- 实测（0.3.9 amd64）：单 builder 由 18.6 GB 降至 4.38 GB，`COPY . .` 由 10.3 GB 降至 33.6 MB，构建层由 2.29 GB 降至 63.8 MB。
- 清理策略：容器/卷/悬空镜像可随时 `docker image prune -f && docker builder prune -f`；带 tag 的 builder 镜像在重构 Dockerfile 后必须 `docker rmi` 才会释放，仅靠 prune 不会更新 tag。
- 回收 WSL vhdx：仅 fstrim / `wsl --manage Debian --set-sparse true` 不会缩小已分配的 vhdx，且稀疏文件会被 diskpart 拒绝。须在**管理员** PowerShell 中 `wsl --shutdown` → `wsl --manage Debian --set-sparse false --allow-unsafe` → diskpart `select vdisk file="<ext4.vhdx>"` + `compact vdisk`。0.3.9 实测 203.57 GB → 58.37 GB。

## 依赖预检

依赖由用户预先安装，脚本只提示不自动安装。`scripts/lib/package-env.mjs::buildInstallHints()` 按宿主与缺失项输出命令：WSL、Docker、build-essential、Node.js、Rust、pkg-config/zip/patchelf/rpmbuild；纯 Windows 打包另提示 MSVC Build Tools、WiX 3.14、NSIS、7-Zip、Android SDK。

## 特殊平台

- **华为海思 arm64**：`scripts/package-linux-hw.sh` + `scripts/container/linux/collect-kylin-mesa.sh`，内置 Mesa 25 与 `mesa-compat.c`（仅导出 `mesa_memcpy/memmove/memset`，不拦截 socket/DNS/TLS），输出 `linux_arm64_portable-hw.tar.gz`。底包优先取标准名 `hiwara_<ver>_linux_arm64_portable-full.tar.gz`，不存在时自动回退到旧命名 `hiwara_<ver>_linux-full_arm64.tar.gz`（`package-all.mjs` 在全部步骤结束后才统一归一化，海思步骤运行时尚无标准名）。
- **macOS Universal**：`scripts/macos/build.sh` 用 `cargo-zigbuild` + `rcodesign` 产出 dmg / zip；注意清理过期的 `src-tauri/target/aarch64-apple-darwin/release/build` 缓存，避免沿用 `/workspace` 绝对路径编出旧二进制。
- **i386 / loong64**：`docker/Dockerfile.i386`、`scripts/setup-loong-sysroot.sh` + `docker/Dockerfile.loong64`（USTC cargo 源，手工 `dpkg-deb` 与自包含包）。
