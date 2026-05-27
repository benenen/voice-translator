# Flutter + Rust 离线语音翻译 App 开发大纲

> **项目概述**: Flutter UI + Rust 后端，完全离线的语音翻译工具。ASR 识别 → 翻译 → TTS 合成，全部在本地运行。

---

## 一、项目结构

```
voice_translator/
├── lib/                              # Flutter UI (Dart)
│   ├── main.dart                     # 入口
│   ├── app.dart                      # MaterialApp + 路由
│   ├── pages/
│   │   ├── home_page.dart            # 主页：录音按钮 + 显示面板
│   │   └── settings_page.dart        # 设置：语言对 / 模型下载 / 音色选择
│   ├── widgets/
│   │   ├── mic_button.dart           # 录音按钮（长按/点击）
│   │   ├── transcript_view.dart      # 识别文本显示
│   │   ├── translation_view.dart     # 翻译结果显示
│   │   └── language_selector.dart    # 语言选择器
│   ├── providers/
│   │   └── translation_provider.dart # 全局状态管理（riverpod / provider）
│   ├── services/
│   │   └── bridge.dart               # flutter_rust_bridge 调用封装
│   └── models/
│       └── languages.dart            # 语言枚举 + 配置
│
├── rust/                             # Rust 后端
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs                    # 库入口
│       ├── api.rs                    # flutter_rust_bridge 暴露的 API
│       ├── asr_sliding.rs            # 双层 ASR: 实时层 Zipformer 滑窗 + 终稿层 endpoint 触发
│       ├── asr_router.rs             # 终稿层路由: Cohere → SenseVoice 降级
│       ├── vad.rs                    # VAD 引擎（sherpa-onnx VoiceActivityDetector）
│       ├── tts.rs                    # TTS 引擎（sherpa-onnx OfflineTts + Supertonic）
│       ├── translate.rs              # 翻译引擎（tract-onnx NLLB-200）
│       ├── pipeline.rs               # 完整流程编排（VAD→ASR→翻译→TTS）
│       ├── models.rs                 # 模型文件路径 / 下载校验
│       └── audio.rs                  # WAV 编解码 + 环形缓冲区
│
├── assets/
│   └── models/                       # 模型文件（git-lfs 或首次下载）
│       ├── vad/                      # Silero-VAD (~2MB)
│       ├── asr/                      # Cohere Transcribe (~200MB)
│       ├── asr_fallback/             # SenseVoice 备用 (~240MB)
│       ├── punctuation/              # 标点恢复 (~2MB)
│       ├── tts/                      # Supertonic 3 (~200MB)
│       └── translate/                # NLLB-200-distilled-600M ONNX (~600MB 量化)
│
├── android/
│   └── app/build.gradle              # 配置 cargo-ndk 交叉编译
├── ios/                              # iOS 交叉编译配置（后续）
├── pubspec.yaml
├── flutter_rust_bridge.yaml          # FRB codegen 配置
└── build.rs                          # cargo 构建脚本
```

---

## 二、技术栈

| 层 | 组件 | 用途 |
|----|------|------|
| **UI** | Flutter 3.x + Riverpod | 跨平台 UI + 状态管理 |
| **FFI 桥** | flutter_rust_bridge v2 | 自动生成 Dart ↔ Rust 绑定 |
| **ASR 实时层** | sherpa-onnx Streaming Zipformer (~70MB/语言) | 流式 chunk 推理，驱动滑窗稳定性分析 / 颜色标记 |
| **ASR 终稿层** | sherpa-onnx 1.13 + Cohere Transcribe (~200MB) | VAD endpoint 触发，整句一次性高精度识别，14 语言 |
| **ASR 降级** | sherpa-onnx SenseVoice (~240MB) | Cohere 不支持的语言 (粤语等) 或推理异常时替换终稿层 |
| **VAD** | sherpa-onnx Silero-VAD | 语音活动检测 + endpoint 检测，触发终稿层 |
| **TTS** | sherpa-onnx + Supertonic 3 | 31 语言离线语音合成，44.1kHz |
| **翻译** | tract-onnx 0.21 + NLLB-200-distilled-600M | 单模型覆盖 200 语言任意互译 (量化后 ~600MB) |
| **音频** | flutter_sound + just_audio | 录音 + 播放 |
| **构建** | cargo-ndk / cargo-xcode | Android/iOS 交叉编译 |

---

## 三、实现阶段（6 个阶段）

### 阶段 1：项目脚手架

#### 1.1 Flutter 项目初始化
- `flutter create voice_translator`
- 添加依赖：`flutter_rust_bridge`, `flutter_riverpod`, `flutter_sound`, `just_audio`, `path_provider`
- 配置 `flutter_rust_bridge.yaml`

#### 1.2 Rust crate 初始化
- `cargo init rust/ --lib`
- 添加依赖：`sherpa-onnx = "1.13"`, `tract-onnx = "0.21"`
- 配置 Cargo.toml 的 `[lib] crate-type = ["cdylib", "staticlib"]`

#### 1.3 FRB codegen 跑通
- `flutter_rust_bridge_codegen generate`
- 验证 Dart 侧能调 Rust 侧 `pub fn greet(name: String) -> String`
- 构建 `flutter run` 确认 FFI 链路通

**可交付物**：空的 Flutter 应用，Rust ↔ Dart FFI 链路验证通过

---

### 阶段 2：音频采集 + VAD

