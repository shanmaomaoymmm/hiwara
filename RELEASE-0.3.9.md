## 本次更新内容如下

1. 重构网络层，WebView 与服务器的所有请求均经 Rust 本地网关转发
2. 新增四档代理设置（跟随系统 / 无代理 / HTTP / SOCKS5），支持账号密码，并遵循系统 DNS 解析
3. 新增旧版 Windows 兼容版，支持 XP 至 Win11，修复边框、黑窗、焦点、滚动、全屏及崩溃问题
4. 新增 HarmonyOS 原生支持
5. 新增 iOS 端支持（未签名 IPA，最低 iOS 15.0）
6. 新增 macOS Universal，以及 Linux i386、龙芯、华为海思等架构支持
7. 优化绿色主题样式并移除黄色提示，全屏预览支持原图显示与分辨率信息
8. 增加下载防盗链与清理缓存功能，补全多语言翻译
9. 修复 Windows WebView2 白屏及部分启动、打包问题

* * *

## What's New in This Update:

1. Refactored the network layer so that all WebView-to-server requests go through the local Rust gateway.
2. Added four proxy modes (Follow System / Direct / HTTP / SOCKS5) with username & password support and proper system DNS resolution.
3. Added a compatibility build for older Windows versions (XP to Win11), fixing borders, black screens, focus, scrolling, fullscreen, and crashes.
4. Added native HarmonyOS support.
5. Added iOS support (unsigned IPA, iOS 15.0+).
6. Added macOS Universal, plus Linux i386, LoongArch, and HiSilicon builds.
7. Improved the green theme, removed yellow notices, and added original-image display with resolution info in fullscreen preview.
8. Added download hotlink protection and cache clearing, and completed more translations.
9. Fixed Windows WebView2 blank-screen issues and various startup and packaging problems.
