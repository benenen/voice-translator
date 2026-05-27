# 真机端到端冒烟测试手册

确认从录音 → 实时识别 → 终稿识别 → 翻译 → TTS 播放全链路在真机上跑通。

## 0. 前置环境清单

| 项 | 必需 | 说明 |
|---|---|---|
| Flutter SDK ≥ 3.22 | ✅ | `flutter --version` 验证 |
| Rust 1.93+ + cargo-ndk | ✅ | `cargo install cargo-ndk` |
| Android NDK 26+ + SDK 34+ | ✅ Android 端 | `ANDROID_NDK_HOME` 设置 |
| Xcode + iOS 13+ device/sim | ✅ iOS 端 | macOS 限定 |
| 真机或模拟器 | ✅ | 麦克风权限可授；推荐 RAM ≥ 6GB |

## 1. 下载模型（核心 ~1.07GB）

模型按 `models/<kind>/` 子目录存放。约定见 `rust/src/models.rs` 头部注释。

```
{model_root}/                          ← 默认: getApplicationDocumentsDirectory()/models/
├── vad/
│   └── silero_vad.onnx                  (~2MB)
├── asr_streamer/
│   ├── zh/                              (Chinese streaming Zipformer, ~70MB)
│   │   ├── encoder.onnx
│   │   ├── decoder.onnx
│   │   ├── joiner.onnx
│   │   └── tokens.txt
│   ├── en/                              (English, ~70MB)
│   │   └── ...
│   └── ja/...                           (按需扩展)
├── asr/                                 (Cohere Transcribe, ~200MB)
│   ├── encoder.onnx
│   ├── decoder.onnx
│   └── tokens.txt
├── asr_fallback/                        (SenseVoice, ~240MB, 可选)
│   ├── model.onnx
│   └── tokens.txt
├── punctuation/                         (ct-transformer, ~2MB)
│   └── model.onnx
├── tts/                                 (Supertonic 3, ~200MB)
│   ├── duration_predictor.int8.onnx
│   ├── text_encoder.int8.onnx
│   ├── vector_estimator.int8.onnx
│   ├── vocoder.int8.onnx
│   ├── tts.json
│   ├── unicode_indexer.bin
│   └── voice.bin
└── translate/                           (NLLB-200-distilled-600M INT8, ~600MB)
    ├── encoder_model.onnx
    ├── decoder_model.onnx
    ├── decoder_with_past_model.onnx     ← 含此文件自动启 KV cache (5-10x 加速)
    └── tokenizer.json
```

### 模型来源

| 模型 | 下载 |
|---|---|
| Silero-VAD | https://github.com/k2-fsa/sherpa-onnx/releases (silero-vad bundle) |
| Streaming Zipformer | sherpa-onnx release，按语言找 `sherpa-onnx-streaming-zipformer-{lang}-*` |
| Cohere Transcribe | sherpa-onnx release `sherpa-onnx-cohere-transcribe-*` |
| SenseVoice | sherpa-onnx release `sherpa-onnx-sense-voice-*` |
| Punctuation | sherpa-onnx release `sherpa-onnx-punct-ct-transformer-*` |
| Supertonic 3 | sherpa-onnx release `sherpa-onnx-supertonic-tts-multilingual-int8-*` |
| NLLB-200 | HuggingFace `facebook/nllb-200-distilled-600M` → `optimum-cli export onnx ... --task text2text-generation-with-past --opset 17`，再 `optimum-cli onnxruntime quantize --avx512` |

### SHA256 校验

模型下载后用 `sha256sum` 校验。完整 sha 列表跟 sherpa-onnx release 页一致，本仓库 `rust/src/models.rs` 的 `verify_sha256` 留了接入点（暂未填实际 hash 字符串）。

## 2. Rust 端独立冒烟（无需 Flutter）

每个真实引擎都有 `#[ignore]` 测试，需设环境变量指向模型目录后跑：

```bash
cd rust/

# VAD（需 silero_vad.onnx 路径）
SILERO_VAD_PATH=/path/to/silero_vad.onnx \
  cargo test --features real-asr vad::tests::real -- --ignored --nocapture

# Cohere ASR
COHERE_MODEL_DIR=/path/to/asr/ \
  cargo test --features real-asr asr_router::real_tests::cohere -- --ignored

# SenseVoice ASR
SENSEVOICE_MODEL_DIR=/path/to/asr_fallback/ \
  cargo test --features real-asr asr_router::real_tests::sensevoice -- --ignored

# Punctuation
PUNCT_MODEL_PATH=/path/to/punctuation/model.onnx \
  cargo test --features real-asr asr_router::real_tests::punctuation -- --ignored

# Supertonic TTS
SUPERTONIC_MODEL_DIR=/path/to/tts/ \
  cargo test --features real-tts tts::tests::supertonic -- --ignored --nocapture

# NLLB Translate
NLLB_MODEL_DIR=/path/to/translate/ \
  cargo test --features real-translate translate::tests::nllb -- --ignored --nocapture
```