#### 2.1 Rust 侧 VAD 引擎
- 实现 `VadEngine::new(model_path)` → 初始化 Silero-VAD
- 实现 `VadEngine::process(samples: &[f32]) → Option<Vec<f32>>`
  - 检测语音起始/结束
  - 返回完整的语音片段
- 实现 `CircularBuffer` 管理环形缓冲区

#### 2.2 Dart 侧录音
- 用 `flutter_sound` 打开音频流（16kHz, 16bit, mono）
- 将 PCM 数据通过 FRB 传给 Rust VAD 处理
- 实时显示录音波形/VAD 状态

#### 2.3 音频播放
- 用 `just_audio` 或 `audioplayers` 播放 TTS 输出的 WAV

**可交付物**：录音→VAD 检测→静音切句，Dart 侧显示语音片段

---

### 阶段 3：ASR 语音识别（滑动窗口 + 纠错 + 标点）

#### 3.0 核心架构

**双层 ASR 方案** — 实时反馈 + 整句终稿由两个模型分工：

| 层 | 模型 | 触发条件 | 用途 |
|---|---|---|---|
| **实时层** | Streaming Zipformer (~70MB, 流式增量推理) | 每 chunk (~32-100ms) 到达即推 | 滑窗稳定性分析 / 颜色标记 / 纠错动画 |
| **终稿层** | Cohere Transcribe (非流式, ~200MB) | **VAD endpoint** (静默 ≥ 500ms) | 整句一次性识别，作为翻译 / TTS 输入 |
| **降级层** | SenseVoice (~240MB) | Cohere 不支持的语言 / 推理异常 | 替换终稿层 |

> **为什么不用 Cohere 直接做滑窗？** Cohere Transcribe 是非流式 encoder-decoder，每次推理需对整窗音频完整 forward。若窗口 2s + stride 400ms，等于每秒 2.5 次完整推理 × 200MB RSS — 移动设备发热/续航会爆。Streaming Zipformer 专为流式增量推理设计，CPU 占用低一个数量级；让它负责"边说边出字"，Cohere 只在每句结束时跑一次，保证最终精度。

**与 VAD 的耦合（关键，不要漏）**：

```
VAD 状态:  静默 → 语音 ─────────────────────── → endpoint(静默≥500ms) → 静默
                  ↓                                ↓
实时层:           Zipformer 流式 chunk 推理         (停止推理)
                  ↓                                ↓
环形缓冲:         累积整句音频                       送给终稿层
                  ↓                                ↓
滑窗稳定性:       逐字白/黄颜色推进                  commit & reset
                                                  (清空 buffer/历史/纠错记录)
                                                  ↓
终稿层:                                            Cohere 整句识别 → 翻译 → TTS
```

- VAD 检测到 **语音起始** → 实时层开始接 chunk，环形缓冲开始累积整句。
- VAD 持续 **语音** → 每 chunk 触发 Zipformer 增量推理，滑窗稳定性分析驱动 UI 颜色。
- VAD 检测到 **endpoint** → 触发终稿层对整句跑一次 Cohere → 输出送翻译 / TTS。
- 终稿完成后 **commit & reset**：重置 Zipformer 流式状态、清空 utterance_buf、清空稳定性历史、清空纠错记录，准备下一句。**不 reset 会导致跨句污染（旧句残留进新句的稳定性投票）**。

```
时间 →

Audio:  [____今天天气真____]          ← 实时层窗口1 (Zipformer)
             [____今天天气真不错____]  ← 实时层窗口2 (Zipformer)
                    [____今天天气真不错啊____]  ← 实时层窗口3 (Zipformer)
                                              ↓ VAD endpoint
                    [整句音频送 Cohere 终稿]    ← 一次性高精度识别 (~3s 整句)
                                              ↓
                                          翻译 → TTS 播放
```

**三大核心能力**：

| 能力 | 原理 | 效果 |
|------|------|------|
| **低延迟** | 实时层 chunk 级响应 (~32-100ms)，边说边出字 | 说完一句 ~0.5-1s 内显示初稿 |
| **纠错** | 实时层滑窗投票 + 终稿层全句覆写 | 实时显示纠错动画；endpoint 出最终版（精度更高） |
| **稳定性** | 实时层跨窗口 LCS 对齐投票 + endpoint commit | 白色 = 已稳定，黄色 = 待定；commit 后整句固化 |

**架构分层**：

```
┌────────────────────────────────────────────────────┐
│  Dart UI                                            │
│  ┌──────────────────────────────────────────────┐   │
│  │ TranscriptView (RichText)                    │   │
│  │  白色 = 已确认  黄色 = 临时  灰色 = 已提交   │   │
│  └──────────────────────────────────────────────┘   │
├──────────── flutter_rust_bridge (Stream) ──────────┤
│  Rust 后端                                          │
│  ┌──────────────────────────────────────────────┐   │
│  │ SlidingWindowAsr                             │   │
│  │  ├─ VAD (Silero) ───────── endpoint 检测     │   │
│  │  ├─ 实时层: OnlineRecognizer (Zipformer)     │   │
│  │  │   ├─ stream chunk → 增量推理              │   │
│  │  │   ├─ 稳定性投票 (LCS 对齐, 最近 5 帧)     │   │
│  │  │   ├─ 纠错检测 (LCS-based)                 │   │
│  │  │   └─ 滑窗结果 → Stream → Dart UI          │   │
│  │  ├─ 整句音频缓冲 (utterance_buf)             │   │
│  │  └─ 终稿层 Router: Cohere ↔ SenseVoice       │   │
│  │      ├─ 14 语言 → Cohere (内置标点)          │   │
│  │      ├─ 其他 → SenseVoice + Punctuation      │   │
│  │      └─ final_text → 翻译 / TTS              │   │
│  └──────────────────────────────────────────────┘   │
└────────────────────────────────────────────────────┘
```

