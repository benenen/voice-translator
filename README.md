# Voice Translator

Flutter + Rust 离线语音翻译 App — 完整骨架，模型推理 stub 占位。

详细架构见 [docs/plan/plan.md](docs/plan/plan.md)。

## 当前状态

- ✅ Rust 后端 10 个模块（vad / asr_router / asr_sliding / translate / tts / pipeline / models / audio / api / lib）
- ✅ `cargo test` 19/19 通过
- ✅ Flutter UI 骨架（pages / widgets / providers / services / models）
- ✅ Android build.gradle + cargo-ndk 编译 hook
- ✅ iOS Podfile 占位
- ✅ FRB v2 配置（`flutter_rust_bridge.yaml`）
- ⏳ sherpa-onnx / tract-onnx / NLLB 真实推理 — 全部用 stub 占位，feature flag `--features real-*` 启用

## 项目结构

```
voice_translator/
├── docs/plan/plan.md               # 完整开发计划（架构 / 决策 / 时间线）
├── rust/                           # Rust 后端
│   ├── Cargo.toml                  # feature flag: real-asr / real-tts / real-translate
│   ├── build.rs
│   └── src/
│       ├── lib.rs                  # 模块入口
│       ├── api.rs                  # FRB 暴露给 Dart 的接口
│       ├── audio.rs                # 环形缓冲 + WAV 编解码
│       ├── vad.rs                  # Silero-VAD（stub 用能量阈值近似）
│       ├── asr_sliding.rs          # 双层 ASR（实时 Zipformer + 终稿 endpoint）+ LCS 稳定性
│       ├── asr_router.rs           # 终稿层路由 Cohere↔SenseVoice
│       ├── translate.rs            # NLLB-200 翻译（含 LRU 缓存）
│       ├── tts.rs                  # Supertonic 3 TTS
│       ├── pipeline.rs             # 整链编排
│       └── models.rs               # 模型路径 + SHA256 校验
├── lib/                            # Flutter UI (Dart)
│   ├── main.dart
│   ├── app.dart
│   ├── pages/{home,settings}_page.dart
│   ├── widgets/{mic_button,transcript_view,translation_view,language_selector}.dart
│   ├── providers/translation_provider.dart  # Riverpod 状态
│   ├── services/bridge.dart        # FRB 桥接封装
│   └── models/languages.dart
├── android/
│   ├── build.gradle / settings.gradle
│   └── app/build.gradle            # cargo-ndk 自动编译
├── ios/Podfile                     # 占位，待 Xcode 工程
├── assets/models/                  # 模型目录占位（首次启动下载）
├── pubspec.yaml
└── flutter_rust_bridge.yaml
```

## 快速验证（无 Flutter 环境也能跑）

```bash
cd rust/
cargo test               # 19 个单测全过
cargo check              # 编译验证
```

## 后续如何把 stub 替换为真实推理

### 1. 接入 sherpa-onnx（VAD / ASR / TTS）

```bash
# 启 real-asr feature 时 sherpa-onnx 被引入
cd rust/
cargo build --features real-asr,real-tts --release
```

文件中 `#[cfg(feature = "real-asr")]` 块标了 TODO，照 sherpa-onnx Rust 文档填即可：
- `vad.rs` — `VoiceActivityDetector`
- `asr_sliding.rs` — `OnlineRecognizer` (Zipformer)
- `asr_router.rs` — `OfflineRecognizer` (Cohere / SenseVoice)
- `tts.rs` — `OfflineTts` (Supertonic 3)

### 2. 接入 NLLB-200

```bash
# Python 端导出 ONNX
pip install optimum onnx onnxruntime
optimum-cli export onnx --model facebook/nllb-200-distilled-600M \
    --task text2text-generation-with-past --device cpu nllb-onnx/
optimum-cli onnxruntime quantize --avx512 --onnx_model nllb-onnx/

# Rust 端启用
cargo build --features real-translate
```

`translate.rs` 中 `NllbTranslator::new` 待填，照 plan § 4.2 实现 encoder + 自回归 decoder + KV cache。

> ⚠️ **必先在桌面端冒烟测试** `tract-onnx` 能加载 NLLB encoder/decoder。如不支持某些 op，切到 `ort` crate（plan § 六.3）。

### 3. 装 Flutter + 跑通 FRB codegen

```bash
# 装 Flutter SDK（约 1-2GB）
# https://docs.flutter.dev/get-started/install

flutter pub get
cargo install flutter_rust_bridge_codegen
flutter_rust_bridge_codegen generate

# 生成 lib/services/frb_generated.dart 后，把 bridge.dart 里所有 _stub* 调用
# 替换为 frb 生成的函数即可
```

### 4. 真机/模拟器跑

```bash
# Android
cd rust/
cargo install cargo-ndk
rustup target add aarch64-linux-android
cd ../ && flutter run -d <device>
```

## Feature Flags

| feature | 启用内容 | 触发模型依赖 |
|---|---|---|
| (默认) | 全 stub，cargo check 1 分钟内通过 | 无 |
| `real-asr` | sherpa-onnx ASR/VAD | VAD + Zipformer + Cohere/SenseVoice |
| `real-tts` | sherpa-onnx TTS | Supertonic 3 |
| `real-translate` | tract-onnx + tokenizers | NLLB-200 |
| `real-frb` | flutter_rust_bridge v2 | 配 FRB codegen 工具链 |
| `real-all` | 上面全开 | 全部模型 |

## 参考

- [docs/plan/plan.md](docs/plan/plan.md) — 完整开发大纲（架构 / 决策 / 时间线 / 注意事项）
- [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx)
- [NLLB-200](https://huggingface.co/facebook/nllb-200-distilled-600M)
- [flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge)
