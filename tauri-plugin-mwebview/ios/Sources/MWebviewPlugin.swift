import SwiftRs
import Tauri
import UIKit
import WebKit

private struct PingArgs: Decodable {
    let value: String?
}

private struct CreateWebviewArgs: Decodable {
    let url: String
    let x: Double?
    let y: Double?
    let width: Double?
    let height: Double?
    let transparent: Bool?
}

private struct UpdateWebviewBoundsArgs: Decodable {
    let x: Double
    let y: Double
    let width: Double
    let height: Double
}

private struct InjectScriptArgs: Decodable {
    let script: String
}

private struct InjectInitScriptArgs: Decodable {
    let cssRules: String?
}

/// Tauri v2 插件入口：在 iOS 主 WebView 之上叠加嵌入式 WKWebView。
@objc(MWebviewPlugin) public class MWebviewPlugin: Plugin {
    private var webviewHandler: WebviewHandler?

    /// Ping - 测试插件桥接
    @objc public func ping(_ invoke: Invoke) throws {
        let args = try? invoke.parseArgs(PingArgs.self)
        invoke.resolve(["success": true, "message": "MWebview plugin is alive on iOS", "value": args?.value ?? ""])
    }

    /// 创建嵌入式 WebView
    @objc public func createWebview(_ invoke: Invoke) throws {
        let args: CreateWebviewArgs
        do {
            args = try invoke.parseArgs(CreateWebviewArgs.self)
        } catch {
            invoke.reject("Invalid arguments for createWebview")
            return
        }

        let handler = WebviewHandler()
        self.webviewHandler = handler

        handler.createWebview(
            url: args.url,
            x: CGFloat(args.x ?? 0.0),
            y: CGFloat(args.y ?? 0.0),
            width: CGFloat(args.width ?? 0.0),
            height: CGFloat(args.height ?? 0.0),
            transparent: args.transparent ?? false
        ) { success, error in
            if success {
                invoke.resolve(["success": true])
            } else {
                invoke.reject(error ?? "Failed to create webview")
            }
        }
    }

    /// 更新 WebView 边界
    @objc public func updateWebviewBounds(_ invoke: Invoke) throws {
        let args: UpdateWebviewBoundsArgs
        do {
            args = try invoke.parseArgs(UpdateWebviewBoundsArgs.self)
        } catch {
            invoke.reject("Invalid arguments for updateWebviewBounds")
            return
        }

        webviewHandler?.updateBounds(
            x: CGFloat(args.x),
            y: CGFloat(args.y),
            width: CGFloat(args.width),
            height: CGFloat(args.height)
        )

        invoke.resolve(["success": true])
    }

    /// 销毁 WebView
    @objc public func destroyWebview(_ invoke: Invoke) throws {
        webviewHandler?.destroy()
        webviewHandler = nil
        invoke.resolve(["success": true])
    }

    /// 注入 JavaScript 脚本（页面加载后）
    @objc public func injectScript(_ invoke: Invoke) throws {
        let args: InjectScriptArgs
        do {
            args = try invoke.parseArgs(InjectScriptArgs.self)
        } catch {
            invoke.reject("Script is required")
            return
        }

        webviewHandler?.injectScript(script: args.script) { success, error in
            if success {
                invoke.resolve(["success": true])
            } else {
                invoke.reject(error ?? "Failed to inject script")
            }
        }
    }

    /// 注入初始化脚本/CSS（页面加载前）
    @objc public func injectInitScript(_ invoke: Invoke) throws {
        let args = try? invoke.parseArgs(InjectInitScriptArgs.self)
        let cssRules = args?.cssRules ?? ""

        // 构建注入 CSS 的 JavaScript
        let script = """
        (function() {
            var style = document.createElement('style');
            style.type = 'text/css';
            style.innerHTML = `\(cssRules.replacingOccurrences(of: "`", with: "\\`"))`;
            document.head.appendChild(style);
            console.log('[MWebview] Initialization CSS injected');
        })();
        """

        webviewHandler?.setInitScript(script: script)
        invoke.resolve(["success": true])
    }

    /// WebView 后退
    @objc public func webviewGoBack(_ invoke: Invoke) throws {
        webviewHandler?.goBack()
        invoke.resolve(["success": true])
    }

    /// 检查能否后退
    @objc public func webviewCanGoBack(_ invoke: Invoke) throws {
        invoke.resolve(["canGoBack": webviewHandler?.canGoBack() ?? false])
    }
}

@_cdecl("init_plugin_mwebview")
public func initPlugin() -> Plugin {
    return MWebviewPlugin()
}