#### 3.1 滑动窗口引擎

```rust
// rust/src/asr_sliding.rs

pub struct SlidingWindowAsr {
    // ─── 实时层 (流式 Zipformer) ───
    streamer: OnlineRecognizer,             // sherpa-onnx Streaming Zipformer
    stream: OnlineStream,                   // 当前句的流式状态

    // ─── 终稿层 (Cohere / SenseVoice) ───
    finalizer_primary: OfflineRecognizer,   // Cohere Transcribe (内置标点)
    finalizer_fallback: Option<OfflineRecognizer>, // SenseVoice
    punct: Option<OfflinePunctuation>,      // 标点恢复 (SenseVoice 路径用)

    // ─── VAD ───
    vad: VadEngine,                         // Silero-VAD，提供 endpoint 信号

    // ─── 参数 ───
    sample_rate: u32,                       // 16000
    history_size: usize,                    // 稳定性投票窗口数 (默认 5)

    // ─── 整句音频缓冲 (给终稿层使用) ───
    utterance_buf: Vec<f32>,

    // ─── 稳定性追踪 (仅实时层) ───
    result_history: VecDeque<String>,       // 最近 N 次实时识别结果
    stable_prefix: String,                  // 已确认不变的文字
    tentative_suffix: String,               // 临时文字
    corrections: Vec<Correction>,           // 纠错记录
}

pub enum WindowEvent {
    /// 实时层增量结果：Zipformer chunk 推理后触发，驱动颜色标记
    Partial(WindowResult),
    /// 终稿层最终结果：VAD endpoint 触发，整句一次性识别
    Final(FinalResult),
}

pub struct FinalResult {
    pub text: String,           // Cohere/SenseVoice 输出 (含标点)
    pub model: AsrBackend,      // 哪个引擎给出的
    pub utterance_ms: u32,      // 整句时长
}

/// 调度：每次音频 chunk 到达时调用 (建议 32-100ms / chunk)
impl SlidingWindowAsr {
    pub fn on_audio(&mut self, chunk: &[f32]) -> Vec<WindowEvent> {
        let mut events = vec![];

        // 1. VAD 检测语音/静默 + endpoint
        let vad_state = self.vad.process(chunk);

        // 2. 完全静默 且 当前没在录句子 → 跳过 (省 CPU)
        if vad_state == VadState::Silence && self.utterance_buf.is_empty() {
            return events;
        }

        // 3. 整句音频累积 (给终稿层)
        self.utterance_buf.extend_from_slice(chunk);

        // 4. 实时层：Zipformer 增量推理
        self.stream.accept_waveform(self.sample_rate, chunk);
        while self.streamer.is_ready(&self.stream) {
            self.streamer.decode_stream(&mut self.stream);
        }
        let partial_text = self.streamer.get_result(&self.stream).text;
        let partial = self.analyze_stability(&partial_text);
        events.push(WindowEvent::Partial(partial));

        // 5. VAD endpoint → 终稿层一次性识别整句
        if vad_state == VadState::Endpoint {
            let final_result = self.finalize_utterance();
            events.push(WindowEvent::Final(final_result));
            self.commit_and_reset();  // 关键！清空所有跨句状态
        }

        events
    }

    /// VAD endpoint 触发：整句送 Cohere，失败降级 SenseVoice
    fn finalize_utterance(&self) -> FinalResult {
        let audio = &self.utterance_buf;
        let ms = (audio.len() as f32 / self.sample_rate as f32 * 1000.0) as u32;

        // 优先 Cohere (内置标点)
        let text = run_offline(&self.finalizer_primary, audio, self.sample_rate);
        if !text.trim().is_empty() {
            return FinalResult {
                text, model: AsrBackend::CohereTranscribe, utterance_ms: ms,
            };
        }

        // 降级 SenseVoice + 补标点
        if let Some(sv) = &self.finalizer_fallback {
            let raw = run_offline(sv, audio, self.sample_rate);
            let text = self.punct.as_ref()
                .map(|p| p.add_punctuation(&raw))
                .unwrap_or(raw);
            return FinalResult {
                text, model: AsrBackend::SenseVoice, utterance_ms: ms,
            };
        }

        FinalResult {
            text: String::new(), model: AsrBackend::CohereTranscribe, utterance_ms: ms,
        }
    }

    /// 一句话结束后清理：流式状态 / 缓冲 / 稳定性历史 / 纠错记录全部 reset
    /// 缺这一步会让旧句残留进新句的滑窗投票，UI 一片黄
    fn commit_and_reset(&mut self) {
        self.streamer.reset(&mut self.stream);
        self.utterance_buf.clear();
        self.result_history.clear();
        self.stable_prefix.clear();
        self.tentative_suffix.clear();
        self.corrections.clear();
    }
}
```

#### 3.2 稳定性分析与颜色标记

核心逻辑：**跨窗口对比 → 逐字投票 → 确认边界 → 两种颜色**

