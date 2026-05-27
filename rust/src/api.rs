// flutter_rust_bridge 暴露给 Dart 的接口
//
// 真实场景：用 flutter_rust_bridge_codegen 从这个文件自动生成 Dart binding。
// 在 stub 阶段，这里的函数签名作为 Dart bridge.dart 的对照。
//
// 生命周期：
//   1. Dart 启动 → init_engine(model_dir, src, tgt) 初始化 Pipeline 单例
//   2. Dart 录音流式喂 → push_audio(samples) → 返回 Vec<PipelineEvent>
//   3. Dart 切换语言 → set_languages(src, tgt)
//   4. Dart 切换音色/语速 → set_voice(sid, speed)
//   5. Dart 关闭 → shutdown_engine()
//
// Feature flag 行为（plan § 4 + § 阶段 6）：
//   默认           : 全 stub，离线也能 cargo test
//   real-asr       : 真 VAD + Zipformer 实时层 + Cohere/SenseVoice 终稿 + PunctuationRestorer
//   real-translate : 真 NLLB-200
//   real-tts       : 真 Supertonic 3
//   real-all       : 全部启用
//
// 任一 build_* helper 在缺模型时返回 Err，init_engine 立刻失败（Dart 侧可降到设置页提示下载）

use parking_lot::Mutex;
use std::sync::OnceLock;

use crate::asr_router::EndpointRouter;
#[cfg(not(feature = "real-asr"))]
use crate::asr_router::{StubCohere, StubSenseVoice};
#[cfg(feature = "real-asr")]
use crate::asr_router::{OfflineAsr, should_use_cohere};
use crate::asr_sliding::{SlidingWindowAsr, StreamingAsr, StubStreamer};
use crate::models::ModelManager;
use crate::pipeline::{Pipeline, PipelineEvent};
use crate::translate::{CachedTranslator, Translator};
#[cfg(not(feature = "real-translate"))]
use crate::translate::StubTranslator;
use crate::tts::TtsEngine;
#[cfg(not(feature = "real-tts"))]
use crate::tts::StubTts;
use crate::vad::VadEngine;

#[cfg(feature = "real-asr")]
use crate::asr_router::{CohereRecognizer, PunctuationRestorer, SenseVoiceRecognizer};
#[cfg(feature = "real-asr")]
use crate::asr_sliding::ZipformerStreamer;
#[cfg(feature = "real-translate")]
use crate::translate::NllbTranslator;
#[cfg(feature = "real-tts")]
use crate::tts::SupertonicTts;

const SAMPLE_RATE: u32 = 16000;

static ENGINE: OnceLock<Mutex<Option<Pipeline>>> = OnceLock::new();

fn engine() -> &'static Mutex<Option<Pipeline>> {
    ENGINE.get_or_init(|| Mutex::new(None))
}

/// FRB codegen 冒烟测试用（plan § 1.3）
pub fn greet(name: String) -> String {
    format!("Hello {name}, from Rust!")
}

// ─── 组件构造 helpers ───────────────────────────────────────────────────
//
// 每个 helper 按 feature flag 二选一返回真实 / stub 实现。
// 真实路径要求模型文件存在；缺失则 Err（不静默退到 stub）。

#[allow(dead_code)]  // 默认 stub 路径不走 path 校验
fn path_str<'a>(p: &'a std::path::Path, what: &str) -> crate::Result<&'a str> {
    p.to_str().ok_or_else(|| anyhow::anyhow!("{what} 路径含非 UTF-8 字符: {}", p.display()))
}

fn build_vad(_mm: &ModelManager) -> crate::Result<VadEngine> {
    #[cfg(feature = "real-asr")]
    {
        let path = _mm.vad_model_path();
        if !path.is_file() {
            return Err(anyhow::anyhow!("VAD 模型缺失: {}", path.display()));
        }
        VadEngine::new(path_str(&path, "VAD")?)
    }
    #[cfg(not(feature = "real-asr"))]
    {
        VadEngine::new("stub")
    }
}

fn build_streamer(_mm: &ModelManager, _src_lang: &str) -> crate::Result<Box<dyn StreamingAsr>> {
    #[cfg(feature = "real-asr")]
    {
        if !_mm.zipformer_installed(_src_lang) {
            // Zipformer 缺该语言：禁用实时层，退回 stub（仅 endpoint 出终稿，无颜色动画）
            log::warn!(
                "Zipformer 未安装 (lang={_src_lang}, 路径 {}); 禁用实时层",
                _mm.zipformer_dir(_src_lang).display()
            );
            return Ok(Box::new(StubStreamer::new()));
        }
        let dir = _mm.zipformer_dir(_src_lang);
        let s = ZipformerStreamer::new(path_str(&dir, "Zipformer")?, SAMPLE_RATE)?;
        Ok(Box::new(s))
    }
    #[cfg(not(feature = "real-asr"))]
    {
        let _ = (_mm, _src_lang);
        Ok(Box::new(StubStreamer::new()))
    }
}

