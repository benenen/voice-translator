// TTS 引擎 — Supertonic 3
//
// 真实实现：sherpa-onnx OfflineTts 加载 Supertonic 多文件模型
// Stub：返回静音 + 一个正弦波，让管线能跑通

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TtsResult {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

pub trait TtsEngine: Send + Sync {
    fn speak(&self, text: &str, lang: &str, sid: i32, speed: f32) -> crate::Result<TtsResult>;
    fn sample_rate(&self) -> u32;
}

// ─── Stub：生成 0.5s 静音 + 1s 440Hz 正弦波 ───
pub struct StubTts {
    sample_rate: u32,
}

impl StubTts {
    pub fn new() -> Self { Self { sample_rate: 22050 } }
}

impl Default for StubTts {
    fn default() -> Self { Self::new() }
}

impl TtsEngine for StubTts {
    fn speak(&self, text: &str, _lang: &str, _sid: i32, speed: f32) -> crate::Result<TtsResult> {
        if text.trim().is_empty() {
            return Ok(TtsResult { samples: vec![], sample_rate: self.sample_rate });
        }
        // 字符数 × 0.1s 模拟时长，speed 越快时长越短
        let duration_s = (text.chars().count() as f32 * 0.1 / speed.max(0.1)).clamp(0.5, 5.0);
        let n = (duration_s * self.sample_rate as f32) as usize;
        let mut samples = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / self.sample_rate as f32;
            samples.push((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.2);
        }
        Ok(TtsResult { samples, sample_rate: self.sample_rate })
    }
    fn sample_rate(&self) -> u32 { self.sample_rate }
}

// ─── 真实 Supertonic 3 引擎（real-tts feature）───
//
// 模型下载（plan § 5.1 / § 6.3）：
//   sherpa-onnx GitHub release 提供官方 Supertonic 3 INT8 量化包
//   仓库：https://github.com/k2-fsa/sherpa-onnx/releases
//   文件名形如：sherpa-onnx-supertonic-tts-multilingual-int8-<date>.tar.bz2
//   解压后目录结构（plan § 5.1）：
//     tts/
//     ├── duration_predictor.int8.onnx
//     ├── text_encoder.int8.onnx
//     ├── vector_estimator.int8.onnx
//     ├── vocoder.int8.onnx
//     ├── tts.json
//     ├── unicode_indexer.bin
//     └── voice.bin
//   将整个目录拷到 assets/models/tts/ 或 getApplicationDocumentsDirectory()/models/tts/
//   多说话人音色（sid 0..N-1）从 voice.bin 中读取，运行期可通过
//   OfflineTts::num_speakers() 查询。
//   支持 31 种语言（lang 当前透传给 sherpa-onnx，未来若官方暴露 lang 字段
//   再补在 GenerationConfig::extra）。
//
// API 选型：
//   sherpa-onnx 1.13 暴露 OfflineTtsSupertonicModelConfig（与 VITS/Matcha/Kokoro
//   并列的家族 config），由 OfflineTtsModelConfig.supertonic 字段承载。
//   合成接口为 OfflineTts::generate_with_config(text, &GenerationConfig{sid, speed, ..}, None)
//   返回 GeneratedAudio { samples: &[f32], sample_rate: i32 }。

#[cfg(feature = "real-tts")]
use sherpa_onnx::{
    GenerationConfig, OfflineTts, OfflineTtsConfig, OfflineTtsModelConfig,
    OfflineTtsSupertonicModelConfig,
};

#[cfg(feature = "real-tts")]
pub struct SupertonicTts {
    tts: OfflineTts,
    sample_rate: u32,
}

// SAFETY: sherpa-onnx 0.1.x 仅为 OfflineTts impl 了 Send，未 impl Sync。
// 但 C 端 SherpaOnnxOfflineTtsGenerateWithConfig 对单实例的并发 &self 调用
// 是线程安全的（与 1.13.x 的 unsafe impl Sync for OfflineTts 同一理由）。
// pipeline 走串行触发，目前不会真并发；这里补 Sync 主要是为了让
// Box<dyn TtsEngine> (Send+Sync) 能装下本类型。
#[cfg(feature = "real-tts")]
unsafe impl Sync for SupertonicTts {}

#[cfg(feature = "real-tts")]
impl SupertonicTts {
    /// 加载 Supertonic 3 模型目录（plan § 5.1 七文件结构）。
    ///
    /// `model_dir` 内应包含：
    ///   duration_predictor.int8.onnx / text_encoder.int8.onnx /
    ///   vector_estimator.int8.onnx / vocoder.int8.onnx /
    ///   tts.json / unicode_indexer.bin / voice.bin
    pub fn new(model_dir: &str) -> crate::Result<Self> {
        Self::new_with_threads(model_dir, 2)
    }

    /// 推理线程数控制 — 移动端建议 ≤ 4（plan § 六、5）。
    pub fn new_with_threads(model_dir: &str, num_threads: i32) -> crate::Result<Self> {
        let join = |name: &str| format!("{}/{}", model_dir.trim_end_matches('/'), name);

        let supertonic = OfflineTtsSupertonicModelConfig {
            duration_predictor: Some(join("duration_predictor.int8.onnx")),
            text_encoder: Some(join("text_encoder.int8.onnx")),
            vector_estimator: Some(join("vector_estimator.int8.onnx")),
            vocoder: Some(join("vocoder.int8.onnx")),
            tts_json: Some(join("tts.json")),
            unicode_indexer: Some(join("unicode_indexer.bin")),
            voice_style: Some(join("voice.bin")),
        };

        let config = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                supertonic,
                num_threads,
                debug: false,
                provider: Some("cpu".into()),
                ..Default::default()
            },
            max_num_sentences: 1,
            silence_scale: 0.2,
            ..Default::default()
        };

        let tts = OfflineTts::create(&config)
            .ok_or_else(|| anyhow::anyhow!("sherpa-onnx OfflineTts::create 失败（检查 Supertonic 模型路径）"))?;

        let sample_rate = tts.sample_rate() as u32;
        Ok(Self { tts, sample_rate })
    }

    /// 返回 voice.bin 中的说话人数量（可枚举音色）。
    pub fn num_speakers(&self) -> i32 {
        self.tts.num_speakers()
    }
}