```
窗口序列 (实际场景):

T1: "今田天气真"                        ← 误识别 "田"
T2: "今天天气真"                        ← 纠错: "田"→"天"
T3: "今天天气真不错"                    ← 延伸
T4: "今天天气真不错啊"                  ← 延伸
T5: "今天天气真不错啊"                  ← 窗口稳定

逐字稳定度投票 (最近5帧):

        今  天  天  气  真  不  错  啊
T1:     ✅  ❌                          ← 位置1纠正
T2:     ✅  ✅  ✅  
T3:     ✅  ✅  ✅  ✅  ✅  
T4:     ✅  ✅  ✅  ✅  ✅  ✅
T5:     ✅  ✅  ✅  ✅  ✅  ✅  ✅  ✅

稳定分:  5   4   4   4   4   3   2   1
                 ↑                    ↑
            stable_len = 5      黄色(临时)
```

```rust
fn analyze_stability(&mut self, new_text: &str) -> WindowResult {
    // 1. 追加到历史队列(最多保留5帧)
    self.result_history.push_back(/* new_text */);
    while self.result_history.len() > 5 { self.result_history.pop_front(); }

    // 2. 逐字稳定度投票
    //    (最长公共子序列对齐)
    let stability = self.vote_word_stability();

    // 3. 分割: 稳定分 ≥ 3 → 确认, < 3 → 临时
    let (stable, tentative) = stability.split_at(3);

    // 4. 检测纠错: 新的稳定前缀和上次不一致 → 模型修正了误识别
    if let Some(c) = detect_correction(&self.stable_prefix, &stable) {
        self.corrections.push(c);
    }

    self.stable_prefix = stable;
    self.tentative_suffix = tentative;

    WindowResult {
        full_text: format!("{}{}", &self.stable_prefix, &self.tentative_suffix),
        stable_len: self.stable_prefix.chars().count(),
        corrections: self.corrections.clone(),
    }
}

pub struct WindowResult {
    pub full_text: String,        // "今天天气真不错啊"
    pub stable_len: usize,        // 5 → 前5个字已确认
    pub corrections: Vec<Correction>,
}
```

#### 3.3 纠错算法（LCS 对齐）

> 与 3.2 投票算法保持一致，**统一用最长公共子序列 (LCS) 对齐**，不要用纯前缀匹配。
> 纯前缀法在 "中间插入" 场景会误报纠错：`old="今天气真"` vs `new="今天天气真"`，公共前缀只到 "今天"，前缀法会错认为 "气真" 被改写成 "天气真"；而 LCS 看到 old 完整保留在 new 中 → 正确判定为延伸。

```
判定逻辑:
  LCS(old, new) == old.len()  →  old 完整保留 → 仅是延伸 / 中间插入，不发 Correction
  LCS(old, new) <  old.len()  →  old 中有字符被推翻 → 发 Correction
```

```rust
fn detect_correction(old: &str, new: &str) -> Option<Correction> {
    if old.is_empty() || new.is_empty() { return None; }

    let old_chars: Vec<char> = old.chars().collect();
    let new_chars: Vec<char> = new.chars().collect();

    // LCS 长度
    let lcs_len = lcs_length(&old_chars, &new_chars);

    // old 完整出现在 new 中 → 延伸 / 中间插入，不算纠错
    if lcs_len == old_chars.len() {
        return None;
    }

    // 否则 old 中有字符被推翻 → 用 DP 回溯找出 (保留前缀长度, 被改写段, 替换段)
    let (kept_prefix_len, old_replaced, new_replaced) =
        lcs_alignment(&old_chars, &new_chars);

    Some(Correction {
        old_text: old_replaced,
        new_text: new_replaced,
        position: kept_prefix_len,
    })
}

/// 标准 LCS 长度 DP，O(n·m)；ASR 短文本 (<200 字) 完全可接受
fn lcs_length(a: &[char], b: &[char]) -> usize {
    let (n, m) = (a.len(), b.len());
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in 0..n {
        for j in 0..m {
            dp[i + 1][j + 1] = if a[i] == b[j] {
                dp[i][j] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    dp[n][m]
}

/// LCS DP 回溯：返回 (双方共同的最长前缀长度, old 被替换段, new 替换段)
/// 用 LCS 表 + 从右下回溯，提取首个 mismatch 的窗口
fn lcs_alignment(a: &[char], b: &[char]) -> (usize, String, String) {
    // 实现略 — 标准 LCS 回溯，找到首个不匹配点切出两侧差异段
    // 提示：先用 LCS DP 找出对齐表，再从 [0, 0] 向前扫到首个分歧
    unimplemented!()
}
```

纠错与延伸的区别（修订版，统一用 LCS）：

| 场景 | `old` | `new` | LCS == old.len() ? | 行为 |
|------|-------|-------|------|------|
| 纯延伸 | "今天天气真" | "今天天气真不错" | ✓ (5 == 5) | 追加，颜色推进 |
| 中间插入 | "今天气真" | "今天**天**气真" | ✓ (4 == 4) | 视为延伸，**不报纠错**（前缀法会误报，LCS 不会） |
| 字符替换 | "今**田**天气真" | "今**天**天气真" | ✗ (4 < 5) | 推翻 "田"→"天"，发 Correction |
| 删除 | "今天**天**气真" | "今天气真" | ✗ (4 < 5) | 推翻 "天"，发 Correction |

