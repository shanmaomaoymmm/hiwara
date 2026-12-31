import SwiftRs
import Tauri
import UIKit
import WebKit

class PingArgs: Decodable {
  let value: String?
}

class DevicePlugin: Plugin {
  private let deviceInfoHandler = DeviceInfoHandler()
  private let immersiveHandler = ImmersiveHandler()
  private let navbarStyleHandler = NavbarStyleHandler()
  private let orientationHandler = OrientationHandler()
  private let toastHandler = ToastHandler()

  @objc public func ping(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(PingArgs.self)
    invoke.resolve(["value": args.value ?? ""])
  }
  
  @objc public func getDeviceInfo(_ invoke: Invoke) throws {
    try deviceInfoHandler.getDeviceInfo(invoke)
  }
  
  @objc public func getNetworkInfo(_ invoke: Invoke) throws {
    try deviceInfoHandler.getNetworkInfo(invoke)
  }
  
  @objc public func getBatteryInfo(_ invoke: Invoke) throws {
    try deviceInfoHandler.getBatteryInfo(invoke)
  }
  
  @objc public func enterImmersive(_ invoke: Invoke) throws {
    try immersiveHandler.enterImmersive(invoke)
  }
  
  @objc public func exitImmersive(_ invoke: Invoke) throws {
    try immersiveHandler.exitImmersive(invoke)
  }
  
  @objc public func setBarStyle(_ invoke: Invoke) throws {
    try navbarStyleHandler.setBarStyle(invoke)
  }
  
  @objc public func lockOrientation(_ invoke: Invoke) throws {
    guard let args = try? invoke.parseArgs(LockArgs.self) else {
      invoke.reject("Invalid arguments")
      return
    }
    try orientationHandler.lockOrientation(invoke, orientation: args.orientation)
  }
  
  @objc public func unlockOrientation(_ invoke: Invoke) throws {
    try orientationHandler.unlockOrientation(invoke)
  }
  
  @objc public func showToast(_ invoke: Invoke) throws {
    try toastHandler.showToast(invoke)
  }

  @objc public func setScreenBrightness(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(SetBrightnessArgs.self)
    DispatchQueue.main.async {
      UIScreen.main.brightness = CGFloat(args.brightness)
      invoke.resolve(["success": true])
    }
  }

  @objc public func getScreenBrightness(_ invoke: Invoke) throws {
    DispatchQueue.main.async {
      invoke.resolve(["brightness": Double(UIScreen.main.brightness)])
    }
  }

  @objc public func setVolume(_ invoke: Invoke) throws {
    // iOS 音量控制需要使用 MPVolumeView，暂不实现
    invoke.resolve(["success": true])
  }

  @objc public func getVolume(_ invoke: Invoke) throws {
    invoke.resolve(["volume": 1.0, "maxVolume": 1.0])
  }

  // MARK: - 与 Rust mobile.rs 一一对应的命令（iOS 无 Android 对应能力时安全降级）

  @objc public func setStatusBarTextStyle(_ invoke: Invoke) throws {
    let args = try? invoke.parseArgs(StyleArgs.self)
    navbarStyleHandler.applyStatusBarStyle(args?.style ?? "dark", invoke)
  }

  @objc public func setNavigationBarButtonStyle(_ invoke: Invoke) throws {
    // iOS 使用系统导航栏，无独立的按钮样式 API
    invoke.resolve(["success": true])
  }

  @objc public func setStatusBarBackgroundColor(_ invoke: Invoke) throws {
    guard let args = try? invoke.parseArgs(ColorArgs.self), !args.color.isEmpty else {
      invoke.resolve(["success": true])
      return
    }
    navbarStyleHandler.applyStatusBarColor(args.color, invoke)
  }

  @objc public func setNavigationBarBackgroundColor(_ invoke: Invoke) throws {
    // iOS 无 Android 底部系统导航栏，安全降级
    invoke.resolve(["success": true])
  }

  @objc public func moveTaskToBack(_ invoke: Invoke) throws {
    // iOS 不允许应用主动退到后台，前端 appControl.ts 约定 iOS 返回 success
    invoke.resolve(["success": true])
  }

  @objc public func pickFolder(_ invoke: Invoke) throws {
    // iOS 沙盒不支持 SAF 目录选择，返回取消；前端仅在 Android 调用此命令
    invoke.resolve(["path": NSNull()])
  }

  @objc public func share(_ invoke: Invoke) throws {
    let args = try? invoke.parseArgs(ShareArgs.self)
    var items: [Any] = []
    if let title = args?.title, !title.isEmpty { items.append(title) }
    if let text = args?.text, !text.isEmpty { items.append(text) }
    if let url = args?.url, !url.isEmpty, let nsUrl = URL(string: url) { items.append(nsUrl) }
    guard !items.isEmpty else {
      invoke.reject("Nothing to share")
      return
    }
    DispatchQueue.main.async {
      let activity = UIActivityViewController(activityItems: items, applicationActivities: nil)
      if let scene = UIApplication.shared.connectedScenes
          .compactMap({ $0 as? UIWindowScene })
          .first(where: { $0.activationState == .foregroundActive }),
         let root = scene.windows.first(where: { $0.isKeyWindow })?.rootViewController {
        activity.popoverPresentationController?.sourceView = root.view
        activity.popoverPresentationController?.sourceRect = CGRect(
          x: root.view.bounds.midX, y: root.view.bounds.midY, width: 1, height: 1
        )
        root.present(activity, animated: true)
        invoke.resolve(["success": true])
      } else {
        invoke.resolve(["success": false])
      }
    }
  }

  @objc public func openFile(_ invoke: Invoke) throws {
    // iOS 沙盒不能按绝对路径打开外部文件
    invoke.resolve(["success": false])
  }
}

class SetBrightnessArgs: Decodable {
  let brightness: Double
}

class StyleArgs: Decodable {
  let style: String?
}

class ColorArgs: Decodable {
  let color: String
}

class ShareArgs: Decodable {
  let title: String?
  let text: String?
  let url: String?
}

@_cdecl("init_plugin_device")
func initPlugin() -> Plugin {
  return DevicePlugin()
}