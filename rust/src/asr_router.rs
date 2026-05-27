// 终稿层路由：Cohere ↔ SenseVoice
//
// 实时层始终是 Streaming Zipformer（见 asr_sliding），本模块只负责 VAD endpoint
// 触发的整句一次性识别选择。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AsrBackend {
    CohereTranscribe,
    SenseVoice,
}

/// Cohere Transcribe 支持的 14 语言（ISO-639-1）
pub const COHERE_LANGS: &[&str] = &[
    "en", "fr", "de", "it", "es", "pt", "el", "nl", "pl",
    "zh", "ja", "ko", "vi", "ar",
];

pub fn should_use_cohere(lang: &str) -> bool {
    COHERE_LANGS.contains(&lang)
}

/// 终稿层识别器 trait — Cohere / SenseVoice 都实现这个
pub trait OfflineAsr: Send + Sync {
    fn recognize(&self, audio: &[f32], sample_rate: u32) -> crate::Result<String>;
    fn backend(&self) -> AsrBackend;
    /// 是否需要补标点（Cohere 自带 → false，SenseVoice → true）
    fn needs_punctuation(&self) -> bool;
}

// ─── Stub 实现 ───
pub struct StubCohere;
impl OfflineAsr for StubCohere {
    fn recognize(&self, audio: &[f32], _sr: u32) -> crate::Result<String> {
        if audio.is_empty() { return Ok(String::new()); }
        Ok(format!("[stub-cohere {:.1}s]", audio.len() as f32 / 16000.0))
    }
    fn backend(&self) -> AsrBackend { AsrBackend::CohereTranscribe }
    fn needs_punctuation(&self) -> bool { false }
}

pub struct StubSenseVoice;
impl OfflineAsr for StubSenseVoice {
    fn recognize(&self, audio: &[f32], _sr: u32) -> crate::Result<String> {
        if audio.is_empty() { return Ok(String::new()); }
        Ok(format!("[stub-sensevoice {:.1}s]", audio.len() as f32 / 16000.0))
    }
    fn backend(&self) -> AsrBackend { AsrBackend::SenseVoice }
    fn needs_punctuation(&self) -> bool { true }
}

// ─── 真实实现：sherpa-onnx 1.13 ───
//
// 三个真实类都套同一个调用模板（plan § 3.4 / 3.5）：
//   1. 构造 OfflineRecognizerConfig + 对应 model_config
//   2. OfflineRecognizer::create(&config)
//   3. recognize() 时：create_stream → accept_waveform → decode → get_result
//
// Sherpa 把识别结果挂在 OfflineStream::get_result()（不在 recognizer 上）— 这与
// 0.1.x 的 API 形状不一样，也与 plan 注释里的伪代码（`recognizer.decode_stream(...).text`）
// 略有出入：1.13 是 `recognizer.decode(&stream); stream.get_result()`。
#[cfg(feature = "real-asr")]
fn run_offline(
    recognizer: &sherpa_onnx::OfflineRecognizer,
    audio: &[f32],
    sample_rate: u32,
) -> crate::Result<String> {
    if audio.is_empty() {
        return Ok(String::new());
    }
    let stream = recognizer.create_stream();
    stream.accept_waveform(sample_rate as i32, audio);
    recognizer.decode(&stream);
    Ok(stream
        .get_result()
        .map(|r| r.text)
        .unwrap_or_default())
}

#[cfg(feature = "real-asr")]
pub struct CohereRecognizer {
    recognizer: sherpa_onnx::OfflineRecognizer,
}

#[cfg(feature = "real-asr")]
impl CohereRecognizer {
    /// `model_dir` 下含 encoder.onnx / decoder.onnx / tokens.txt（sherpa 官方 Cohere
    /// Transcribe 包结构）。`lang` 是 Cohere 支持的 14 语种之一（见 COHERE_LANGS）；
    /// Cohere 自带 ITN + 标点，开关 `use_punct=true / use_itn=true`。
    pub fn new(model_dir: &str, lang: &str) -> crate::Result<Self> {
        let join = |name: &str| format!("{}/{}", model_dir.trim_end_matches('/'), name);
        let mut config = sherpa_onnx::OfflineRecognizerConfig::default();
        config.model_config.cohere_transcribe =
            sherpa_onnx::OfflineCohereTranscribeModelConfig {
                encoder: Some(join("encoder.onnx")),
                decoder: Some(join("decoder.onnx")),
                language: Some(lang.to_string()),
                use_punct: true,
                use_itn: true,
            };
        config.model_config.tokens = Some(join("tokens.txt"));
        config.model_config.num_threads = 4;
        config.model_config.provider = Some("cpu".to_string());

        let recognizer = sherpa_onnx::OfflineRecognizer::create(&config)
            .ok_or_else(|| anyhow::anyhow!(
                "OfflineRecognizer::create (Cohere) failed under {}",
                model_dir
            ))?;
        Ok(Self { recognizer })
    }
}