#### 3.4 终稿层路由（Cohere ↔ SenseVoice）

> 注：实时层始终是 Streaming Zipformer，本节只描述 **VAD endpoint 触发的终稿层** 选择。

```rust
// rust/src/asr_router.rs

pub enum AsrBackend {
    CohereTranscribe,
    SenseVoice,
}

/// 整句音频走离线推理 (Cohere 或 SenseVoice)
fn run_offline(recognizer: &OfflineRecognizer, audio: &[f32], sr: u32) -> String {
    let mut stream = OfflineStream::new(recognizer);
    stream.accept_waveform(sr, audio);
    stream.input_finished();
    recognizer.decode_stream(&mut stream).text
}
```

语言代码映射：

```rust
pub const COHERE_LANGS: [&str; 14] = [
    "en","fr","de","it","es","pt","el","nl","pl",
    "zh","ja","ko","vi","ar",
];

pub fn should_use_cohere(lang: &str) -> bool {
    COHERE_LANGS.contains(&lang)
}
```

终稿层降级规则：

| 场景 | 终稿层选择 |
|------|------|
| 源语言在 Cohere 14 语种内 | **Cohere Transcribe** |
| 源语言不在 14 语种内（粤语/泰语/吴语等） | **SenseVoice + 标点恢复** |
| Cohere 返回空文本（OOM/模型异常） | **运行时降级 SenseVoice** |
| SenseVoice 也不支持 | 提示用户不支持该语言 |

> 实时层 Zipformer 按语言加载 (中/英/日/...)，与终稿层独立选择。Zipformer 未覆盖的小语种则禁用实时层，仅 endpoint 后出终稿文字（用户体验略卡，但仍可用）。

#### 3.5 标点符号处理

| ASR 引擎 | 标点方案 | 配置 |
|----------|---------|------|
| **Cohere Transcribe** | ✅ 内置 `enable_punctuation: true` | 开箱即用 |
| **SenseVoice (备用)** | 额外 `OfflinePunctuation` 模型 (~2MB) | 需单独加载 |

```rust
// 标点恢复 (仅 SenseVoice 路径需要)
pub struct PunctuationRestorer {
    punct: Option<OfflinePunctuation>,
}

impl PunctuationRestorer {
    pub fn restore(&self, text: &str) -> String {
        match &self.punct {
            Some(p) => p.add_punctuation(text),
            None => text.to_string(),
        }
    }
}
```

效果：

| 输入 | 加标点后 |
|------|---------|
| `今天天气真不错` | `今天天气真不错。` |
| `你好请问去车站怎么走` | `你好，请问去车站怎么走？` |
| `我要两个苹果一个香蕉` | `我要两个苹果，一个香蕉。` |

> 标点对翻译质量影响明显。NLLB / MarianMT 这类 NMT 模型在无标点输入时断句错误率高 30%+。

#### 3.6 Dart 侧渲染

```dart
class TranscriptView extends StatelessWidget {
  final String fullText;
  final int stableLen;

  @override
  Widget build(BuildContext context) {
    final stable = fullText.substring(0, stableLen.clamp(0, fullText.length));
    final tentative = fullText.substring(stableLen.clamp(0, fullText.length));

    return RichText(
      text: TextSpan(
        children: [
          TextSpan(text: stable, style: TextStyle(color: Colors.white)),
          TextSpan(text: tentative, style: TextStyle(color: Colors.yellow, fontStyle: FontStyle.italic)),
        ],
      ),
    );
  }
}
```

| 状态 | 颜色 | 字体 | 条件 |
|------|------|------|------|
| **确认** | `Colors.white` | 正常 | 5 帧中出现 ≥ 3 次 |
| **临时** | `Colors.yellow` | 斜体 | 出现 < 3 次 |
| **纠错** | 闪红 → 白 | — | Correction 事件触发 |

完整用户体验序列：

```
用户说话: "今天天气真不错"

T1:  今田天气真             ← 黄色，全临时
T2:  今天天气真              ← 静默修正 "田"→"天"，前5字变白
T3:  今天天气真不错          ← "不错" 黄色
T4:  今天天气真不错啊        ← "啊" 黄色
T5:  今天天气真不错啊        ← 全部白色，确认完成
```

**不需要用户手动操作** — 滑动窗口自然带来纠错能力。

**可交付物**：录音 → 滑动窗口 ASR → 稳定性分析 → 白色确认文字 + 黄色临时文字 + 自动纠错 + 降级备用引擎

---

### 阶段 4：翻译引擎（NLLB-200）

#### 4.0 模型选型

**NLLB-200-distilled-600M**（Meta, 2022）— 单模型覆盖 200 种语言、任意两两互译。

| 对比 | NLLB-200-distilled-600M | MarianMT (OPUS-MT) |
|---|---|---|
| **模型数** | 1 个 | 每语言对一个 (14×14 ≈ 180+) |
| **量化后大小** | ~600MB | 单对 ~100MB，全集数 GB |
| **任意方向** | ✅ 零样本 (200×199) | ❌ 没训过的对需经英语 pivot |
| **低资源语言** | ✅ 粤/泰/藏等专门训过 | ⚠️ 多数对没有模型 |
| **推理 RAM** | ~600-800MB RSS | ~200-300MB RSS |
| **Tokenizer** | SentencePiece + 语言 token (`__zho_Hans__`) | 普通 SentencePiece |

