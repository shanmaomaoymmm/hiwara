// swift-tools-version:5.5
// 与 Tauri v2 官方 ios-spm 插件模板保持一致；Tauri 模块由
// `tauri ios init` 或 Linux 交叉构建时提供的 ../.tauri/tauri-api 供给。
import PackageDescription

let package = Package(
    name: "tauri-plugin-mwebview",
    platforms: [
        .macOS(.v10_13),
        .iOS(.v15),
    ],
    products: [
        .library(
            name: "tauri-plugin-mwebview",
            type: .static,
            targets: ["tauri-plugin-mwebview"]
        ),
    ],
    dependencies: [
        .package(name: "Tauri", path: "../.tauri/tauri-api")
    ],
    targets: [
        .target(
            name: "tauri-plugin-mwebview",
            dependencies: [.byName(name: "Tauri")],
            path: "Sources"
        ),
    ]
)