#[cfg(feature = "real-asr")]
impl OfflineAsr for CohereRecognizer {
    fn recognize(&self, audio: &[f32], sample_rate: u32) -> crate::Result<String> {
        run_offline(&self.recognizer, audio, sample_rate)
    }
    fn backend(&self) -> AsrBackend { AsrBackend::CohereTranscribe }
    /// Cohere 自带标点，不需要后处理
    fn needs_punctuation(&self) -> bool { false }
}

#[cfg(feature = "real-asr")]
pub struct SenseVoiceRecognizer {
    recognizer: sherpa_onnx::OfflineRecognizer,
}

#[cfg(feature = "real-asr")]
impl SenseVoiceRecognizer {
    /// SenseVoice 自动语种识别 + 情感标签：`language="auto"` 即可。
    /// 调用方传 `lang=None` → "auto"；传具体语种 → 指定语种（更稳）。
    pub fn new(model_dir: &str, lang: Option<&str>) -> crate::Result<Self> {
        let join = |name: &str| format!("{}/{}", model_dir.trim_end_matches('/'), name);
        let mut config = sherpa_onnx::OfflineRecognizerConfig::default();
        config.model_config.sense_voice =
            sherpa_onnx::OfflineSenseVoiceModelConfig {
                model: Some(join("model.onnx")),
                language: Some(lang.unwrap_or("auto").to_string()),
                use_itn: true,
            };
        config.model_config.tokens = Some(join("tokens.txt"));
        config.model_config.num_threads = 4;
        config.model_config.provider = Some("cpu".to_string());

        let recognizer = sherpa_onnx::OfflineRecognizer::create(&config)
            .ok_or_else(|| anyhow::anyhow!(
                "OfflineRecognizer::create (SenseVoice) failed under {}",
                model_dir
            ))?;
        Ok(Self { recognizer })
    }
}

#[cfg(feature = "real-asr")]
impl OfflineAsr for SenseVoiceRecognizer {
    fn recognize(&self, audio: &[f32], sample_rate: u32) -> crate::Result<String> {
        run_offline(&self.recognizer, audio, sample_rate)
    }
    fn backend(&self) -> AsrBackend { AsrBackend::SenseVoice }
    /// SenseVoice 输出无标点 → 走 PunctuationRestorer
    fn needs_punctuation(&self) -> bool { true }
}

/// 标点恢复 — 仅 SenseVoice 路径需要（Cohere 自带）。
/// 见 plan § 3.5。
#[cfg(feature = "real-asr")]
pub struct PunctuationRestorer {
    punct: sherpa_onnx::OfflinePunctuation,
}

#[cfg(feature = "real-asr")]
impl PunctuationRestorer {
    /// `model_path` 指向 ct_transformer 标点模型（~2MB）
    pub fn new(model_path: &str) -> crate::Result<Self> {
        let mut config = sherpa_onnx::OfflinePunctuationConfig::default();
        config.model.ct_transformer = Some(model_path.to_string());
        config.model.num_threads = 1;
        config.model.provider = Some("cpu".to_string());

        let punct = sherpa_onnx::OfflinePunctuation::create(&config)
            .ok_or_else(|| anyhow::anyhow!(
                "OfflinePunctuation::create failed for model {}",
                model_path
            ))?;
        Ok(Self { punct })
    }

    /// 给一段无标点文本加标点；失败时退回原文（不抛错，标点缺失不应阻塞翻译）
    pub fn restore(&self, text: &str) -> String {
        if text.trim().is_empty() {
            return text.to_string();
        }
        self.punct
            .add_punctuation(text)
            .unwrap_or_else(|| text.to_string())
    }
}

#[cfg(all(test, feature = "real-asr"))]
mod real_tests {
    use super::*;

    /// 占位：需要 sherpa-onnx 静态库 + 真实模型。
    /// 跑法：设 COHERE_MODEL_DIR，`cargo test --features real-asr -- --ignored`
    #[test]
    #[ignore]
    fn cohere_recognizer_smoke() {
        let dir = std::env::var("COHERE_MODEL_DIR")
            .expect("set COHERE_MODEL_DIR to a sherpa cohere-transcribe folder");
        let r = CohereRecognizer::new(&dir, "en").expect("create cohere");
        let _ = r.recognize(&vec![0.0; 16000], 16000).expect("recognize");
    }

    #[test]
    #[ignore]
    fn sensevoice_recognizer_smoke() {
        let dir = std::env::var("SENSEVOICE_MODEL_DIR")
            .expect("set SENSEVOICE_MODEL_DIR to a sherpa sense-voice folder");
        let r = SenseVoiceRecognizer::new(&dir, None).expect("create sv");
        let _ = r.recognize(&vec![0.0; 16000], 16000).expect("recognize");
    }

    #[test]
    #[ignore]
    fn punctuation_smoke() {
        let path = std::env::var("PUNCT_MODEL_PATH")
            .expect("set PUNCT_MODEL_PATH to a ct_transformer punctuation .onnx");
        let p = PunctuationRestorer::new(&path).expect("create punct");
        let out = p.restore("今天天气真不错");
        assert!(!out.is_empty());
    }
}