选 NLLB 的根本原因：ASR 已覆盖 14+ 语言 × 多目标 = 翻译方向爆炸，MarianMT 的"每对一模型"在离线分发上根本走不通。

#### 4.1 获取/转换 NLLB 模型

- 下载 HuggingFace `facebook/nllb-200-distilled-600M`
- 用 `optimum-cli export onnx` 导出（注意 encoder/decoder 分离，与生成循环配合）：
  ```bash
  optimum-cli export onnx --model facebook/nllb-200-distilled-600M \
      --task text2text-generation-with-past \
      --device cpu nllb-onnx/
  ```
- 量化 FP32 → INT8（dynamic quantization）：
  ```bash
  optimum-cli onnxruntime quantize --avx512 --onnx_model nllb-onnx/
  ```
- 验证输入/输出 shape：`input_ids` / `attention_mask` / `decoder_input_ids` / `past_key_values`
- 备选：用社区已转换好的 ONNX（搜 `nllb-200-distilled-600M-onnx`）

#### 4.2 Rust 侧翻译引擎

**Tokenizer（关键决策：用 `tokenizers` crate，不要重新实现）**：

```toml
[dependencies]
tokenizers = "0.20"   # HuggingFace 官方 Rust 实现，生产可用
tract-onnx = "0.21"
```

```rust
use tokenizers::Tokenizer;

pub struct Translator {
    encoder: TypedModel,                    // tract-onnx
    decoder: TypedModel,                    // 带 KV cache 的自回归 decoder
    tokenizer: Tokenizer,                   // 加载 tokenizer.json
}

impl Translator {
    /// NLLB 语言代码用 FLORES-200 格式: "zho_Hans" / "eng_Latn" / "yue_Hant"
    pub fn translate(&self, text: &str, src: &str, tgt: &str) -> String {
        // 1. 编码：在文本前加 src 语言 token
        let src_token = format!("__{src}__");
        let encoded = self.tokenizer.encode(format!("{src_token} {text}"), true).unwrap();
        let input_ids: Vec<i64> = encoded.get_ids().iter().map(|&x| x as i64).collect();

        // 2. encoder forward 一次
        let enc_hidden = self.run_encoder(&input_ids);

        // 3. decoder 自回归生成 — 强制首 token 为目标语言: __eng_Latn__
        let tgt_bos = self.tokenizer.token_to_id(&format!("__{tgt}__")).unwrap();
        let mut generated = vec![tgt_bos as i64];
        let mut past_kv: Option<PastKv> = None;

        loop {
            let (logits, new_kv) = self.run_decoder_step(&enc_hidden, &generated, past_kv);
            let next = argmax(&logits);
            if next == EOS_ID || generated.len() > 256 { break; }
            generated.push(next);
            past_kv = Some(new_kv);
        }

        // 4. decode 跳过首个语言 token
        self.tokenizer.decode(&generated[1..].iter().map(|&x| x as u32).collect::<Vec<_>>(), true).unwrap()
    }
}
```

> **不要自己移植 SentencePiece**。`tokenizers` crate 直接 `from_file("tokenizer.json")` 即可，含 NLLB 所有特殊 token、language token、normalizer、pretokenizer，开箱即用。

**FLORES-200 语言代码映射**（NLLB 不用 ISO-639 简码）：

```rust
pub fn iso_to_flores(lang: &str) -> &'static str {
    match lang {
        "en" => "eng_Latn", "zh" => "zho_Hans", "ja" => "jpn_Jpan",
        "ko" => "kor_Hang", "fr" => "fra_Latn", "de" => "deu_Latn",
        "es" => "spa_Latn", "it" => "ita_Latn", "pt" => "por_Latn",
        "ru" => "rus_Cyrl", "ar" => "arb_Arab", "vi" => "vie_Latn",
        "th" => "tha_Thai", "yue" => "yue_Hant",  // 粤语
        // ... 200 个全表见 NLLB 仓库
        _ => "eng_Latn",
    }
}
```

#### 4.3 翻译性能优化

- **模型量化**：FP32 → INT8（dynamic quantization），体积 1.2GB → ~600MB，速度提升 1.5-2x
- **KV cache**：decoder 自回归生成时复用 past_key_values，**不开 KV cache 性能会差 5-10x**
- **Beam search vs Greedy**：手机上用 greedy 即可（quality 略降但延迟显著降）；可选 num_beams=2 平衡
- **缓存常见短语**：LRU 缓存近期 N 条翻译（key = `(src, tgt, hash(text))`）
- **长句分段**：>200 token 按句号切分，逐段翻译并拼接
- **线程**：tract 的 `num_threads = 4`，与 ASR/TTS 错峰（ASR 终稿完成才启动翻译）

#### 4.4 tract-onnx 兼容性预案

NLLB 用了一些较新的 ONNX op，**强烈建议先验证 tract 能跑通**：

```bash
cd rust/
cargo run --example translate_smoke -- nllb-onnx/encoder_model.onnx
```

若 tract 不支持某些 op（如较新的 attention 融合）：
- **方案 A**：导出时降低 opset（如 `--opset 14`）
- **方案 B**：切换到 `ort` crate（绑定 onnxruntime C++，兼容性更好，但 .so 体积 +15MB）

**可交付物**：ASR 文本 → NLLB-200 离线翻译 (200 语言任意方向) → 显示翻译结果