fn build_router(_mm: &ModelManager, _src_lang: &str) -> crate::Result<EndpointRouter> {
    #[cfg(feature = "real-asr")]
    {
        // plan § 3.4：14 语种 → Cohere 主 + SenseVoice 备；其他 → SenseVoice 单跑
        let (primary, fallback): (Box<dyn OfflineAsr>, Option<Box<dyn OfflineAsr>>) =
            if should_use_cohere(_src_lang) {
                let cohere_dir = _mm.cohere_dir();
                let primary = CohereRecognizer::new(
                    path_str(&cohere_dir, "Cohere")?,
                    _src_lang,
                )?;
                let fallback: Option<Box<dyn OfflineAsr>> =
                    if _mm.is_installed(crate::models::ModelKind::AsrFallback) {
                        let sv_dir = _mm.sensevoice_dir();
                        let sv = SenseVoiceRecognizer::new(
                            path_str(&sv_dir, "SenseVoice")?,
                            None,
                        )?;
                        Some(Box::new(sv))
                    } else {
                        None
                    };
                (Box::new(primary), fallback)
            } else {
                let sv_dir = _mm.sensevoice_dir();
                let sv = SenseVoiceRecognizer::new(
                    path_str(&sv_dir, "SenseVoice")?,
                    Some(_src_lang),
                )?;
                (Box::new(sv), None)
            };

        let mut router = EndpointRouter::new(primary, fallback);

        // 仅当任一引擎 needs_punctuation=true 时实际触发；这里始终注入（轻量）
        if _mm.punctuation_installed() {
            let p_path = _mm.punctuation_model_path();
            let p = PunctuationRestorer::new(path_str(&p_path, "Punctuation")?)?;
            router = router.with_punctuator(Box::new(p));
        }
        Ok(router)
    }
    #[cfg(not(feature = "real-asr"))]
    {
        let _ = (_mm, _src_lang);
        Ok(EndpointRouter::new(
            Box::new(StubCohere),
            Some(Box::new(StubSenseVoice)),
        ))
    }
}

fn build_translator(_mm: &ModelManager) -> crate::Result<Box<dyn Translator>> {
    #[cfg(feature = "real-translate")]
    {
        let dir = _mm.nllb_dir();
        let nllb = NllbTranslator::new(path_str(&dir, "NLLB")?)?;
        Ok(Box::new(CachedTranslator::new(nllb, 256)))
    }
    #[cfg(not(feature = "real-translate"))]
    {
        let _ = _mm;
        Ok(Box::new(CachedTranslator::new(StubTranslator, 256)))
    }
}

fn build_tts(_mm: &ModelManager) -> crate::Result<Box<dyn TtsEngine>> {
    #[cfg(feature = "real-tts")]
    {
        let dir = _mm.tts_dir();
        let tts = SupertonicTts::new(path_str(&dir, "TTS")?)?;
        Ok(Box::new(tts))
    }
    #[cfg(not(feature = "real-tts"))]
    {
        let _ = _mm;
        Ok(Box::new(StubTts::new()))
    }
}

/// 初始化引擎（应用启动时由 Dart 调用一次）
///
/// model_dir: 模型根目录（plan § 6.3 子目录约定见 models.rs 头部注释）
pub fn init_engine(model_dir: String, src_lang: String, tgt_lang: String) -> crate::Result<()> {
    let _ = env_logger::try_init();
    let mm = ModelManager::new(&model_dir);

    let vad = build_vad(&mm)?;
    let streamer = build_streamer(&mm, &src_lang)?;
    let router = build_router(&mm, &src_lang)?;
    let translator = build_translator(&mm)?;
    let tts = build_tts(&mm)?;

    let asr = SlidingWindowAsr::new(streamer, router, vad, SAMPLE_RATE);
    let pipeline = Pipeline::new(asr, translator, tts, src_lang, tgt_lang);
    *engine().lock() = Some(pipeline);
    Ok(())
}

/// 喂入一个音频 chunk（Dart 录音回调里调用）
pub fn push_audio(samples: Vec<f32>) -> crate::Result<Vec<PipelineEvent>> {
    let mut guard = engine().lock();
    let p = guard.as_mut().ok_or_else(|| anyhow::anyhow!("engine not initialized"))?;
    Ok(p.on_audio(&samples))
}

/// 切换语言对（设置页用）
///
/// 注意：仅切换 Pipeline 的 src/tgt 标签，不重建 ASR/TTS 引擎。
/// 实时层 Zipformer 是按语言加载的 — 切到不同语言需要重新 init_engine 才能换 Zipformer 模型。
pub fn set_languages(src: String, tgt: String) -> crate::Result<()> {
    let mut guard = engine().lock();
    let p = guard.as_mut().ok_or_else(|| anyhow::anyhow!("engine not initialized"))?;
    p.set_languages(src, tgt);
    Ok(())
}

/// 切换 TTS 音色 / 语速
pub fn set_voice(sid: i32, speed: f32) -> crate::Result<()> {
    let mut guard = engine().lock();
    let p = guard.as_mut().ok_or_else(|| anyhow::anyhow!("engine not initialized"))?;
    p.set_voice(sid, speed);
    Ok(())
}

/// 关闭并释放引擎
pub fn shutdown_engine() {
    *engine().lock() = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;

    /// ENGINE 是 process-wide 单例；多 test 并行会互相 shutdown，必须串行
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn engine_lifecycle_default_stubs() {
        let _g = TEST_LOCK.lock();
        init_engine("/tmp/models".into(), "zh".into(), "en".into()).unwrap();
        let evs = push_audio(vec![0.3; 1600]).unwrap();
        assert!(!evs.is_empty(), "至少有 Partial 事件");
        shutdown_engine();
        assert!(push_audio(vec![0.0; 100]).is_err());
    }

    #[test]
    fn set_languages_persists() {
        let _g = TEST_LOCK.lock();
        init_engine("/tmp/models".into(), "zh".into(), "en".into()).unwrap();
        set_languages("en".into(), "ja".into()).unwrap();
        shutdown_engine();
    }
}