**注意**：`cargo test --features real-*` 会触发 sherpa-onnx-sys build.rs 下载预编译静态库 (~50MB)，受网络影响。本地无网时设 `SHERPA_ONNX_LIB_DIR=/path/to/static/libs/` 直接指向已下好的目录。

## 3. Android 真机冒烟

```bash
# Step 1: 拉 sherpa-onnx prebuilt .so
scripts/fetch_sherpa_android.sh --abi arm64-v8a

# Step 2: 编译 + 安装 APK
scripts/build_android.sh
flutter install -d <device-id>

# Step 3: 推模型到设备
adb push models/ /sdcard/Android/data/com.example.voice_translator/files/models/

# Step 4: 启 App，看 logcat
adb logcat -s flutter:V VoiceTranslator:V
```

### 手测流程

| 步骤 | 期望 | 失败排查 |
|---|---|---|
| 启动 App | 主页加载 + 模型路径已识别 | `adb logcat` 找 "engine not initialized" |
| 点麦克风录音 | 麦克风权限弹窗（首次） | 设置→应用→权限 |
| 说"今天天气真不错" | **实时层**：黄色字逐字出 → 转白色已确认 | 看 PipelineEvent::AsrPartial 是否到达 |
| 静默 ≥ 500ms | **终稿层**：整句白色出，下方"翻译"区出英文 | VAD endpoint 没触发？查 vad_state |
| 翻译完成 | TTS 自动播放英文音频 | 静音键打开？音量足够？ |
| 切换语言到日语 | 设置页 → 切到 ja；重 init_engine | logcat 看 "Zipformer 未安装" |
| 切到粤语（yue） | 自动降到 SenseVoice 主，无 fallback | should_use_cohere("yue")=false |

### 性能基准（plan § 六.6 预算）

- 实时层延迟（chunk → UI 文字更新）：< 100ms
- 终稿层延迟（endpoint → 终稿文字）：< 1s
- 翻译延迟（NLLB greedy + KV cache）：< 2s（短句 ≤ 20 token）
- TTS 合成延迟：< 1.5s
- 端到端（说完到出声）：< 4s

用 logcat 时间戳测各阶段：

```bash
adb logcat -v time -s VoiceTranslator:V | grep -E "Partial|Final|Translation|Speech"
```

## 4. iOS 真机冒烟

```bash
# Step 1: 拉 sherpa-onnx xcframework
scripts/fetch_sherpa_ios.sh

# Step 2: 编辑 Podfile，取消注释 pod 'sherpa-onnx'

# Step 3: 编译 + 安装
scripts/build_ios.sh
# Xcode 打开 ios/Runner.xcworkspace 签名 + Run

# Step 4: 模型放到 App 沙盒
# Documents/models/  (用 iTunes File Sharing 或 ipa-load 工具)
```

Console 输出从 Xcode → Devices and Simulators → 真机 → Open Console 看。

## 5. 失败矩阵

| 现象 | 可能原因 | 修法 |
|---|---|---|
| init_engine 报 "VAD 模型缺失" | `silero_vad.onnx` 路径错 | `adb shell ls /sdcard/Android/data/.../models/vad/` |
| init_engine 报 "Zipformer 未安装" | 该语言子目录缺 | 实时层退回 stub，仍可用（仅没颜色动画）；要恢复需下载对应语言包 |
| init_engine 报 "Cohere ... failed" | encoder/decoder.onnx 缺或损坏 | 重新解压 sherpa Cohere 包 |
| init_engine 报 "tokenizer 缺少 \_\_yue_Hant\_\_" | NLLB tokenizer 跟语言码不匹配 | 改 `iso_to_flores` 把目标语言映射到 NLLB 实际支持的 FLORES 码 |
| 翻译卡顿 5+ 秒 | KV cache 没启 (decoder_with_past_model.onnx 缺) | 重新 optimum export 加 `--task text2text-generation-with-past` |
| TTS 播放有杂音 | sample_rate 与播放器不匹配 | 看 SpeechEvent.sampleRate（Supertonic 是 44.1kHz）|
| OOM 闪退 | 全模型同时加载超 RAM | 设备 RAM < 6GB 时不要加载 SenseVoice fallback |
| App 装上但崩在启动 | sherpa .so 没打进 APK | `unzip -l app-release.apk` 看 lib/arm64-v8a/ 下是否有 libsherpa-onnx-c-api.so |

## 6. 回归测试 checklist

| 测试 | 通过条件 |
|---|---|
| 默认 stub: `cargo test` | 22/22 ✅ |
| `cargo check --features real-asr,real-tts,real-translate` (DOCS_RS=1) | clean ✅ |
| `flutter analyze` | 0 errors |
| `flutter test` | dart 测试通过 |
| Android arm64 APK 装机启动 | 主页 1s 内显示 |
| Android 真机录音→翻译→TTS 一遍 | 端到端 < 4s |
| iOS 真机录音→翻译→TTS 一遍 | 端到端 < 4s |
| 模型缺失场景 (移走 vad/silero_vad.onnx) | App 给明确报错而非崩溃 |
| 切换语言（zh ↔ en ↔ ja ↔ yue） | 各语言都能识别 + 翻译 |
| 设置页修改 TTS 音色 + 语速 | 下次合成生效 |