---

### 阶段 5：TTS 语音合成

#### 5.1 Rust 侧 TTS 引擎（Supertonic 3）
- 实现 `TtsEngine::new_supertonic(model_dir)` 加载 Supertonic 3：
  - `duration_predictor.int8.onnx`
  - `text_encoder.int8.onnx`
  - `vector_estimator.int8.onnx`
  - `vocoder.int8.onnx`
  - `tts.json`, `unicode_indexer.bin`, `voice.bin`
- 实现 `TtsEngine::speak(text, lang, sid) → Vec<f32>`（PCM samples）
  - `lang`: 支持 31 种语言代码
  - `sid`: 说话人 ID（从 voice.bin 中选择音色）
- 支持语速控制 `speed: f32`

#### 5.2 Dart 侧播放
- 将 PCM samples + sample_rate 传回 Dart
- 编码为 WAV 格式或用 `AudioPlayer` 直接播放 PCM
- 显示播放状态

**可交付物**：翻译文本 → Supertonic TTS 合成 → 播放语音

---

### 阶段 6：Pipeline 整合 + UI 完善

#### 6.1 pipeline.rs 完整流程编排

```
麦克风 → VAD 检测 → ASR 识别 → 翻译 → TTS 合成 → 播放
                      ↑                        ↓
                   源语言文本               目标语言语音
```

- 实现 `Pipeline::process()` 异步编排
- tokio 线程池管理，ASR/TTS/翻译各占独立线程
- 错误处理：模型未加载 / 录音失败 / 无识别结果

#### 6.2 UI 界面

```
┌──────────────────────────────┐
│  [语言选择] 中文 → 英语      │
├──────────────────────────────┤
│  识别: 今天天气怎么样         │
│  翻译: What's the weather?   │
├──────────────────────────────┤
│         [🔴 录音]            │
│      长按说话 松手翻译        │
├──────────────────────────────┤
│  模型状态: ✅ 已就绪          │
└──────────────────────────────┘
```

- 主页：源语言 ↔ 目标语言选择器
- 录音按钮：点击开始/结束（单句模式）
- 显示面板：识别文本 + 翻译文本 + 播放按钮
- 设置页：模型管理（下载进度 / 删除 / 存储空间）

#### 6.3 模型管理

| 模型 | 下载地址 | 大小 | 下载时机 |
|------|---------|------|---------|
| Silero-VAD | sherpa-onnx release | 2MB | 启动时自动 |
| Streaming Zipformer (实时层) | sherpa-onnx release | ~70MB / 语言 | 首次启动/设置页，按主用语言下载 |
| Cohere Transcribe (终稿层) | sherpa-onnx release | 200MB | 首次启动/设置页 |
| SenseVoice (终稿降级) | sherpa-onnx release | 240MB | 按需/设置页 |
| 标点恢复 | sherpa-onnx release | 2MB | 启动时自动 |
| Supertonic 3 | sherpa-onnx release | 200MB | 首次启动/设置页 |
| NLLB-200-distilled-600M | HuggingFace | ~600MB (INT8 量化) | 首次启动/设置页 |

- 第一次启动核心包 (~1.07GB)：VAD + 标点 + Streaming Zipformer (主用语言) + Cohere Transcribe + Supertonic TTS + NLLB-200
- SenseVoice 备用模型：可选下载（仅当需要粤语等小语种 或 Cohere 降级时）
- 额外语言的 Zipformer：设置页按需追加 (每语言约 70MB)
- NLLB 只下载一次，覆盖所有 200 语言互译，不需要按方向下载
- 全量下载：设置页手动触发，支持断点续传
- 存储路径：`getApplicationDocumentsDirectory()/models/`

#### 6.4 设置页功能
- 语言对选择（源语言 → 目标语言）
- 模型下载/更新/删除
- TTS 音色选择（Supertonic 多说话人）
- TTS 语速控制
- 存储空间显示
- 关于页面

**可交付物**：完整可用的 App

---

## 四、Build 配置

### Android 交叉编译

```bash
# 安装 cargo-ndk
cargo install cargo-ndk

# 添加 Android 目标
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android

# 编译
cd rust/
cargo ndk -t arm64-v8a -o ../android/app/src/main/jniLibs build --release
```

### build.gradle 配置

```groovy
// android/app/build.gradle
android {
    ndkVersion = "26.1.10909125"
    defaultConfig {
        ndk { abiFilters "arm64-v8a" }
    }
}
```

### Cargo.toml 关键配置

```toml
[package]
name = "voice_translator_rust"
version = "0.1.0"

[lib]
crate-type = ["cdylib", "staticlib"]

[dependencies]
sherpa-onnx = "1.13"
tract-onnx = "0.21"
tokio = { version = "1", features = ["rt-multi-thread"] }
flutter_rust_bridge = "2"

[profile.release]
lto = true
codegen-units = 1
opt-level = "s"  # 优化体积
```

### 模型打包策略

**方案 A（推荐）**：APK 不带模型，首次启动下载
- APK 大小：~20MB（Flutter + Rust native libs）
- 首次启动下载模型包（核心 ~1.07GB 含 NLLB；备用 SenseVoice ~240MB）
- 模型托管：GitHub Releases / HuggingFace / 自建 CDN
- 优点：APK 小，模型可独立更新；用户可在 WiFi 下分次下载

