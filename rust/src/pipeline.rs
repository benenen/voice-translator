// 完整流程编排：麦克风 → VAD → ASR → 翻译 → TTS → 播放
//
// 见 docs/plan/plan.md § 阶段 6

use serde::{Deserialize, Serialize};

use crate::asr_sliding::{SlidingWindowAsr, WindowEvent, FinalResult};
use crate::translate::Translator;
use crate::tts::{TtsEngine, TtsResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PipelineEvent {
    /// 实时 ASR 增量结果
    AsrPartial { full_text: String, stable_len: usize },
    /// 终稿 ASR 结果
    AsrFinal { text: String },
    /// 翻译结果
    Translation { src_text: String, tgt_text: String },
    /// TTS 合成完成
    Speech { samples: Vec<f32>, sample_rate: u32 },
    /// 错误
    Error { stage: String, message: String },
}

pub struct Pipeline {
    asr: SlidingWindowAsr,
    translator: Box<dyn Translator>,
    tts: Box<dyn TtsEngine>,
    src_lang: String,
    tgt_lang: String,
    tts_sid: i32,
    tts_speed: f32,
}

impl Pipeline {
    pub fn new(
        asr: SlidingWindowAsr,
        translator: Box<dyn Translator>,
        tts: Box<dyn TtsEngine>,
        src_lang: String,
        tgt_lang: String,
    ) -> Self {
        Self {
            asr, translator, tts,
            src_lang, tgt_lang,
            tts_sid: 0,
            tts_speed: 1.0,
        }
    }

    pub fn set_languages(&mut self, src: String, tgt: String) {
        self.src_lang = src;
        self.tgt_lang = tgt;
    }

    pub fn set_voice(&mut self, sid: i32, speed: f32) {
        self.tts_sid = sid;
        self.tts_speed = speed.clamp(0.5, 2.0);
    }

    /// 喂入一个音频 chunk → 触发整条链路
    /// ASR/TTS/翻译串行触发（plan § 六、6 内存：不并发推理）
    pub fn on_audio(&mut self, chunk: &[f32]) -> Vec<PipelineEvent> {
        let mut out = Vec::new();
        let asr_events = match self.asr.on_audio(chunk) {
            Ok(e) => e,
            Err(e) => {
                out.push(PipelineEvent::Error { stage: "asr".into(), message: e.to_string() });
                return out;
            }
        };

        for ev in asr_events {
            match ev {
                WindowEvent::Partial(p) => {
                    out.push(PipelineEvent::AsrPartial {
                        full_text: p.full_text,
                        stable_len: p.stable_len,
                    });
                }
                WindowEvent::Final(f) => {
                    self.handle_final(f, &mut out);
                }
            }
        }
        out
    }

    fn handle_final(&self, asr_final: FinalResult, out: &mut Vec<PipelineEvent>) {
        let src_text = asr_final.text;
        if src_text.trim().is_empty() {
            return;
        }
        out.push(PipelineEvent::AsrFinal { text: src_text.clone() });

        // 翻译
        let tgt_text = match self.translator.translate(&src_text, &self.src_lang, &self.tgt_lang) {
            Ok(t) => t,
            Err(e) => {
                out.push(PipelineEvent::Error { stage: "translate".into(), message: e.to_string() });
                return;
            }
        };
        out.push(PipelineEvent::Translation { src_text, tgt_text: tgt_text.clone() });

        // TTS
        match self.tts.speak(&tgt_text, &self.tgt_lang, self.tts_sid, self.tts_speed) {
            Ok(TtsResult { samples, sample_rate }) => {
                out.push(PipelineEvent::Speech { samples, sample_rate });
            }
            Err(e) => {
                out.push(PipelineEvent::Error { stage: "tts".into(), message: e.to_string() });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asr_router::{EndpointRouter, StubCohere, StubSenseVoice};
    use crate::asr_sliding::StubStreamer;
    use crate::translate::StubTranslator;
    use crate::tts::StubTts;
    use crate::vad::VadEngine;

    fn make_pipeline() -> Pipeline {
        let router = EndpointRouter::new(
            Box::new(StubCohere),
            Some(Box::new(StubSenseVoice)),
        );
        let asr = SlidingWindowAsr::new(
            Box::new(StubStreamer::new()),
            router,
            VadEngine::new("stub").unwrap(),
            16000,
        );
        Pipeline::new(
            asr,
            Box::new(StubTranslator),
            Box::new(StubTts::new()),
            "zh".into(), "en".into(),
        )
    }

    #[test]
    fn pipeline_emits_partial_then_final_chain() {
        let mut p = make_pipeline();
        let mut got_final = false;
        let mut got_translation = false;
        let mut got_speech = false;

        // 模拟：说话 1s → 静默 1s（触发 endpoint）
        for _ in 0..10 { p.on_audio(&vec![0.3; 1600]); }
        for _ in 0..15 {
            for ev in p.on_audio(&vec![0.0; 1600]) {
                match ev {
                    PipelineEvent::AsrFinal { .. } => got_final = true,
                    PipelineEvent::Translation { .. } => got_translation = true,
                    PipelineEvent::Speech { .. } => got_speech = true,
                    _ => {}
                }
            }
        }
        assert!(got_final, "应触发 AsrFinal");
        assert!(got_translation, "应触发 Translation");
        assert!(got_speech, "应触发 Speech");
    }
}