// ─── 标点恢复 trait ─────────────────────────────────────────────────────
//
// 真实 PunctuationRestorer (real-asr feature) 实现这个 trait；
// 无 feature 时也能用 NoopPunctuator (透传) 让路由代码统一。

pub trait Punctuator: Send + Sync {
    fn add_punct(&self, text: &str) -> String;
}

/// 透传：不加标点，原样返回（默认/stub 路径用）
pub struct NoopPunctuator;
impl Punctuator for NoopPunctuator {
    fn add_punct(&self, text: &str) -> String { text.to_string() }
}

#[cfg(feature = "real-asr")]
impl Punctuator for PunctuationRestorer {
    fn add_punct(&self, text: &str) -> String { self.restore(text) }
}

/// 终稿层路由器：endpoint 后调用
///
/// - primary 优先；空文本时降级 fallback
/// - 实际跑的引擎若 `needs_punctuation()` 为 true（SenseVoice）→ 经 punctuator 补标点
/// - Cohere needs_punctuation = false → 直接返回（自带标点）
pub struct EndpointRouter {
    primary: Box<dyn OfflineAsr>,
    fallback: Option<Box<dyn OfflineAsr>>,
    punctuator: Option<Box<dyn Punctuator>>,
}

impl EndpointRouter {
    pub fn new(primary: Box<dyn OfflineAsr>, fallback: Option<Box<dyn OfflineAsr>>) -> Self {
        Self { primary, fallback, punctuator: None }
    }

    /// 链式注入标点恢复器；仅当任一引擎 `needs_punctuation()=true` 时会被触发
    pub fn with_punctuator(mut self, p: Box<dyn Punctuator>) -> Self {
        self.punctuator = Some(p);
        self
    }

    /// 整句送主引擎；空文本则降级备用引擎；末尾按 needs_punctuation 决定是否补标点
    pub fn recognize(&self, audio: &[f32], sr: u32) -> crate::Result<(String, AsrBackend)> {
        let (mut text, backend, needs_punct) = {
            let primary_text = self.primary.recognize(audio, sr)?;
            if !primary_text.trim().is_empty() {
                (primary_text, self.primary.backend(), self.primary.needs_punctuation())
            } else if let Some(fb) = &self.fallback {
                log::warn!("primary ASR empty → fallback to {:?}", fb.backend());
                let fb_text = fb.recognize(audio, sr)?;
                (fb_text, fb.backend(), fb.needs_punctuation())
            } else {
                (String::new(), self.primary.backend(), false)
            }
        };

        if needs_punct && !text.trim().is_empty() {
            if let Some(p) = &self.punctuator {
                text = p.add_punct(&text);
            }
        }
        Ok((text, backend))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cohere_lang_check() {
        assert!(should_use_cohere("en"));
        assert!(should_use_cohere("zh"));
        assert!(!should_use_cohere("yue"));   // 粤语 → SenseVoice
        assert!(!should_use_cohere("th"));    // 泰语
    }

    #[test]
    fn router_falls_back_on_empty() {
        struct EmptyPrimary;
        impl OfflineAsr for EmptyPrimary {
            fn recognize(&self, _a: &[f32], _s: u32) -> crate::Result<String> { Ok(String::new()) }
            fn backend(&self) -> AsrBackend { AsrBackend::CohereTranscribe }
            fn needs_punctuation(&self) -> bool { false }
        }
        let router = EndpointRouter::new(Box::new(EmptyPrimary), Some(Box::new(StubSenseVoice)));
        let (text, backend) = router.recognize(&vec![0.1; 16000], 16000).unwrap();
        assert!(!text.is_empty());
        assert_eq!(backend, AsrBackend::SenseVoice);
    }

    #[test]
    fn punctuator_added_when_needed() {
        struct FakePunct;
        impl Punctuator for FakePunct {
            fn add_punct(&self, t: &str) -> String { format!("{t}。") }
        }
        // SenseVoice needs_punctuation = true → 触发 punctuator
        let router = EndpointRouter::new(Box::new(StubSenseVoice), None)
            .with_punctuator(Box::new(FakePunct));
        let (text, _) = router.recognize(&vec![0.1; 16000], 16000).unwrap();
        assert!(text.ends_with("。"), "SenseVoice 文本应补标点, got: {text:?}");
    }

    #[test]
    fn punctuator_skipped_for_cohere() {
        struct FakePunct;
        impl Punctuator for FakePunct {
            fn add_punct(&self, t: &str) -> String { format!("{t}。") }
        }
        // Cohere needs_punctuation = false → 不补
        let router = EndpointRouter::new(Box::new(StubCohere), None)
            .with_punctuator(Box::new(FakePunct));
        let (text, _) = router.recognize(&vec![0.1; 16000], 16000).unwrap();
        assert!(!text.ends_with("。"), "Cohere 不应被加标点, got: {text:?}");
    }
}