#[cfg(feature = "real-tts")]
impl TtsEngine for SupertonicTts {
    fn speak(&self, text: &str, _lang: &str, sid: i32, speed: f32) -> crate::Result<TtsResult> {
        if text.trim().is_empty() {
            return Ok(TtsResult { samples: vec![], sample_rate: self.sample_rate });
        }

        let gen_cfg = GenerationConfig {
            speed: speed.clamp(0.5, 2.0),
            sid,
            ..Default::default()
        };

        // 显式 turbofish：generate_with_config 的 callback 形参类型不能从 None 推出。
        let audio = self
            .tts
            .generate_with_config::<fn(&[f32], f32) -> bool>(text, &gen_cfg, None)
            .ok_or_else(|| anyhow::anyhow!("Supertonic generate 返回空（text='{}' sid={}）", text, sid))?;

        let samples = audio.samples().to_vec();
        let sample_rate = audio.sample_rate() as u32;
        Ok(TtsResult { samples, sample_rate })
    }

    fn sample_rate(&self) -> u32 { self.sample_rate }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_returns_samples_for_non_empty() {
        let tts = StubTts::new();
        let r = tts.speak("hello world", "en", 0, 1.0).unwrap();
        assert!(!r.samples.is_empty());
        assert_eq!(r.sample_rate, 22050);
    }

    #[test]
    fn empty_text_returns_empty() {
        let tts = StubTts::new();
        let r = tts.speak("", "en", 0, 1.0).unwrap();
        assert!(r.samples.is_empty());
    }

    /// 真实模型回归测试占位 — 需要先放好 assets/models/tts/ 目录再 `cargo test --features real-tts -- --ignored`。
    #[cfg(feature = "real-tts")]
    #[test]
    #[ignore = "需要 Supertonic 3 模型文件（assets/models/tts/）"]
    fn supertonic_speak_smoke() {
        let model_dir = std::env::var("SUPERTONIC_MODEL_DIR")
            .unwrap_or_else(|_| "assets/models/tts".to_string());
        let tts = SupertonicTts::new(&model_dir).expect("加载 Supertonic 模型");
        assert!(tts.sample_rate() >= 16000);

        let r = tts.speak("Hello from Supertonic.", "en", 0, 1.0).expect("合成");
        assert!(!r.samples.is_empty(), "合成结果应非空");
        // Supertonic 3 输出 44.1kHz（plan § 5.1 / § 二）
        assert_eq!(r.sample_rate, 44100);
    }

    #[cfg(feature = "real-tts")]
    #[test]
    #[ignore = "需要 Supertonic 3 模型文件"]
    fn supertonic_empty_text_returns_empty() {
        let model_dir = std::env::var("SUPERTONIC_MODEL_DIR")
            .unwrap_or_else(|_| "assets/models/tts".to_string());
        let tts = SupertonicTts::new(&model_dir).expect("加载 Supertonic 模型");
        let r = tts.speak("", "en", 0, 1.0).unwrap();
        assert!(r.samples.is_empty());
    }
}
