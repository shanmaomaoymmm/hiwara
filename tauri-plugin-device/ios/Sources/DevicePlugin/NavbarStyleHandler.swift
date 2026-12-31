import SwiftRs
import Tauri
import UIKit
import WebKit

class NavbarStyleState {
    static let shared = NavbarStyleState()
    var style: String = "dark"
    var statusBarColor: UIColor? = nil
    var navigationBarColor: UIColor? = nil
}

class SetStyleArgs: Decodable {
    let style: String?
    let target: String?
    let statusBarColor: String?
    let navigationBarColor: String?
}

extension UIViewController {
    /// 对齐 Android 的 setStatusBarTextStyle：'light' = 白字，'dark' = 黑字。
    @objc(hiwara_preferredStatusBarStyle)
    func hiwara_preferredStatusBarStyle() -> UIStatusBarStyle {
        return NavbarStyleState.shared.style == "light" ? .lightContent : .darkContent
    }

    /// 对齐 Android ImmersiveHandler：全屏/沉浸时隐藏状态栏。
    @objc(hiwara_prefersStatusBarHidden)
    func hiwara_prefersStatusBarHidden() -> Bool {
        return ImmersiveState.shared.isImmersive
    }
}

class NavbarStyleHandler: NSObject {
    private static let statusBarOverlayTag = 0x48495741 // "HIWA"

    /// Tauri/wry 创建的 rootViewController 无法直接子类化，替换其状态栏样式 getter，
    /// 让 Info.plist 的 UIViewControllerBasedStatusBarAppearance=true 真正生效。
    private static let swizzleOnce: Void = {
        let cls: AnyClass = UIViewController.self
        if let orig = class_getInstanceMethod(cls, #selector(getter: UIViewController.preferredStatusBarStyle)),
           let replacement = class_getInstanceMethod(cls, #selector(UIViewController.hiwara_preferredStatusBarStyle)) {
            method_exchangeImplementations(orig, replacement)
        }
        if let orig = class_getInstanceMethod(cls, #selector(getter: UIViewController.prefersStatusBarHidden)),
           let replacement = class_getInstanceMethod(cls, #selector(UIViewController.hiwara_prefersStatusBarHidden)) {
            method_exchangeImplementations(orig, replacement)
        }
    }()

    override init() {
        super.init()
        _ = NavbarStyleHandler.swizzleOnce
    }

    private func keyWindow() -> UIWindow? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first(where: { $0.activationState == .foregroundActive })?
            .windows.first(where: { $0.isKeyWindow })
    }

    /// 对应 mobile.rs 的 setStatusBarTextStyle / setNavigationBarButtonStyle
    func applyStatusBarStyle(_ style: String, _ invoke: Invoke) {
        NavbarStyleState.shared.style = style
        DispatchQueue.main.async {
            self.keyWindow()?.rootViewController?.setNeedsStatusBarAppearanceUpdate()
            invoke.resolve(["success": true])
        }
    }

    /// 对应 mobile.rs 的 setStatusBarBackgroundColor
    func applyStatusBarColor(_ hex: String, _ invoke: Invoke) {
        NavbarStyleState.shared.statusBarColor = hexToUIColor(hex)
        DispatchQueue.main.async {
            if let window = self.keyWindow(), let color = NavbarStyleState.shared.statusBarColor {
                window.viewWithTag(NavbarStyleHandler.statusBarOverlayTag)?.removeFromSuperview()
                let frame = window.windowScene?.statusBarManager?.statusBarFrame ?? .zero
                if !frame.isEmpty {
                    let statusBarView = UIView(frame: frame)
                    statusBarView.tag = NavbarStyleHandler.statusBarOverlayTag
                    statusBarView.backgroundColor = color
                    window.addSubview(statusBarView)
                }
            }
            invoke.resolve(["success": true])
        }
    }

    func setBarStyle(_ invoke: Invoke) throws {
        guard let args = try? invoke.parseArgs(SetStyleArgs.self) else {
            invoke.reject("Invalid arguments")
            return
        }
        
        let style = args.style ?? "dark"
        let statusBarColorHex = args.statusBarColor
        let navigationBarColorHex = args.navigationBarColor
        
        NavbarStyleState.shared.style = style
        
        if let statusBarHex = statusBarColorHex {
            NavbarStyleState.shared.statusBarColor = hexToUIColor(statusBarHex)
        }
        
        if let navigationBarHex = navigationBarColorHex {
            NavbarStyleState.shared.navigationBarColor = hexToUIColor(navigationBarHex)
        }
        
        DispatchQueue.main.async {
            if let windowScene = UIApplication.shared.connectedScenes.first as? UIWindowScene,
               let window = windowScene.windows.first(where: { $0.isKeyWindow }),
               let rootVC = window.rootViewController {
                rootVC.setNeedsStatusBarAppearanceUpdate()
                
                if let statusBarColor = NavbarStyleState.shared.statusBarColor {
                    window.viewWithTag(NavbarStyleHandler.statusBarOverlayTag)?.removeFromSuperview()
                    let statusBarFrame = window.windowScene?.statusBarManager?.statusBarFrame ?? CGRect.zero
                    if !statusBarFrame.isEmpty {
                        let statusBarView = UIView(frame: statusBarFrame)
                        statusBarView.tag = NavbarStyleHandler.statusBarOverlayTag
                        statusBarView.backgroundColor = statusBarColor
                        window.addSubview(statusBarView)
                    }
                }
                
                if let navigationBarColor = NavbarStyleState.shared.navigationBarColor {
                    UITabBar.appearance().barTintColor = navigationBarColor
                    UITabBar.appearance().isTranslucent = false
                    
                    UINavigationBar.appearance().barTintColor = navigationBarColor
                    UINavigationBar.appearance().isTranslucent = false
                }
            }
            invoke.resolve(["success": true])
        }
    }
    
    private func hexToUIColor(_ hex: String) -> UIColor? {
        var hexSanitized = hex.trimmingCharacters(in: .whitespacesAndNewlines)
        hexSanitized = hexSanitized.replacingOccurrences(of: "#", with: "")
        
        var rgb: UInt64 = 0
        guard Scanner(string: hexSanitized).scanHexInt64(&rgb) else {
            return nil
        }
        
        let r = CGFloat((rgb & 0xFF0000) >> 16) / 255.0
        let g = CGFloat((rgb & 0x00FF00) >> 8) / 255.0
        let b = CGFloat(rgb & 0x0000FF) / 255.0
        let a: CGFloat = 1.0
        
        if hexSanitized.count == 8 {
            let alpha = CGFloat((rgb & 0xFF000000) >> 24) / 255.0
            return UIColor(red: r, green: g, blue: b, alpha: alpha)
        }
        
        return UIColor(red: r, green: g, blue: b, alpha: a)
    }
}
