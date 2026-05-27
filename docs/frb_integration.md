# FRB v2 接入步骤

接 flutter_rust_bridge v2 把 `rust/src/api.rs` 的真实 Rust 函数暴露给 Dart。

## 前置

```bash
# Flutter SDK 装好且在 PATH
flutter --version

# FRB codegen 工具
cargo install flutter_rust_bridge_codegen --version '^2.0' --locked

# Dart 端运行时依赖
flutter pub get
```

## 一次性 codegen

```bash
scripts/frb_codegen.sh
# 或
scripts/frb_codegen.sh --watch    # 开发期监听 api.rs 变动自动重生成
```

成功后产物：

```
lib/services/frb_generated.dart    ← Dart binding
rust/src/frb_generated.rs          ← 桥接 glue（FRB 会插入到 lib.rs 的 mod 声明）
```

## 切到真实桥接

编辑 `lib/services/bridge.dart`：

1. **取消 frb 导入**（约第 100 行）

   ```dart
   import 'frb_generated.dart' as frb;
   ```

2. **切换 `_createImpl`**

   ```dart
   _BridgeImpl _createImpl() => _FrbBridgeImpl();
   ```

3. **取消 `_FrbBridgeImpl` 整段注释**（文件末尾约 50 行）

4. **核对 `_mapEvent`**：FRB v2 生成的枚举命名约定通常是 `PipelineEvent_<Variant>`（sealed class + 子类）。具体形状以 `frb_generated.dart` 实际输出为准；如果命名不同（如 `PipelineEventAsrPartial`），调 `_mapEvent` 的 switch 分支即可。

## 验证

```bash
flutter analyze                          # Dart 静态检查
flutter test                             # Dart 单测
flutter run -d <android-device>          # 真机跑（需先 build_android.sh）
```

## 常见坑

| 现象 | 原因 | 修法 |
|---|---|---|
| `frb_generated.dart` 找不到 | codegen 没跑或失败 | 重跑 `scripts/frb_codegen.sh`，看 stderr |
| 类型不匹配 `PipelineEvent_*` | FRB v2 minor 版本变了 enum 命名 | 看 `frb_generated.dart` 找实际类名，改 `_mapEvent` |
| Rust 函数没出现在 Dart 侧 | `api.rs` 改了但 `flutter_rust_bridge.yaml` 的 `rust_input` 不对 | 确认 yaml 里 `rust_input: crate::api` |
| 真机崩 `unsatisfied link error` | `libsherpa-onnx-c-api.so` 没打进 APK | 跑 `scripts/fetch_sherpa_android.sh --abi <abi>` |
| iOS 崩 `dyld: Library not loaded` | xcframework 没挂上 | 跑 `scripts/fetch_sherpa_ios.sh`，再 `cd ios && pod install` |

## 重生成 / 重置

```bash
rm lib/services/frb_generated.dart rust/src/frb_generated.rs
scripts/frb_codegen.sh
```

回退到 stub 实现：把上面"切到真实桥接"的两处编辑撤回（恢复成 `_StubBridgeImpl()`）。