**方案 B**：APK 打包轻量模型，重模型按需
- bundling VAD + 标点 + Zipformer (单语言)（~75MB）
- Cohere + TTS + NLLB + SenseVoice 按需下载
- APK 大小：~95MB

---

## 五、关键技术决策

| 决策 | 选项 | 选择 | 理由 |
|------|------|------|------|
| **ASR 实时层** | 重复跑 Cohere 滑窗 / Streaming Zipformer | **Streaming Zipformer** | Cohere 非流式，每秒 2.5 次完整推理 × 200MB 会发热爆 CPU；Zipformer 流式增量，占用低一个数量级 |
| **ASR 终稿层** | Cohere Transcribe / SenseVoice / Whisper | **Cohere (主) + SenseVoice (备)** | Cohere 14 语种精度最高 (~3% WER)；SenseVoice 处理粤语等小语种 + Cohere 异常降级 |
| **终稿触发** | 定时 commit / VAD endpoint | **VAD endpoint** | 自然句界，避免句中误 commit；同时是缓冲 reset 时机 |
| **TTS 模型** | Supertonic 3 / Kokoro / Piper | **Supertonic 3** | 31语言一站式，合成质量最高 |
| **翻译模型** | MarianMT (双语对) / NLLB-200 / M2M-100 | **NLLB-200-distilled-600M** | 单模型 200 语言任意互译；MarianMT 每对一个模型，N×N 离线分发不可行；NLLB 低资源语言优于 M2M-100 |
| **翻译推理** | tract-onnx / onnxruntime-rs / ort | **tract-onnx (备 ort)** | 纯 Rust，不依赖 C++ onnxruntime；若 NLLB 含 tract 不支持的 op 则切 ort |
| **翻译 Tokenizer** | 自研 SentencePiece / `tokenizers` crate | **`tokenizers` crate** | HF 官方 Rust 实现，含 NLLB 所有语言 token 和 normalizer，开箱即用 |
| **FFI 桥** | flutter_rust_bridge / 手写 dart:ffi | **flutter_rust_bridge v2** | 自动 async 映射，生产力最高 |
| **音频录音** | flutter_sound / record | **flutter_sound** | 流式回调，16kHz 灵活 |
| **状态管理** | Riverpod / BLoC / Provider | **Riverpod** | 轻量，编译安全 |
| **模型下载** | dio / flutter_downloader | **dio** | 断点续传 + 进度回调 |

---

## 六、注意事项 / 坑点

### 1. sherpa-onnx Rust crate 体积
`sherpa-onnx` crate 会把 onnxruntime 静态链接进去，编译产物较大：
- Android arm64: ~15-20MB per .so
- 控制方案：`opt-level = "s"` + `lto = true`

### 2. flutter_rust_bridge 版本兼容
- FRB v2 和 sherpa-onnx 都是活跃更新的库
- 锁定版本号，分别用 `^2.0` 和 `=1.13.x`

### 3. Tract-onnx 模型兼容性
- NLLB 导出 ONNX 时用 `opset` ≥ 14（`optimum-cli export onnx ...`）
- **先冒烟测试**：在桌面端用 `tract-onnx` 加载 NLLB 的 encoder/decoder，确认能跑通再上设备
- NLLB 的 decoder 用了 attention + KV cache，对 tract 是较新场景，**很可能踩坑**
- 备选：切到 `ort` crate（绑定 onnxruntime C++，.so 体积 +15MB，但 op 支持完整）
- 风险预算：留 1-2 天给 tract → ort 切换

### 4. 模型文件管理
- 模型文件需在 Rust 侧通过路径访问
- Android 上路径是 `getApplicationDocumentsDirectory()`
- 通过 FRB 在初始化时将路径传给 Rust

### 5. 线程模型
- ASR/TTS 的 `num_threads` 不要超过 4（手机散热限制）
- VAD 在主线程或轻量线程（计算量极小）
- 翻译在 tokio blocking pool 中执行

### 6. 内存
- Supertonic 3 推理约 300-400MB RSS
- NLLB-200-distilled-600M (INT8) 推理约 600-800MB RSS
- Cohere Transcribe (终稿层) 推理约 200-300MB RSS
- Streaming Zipformer (实时层) 推理约 80-120MB RSS
- SenseVoice (终稿降级) 推理约 150-200MB RSS
- 全模型加载峰值 ~1.5-1.8GB（**建议设备 RAM ≥ 6GB**，8GB 流畅）
- 优化：实时层 + 终稿层 → 翻译 → TTS **串行触发**（流水线，不并发推理），峰值是单个模型 + 加载的其他模型常驻
- 极端低内存设备：可考虑用更小的 NLLB-200-distilled-1.3B 改 600M（已选）或更激进的 nllb-200-1.3B INT4 量化

---

## 七、里程碑时间线

| 阶段 | 内容 | 预估工时 |
|------|------|---------|
| P1 | 脚手架 + FFI 链路 | 0.5 天 |
| P2 | 音频采集 + VAD | 1 天 |
| P3 | ASR 识别 | 1.5 天 |
| P4 | 翻译引擎 (NLLB ONNX 导出 + KV cache decoder + tokenizer 接入) | 3 天 |
| P5 | TTS 合成 | 1 天 |
| P6 | Pipeline 整合 + UI | 2 天 |
| 预留 | 调试 + 模型优化 + 发布 | 2 天 |
| **合计** | | **~11 天** |
