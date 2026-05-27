# Build Guide — voice-translator

Step-by-step setup for developers picking up the repo for the first time.
For architectural context see `docs/plan/plan.md`.

---

## 1. 先决条件

| 工具 | 版本 | 验证命令 |
|---|---|---|
| Rust toolchain | 1.79+ | `rustc --version` |
| Flutter SDK | 3.22+ | `flutter --version` |
| Dart SDK | (附带) | `dart --version` |
| Android Studio + NDK | r26+ | `sdkmanager --list_installed` |
| Xcode (iOS) | 15+ (macOS only) | `xcodebuild -version` |
| CocoaPods (iOS) | 1.14+ | `pod --version` |
| Git LFS（模型大文件） | 任意 | `git lfs version` |

### 1.1 Rust 目标

```bash
# Android
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk

# iOS
rustup target add aarch64-apple-ios x86_64-apple-ios aarch64-apple-ios-sim
```

### 1.2 Flutter Doctor

```bash
flutter doctor -v
# 修复所有红/黄色项
```

### 1.3 本地配置

复制并改 `android/local.properties`（已是占位模板）：

```properties
sdk.dir=/Users/you/Library/Android/sdk
flutter.sdk=/Users/you/dev/flutter
```

---

## 2. flutter_rust_bridge codegen

把 `rust/src/api.rs` 的 `pub fn` 转成 Dart binding。

### 2.1 装 codegen 工具

```bash
scripts/frb_codegen.sh --install
# 等价于：cargo install flutter_rust_bridge_codegen --version '^2.0' --locked
```

### 2.2 跑 codegen

```bash
scripts/frb_codegen.sh           # 一次性
scripts/frb_codegen.sh --watch   # 开发时监听
```

产物：

```
lib/services/frb_generated.dart      # Dart binding（git ignore 之外，需提交！）
rust/src/frb_generated.rs            # Rust 侧 hub（如启用 real-frb feature）
```

配置文件：`flutter_rust_bridge.yaml`

```yaml
rust_input: crate::api              # rust/src/api.rs 中的 pub fn 是单一入口
dart_output: lib/services/frb_generated.dart
rust_root: rust/
dart_entrypoint_class_name: VoiceTranslator
```

### 2.3 接入 Dart 侧

跑完 codegen 后，编辑 `lib/services/bridge.dart`：
- 加 `import 'frb_generated.dart';`
- 把 `_stubInit / _stubPushAudio` 调用替换成 codegen 出来的对应函数
- 保留 `PipelineEvent` 这层 sealed class 包装（让 UI 层不直接依赖 FRB 类型）

---

## 3. Android 构建

### 3.1 一键脚本

```bash
scripts/build_android.sh                            # release，仅 arm64-v8a
scripts/build_android.sh --abi arm64-v8a,x86_64    # 真机 + 模拟器
scripts/build_android.sh --debug                    # debug APK
scripts/build_android.sh --dry-run                  # 仅打印命令
scripts/build_android.sh --skip-rust                # 复用 .so，只重打 APK
```

### 3.2 手工分步

```bash
# 1. Rust → .so
cd rust && cargo ndk -t arm64-v8a -o ../android/app/src/main/jniLibs build --release

# 2. APK
flutter build apk --release -Pandroid.useAndroidX=true -PskipCargoBuild=true
```

`-PskipCargoBuild=true` 防止 Gradle 的 `cargoBuildAll` task 重复跑 Rust。

### 3.3 多 ABI 并行

`android/app/build.gradle` 已经为每个 ABI 注册独立 `cargoBuild_<abi>` task，
可被 Gradle `--parallel` 并发调度。也可用 `-PrustAbis`：

```bash
./gradlew assembleRelease -PrustAbis=arm64-v8a,armeabi-v7a,x86_64 --parallel
```

---

## 4. iOS 构建（macOS only）

```bash
scripts/build_ios.sh                # 真机 release
scripts/build_ios.sh --simulator    # 模拟器（lipo 合并 arm64-sim + x86_64-sim）
scripts/build_ios.sh --dry-run
```

签名 / archive 仍走 Xcode：

```bash
open ios/Runner.xcworkspace
# Product → Archive
```

---

## 5. 测试

### 5.1 Rust 单测

```bash
cd rust && cargo test
# 预期：19 passed
```

### 5.2 Flutter widget 测试

```bash
flutter test
```

### 5.3 端到端冒烟（接入 FRB 后）

```bash
flutter run -d <device-id>
# Dart 侧 push_audio 应能收到 stub 的 AsrPartial / AsrFinal 事件
```

---

## 6. CI

`.github/workflows/rust.yml`：

- `cargo fmt --check`
- `cargo clippy -- -D warnings`
- `cargo test`（无 features）

不跑 cross-compile / sherpa-onnx 真实编译 —— GitHub Actions 默认 runner 没装
NDK + sherpa-onnx 依赖，会爆超时。

---

## 7. 常见坑

| 症状 | 原因 | 解法 |
|---|---|---|
| Gradle: `flutter.sdk not set` | `android/local.properties` 没建 | 见 §1.3 |
| `cargo ndk: command not found` | 没装 cargo-ndk | `cargo install cargo-ndk` |
| iOS: 启动崩 SIGABRT | `Info.plist` 缺 NSMicrophoneUsageDescription | 已加，验证别被覆写 |
| `flutter_rust_bridge_codegen: not found` | 没装 codegen | `scripts/frb_codegen.sh --install` |
| APK 启动找不到 `libvoice_translator_rust.so` | `jniLibs` 路径错 / ABI 与设备不匹配 | `unzip -l app-release.apk | grep .so`；确认 ABI |
| sherpa-onnx 链接错误 | 走的是 stub 路径，未启用 `real-asr` feature | 暂时只用 stub；接真实模型时见 plan §1.2 |

---

## 8. 后续 TODO

- [ ] sherpa-onnx Android `.so` 与 `voice_translator_rust` 共存的 ABI 检查
- [ ] iOS sherpa-onnx xcframework 集成（plan §iOS）
- [ ] release 签名配置（Android keystore + iOS provisioning）
- [ ] APK split per ABI（`splits { abi { enable true } }`）减小单包体积
- [ ] CI 加 `flutter analyze` + `dart format --set-exit-if-changed`
