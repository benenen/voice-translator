// 标准 Flutter iOS 入口
//
// FRB v2 在 iOS 上通过 dart:ffi 调用 voice_translator_rust 静态库
// （由 cargo-xcode 或 ios/Flutter 配置 lipo 出的 universal libstatic）。
// 这里不需要 register 任何 plugin —— flutter pub get 后由 generated 文件接管。

import Flutter
import UIKit

@UIApplicationMain
@objc class AppDelegate: FlutterAppDelegate {
  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    GeneratedPluginRegistrant.register(with: self)
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }
}
