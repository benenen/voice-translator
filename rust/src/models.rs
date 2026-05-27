// 模型文件管理 — 路径 / 大小 / SHA256 校验
//
// 见 docs/plan/plan.md § 6.3 模型管理

use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelKind {
    Vad,
    AsrStreamer,       // Streaming Zipformer（实时层，每语言一份）
    AsrFinalizer,      // Cohere Transcribe（终稿层）
    AsrFallback,       // SenseVoice
    Punctuation,
    Tts,               // Supertonic 3
    Translate,         // NLLB-200-distilled-600M
}

impl ModelKind {
    pub fn dir_name(&self) -> &'static str {
        match self {
            ModelKind::Vad => "vad",
            ModelKind::AsrStreamer => "asr_streamer",
            ModelKind::AsrFinalizer => "asr",
            ModelKind::AsrFallback => "asr_fallback",
            ModelKind::Punctuation => "punctuation",
            ModelKind::Tts => "tts",
            ModelKind::Translate => "translate",
        }
    }

    pub fn approx_size_mb(&self) -> u32 {
        match self {
            ModelKind::Vad => 2,
            ModelKind::AsrStreamer => 70,
            ModelKind::AsrFinalizer => 200,
            ModelKind::AsrFallback => 240,
            ModelKind::Punctuation => 2,
            ModelKind::Tts => 200,
            ModelKind::Translate => 600,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDescriptor {
    pub kind: ModelKind,
    pub url: String,
    pub sha256: String,
    pub size_bytes: u64,
}

pub struct ModelManager {
    base_dir: PathBuf,
}

impl ModelManager {
    pub fn new(base_dir: impl AsRef<Path>) -> Self {
        Self { base_dir: base_dir.as_ref().to_path_buf() }
    }

    pub fn path_for(&self, kind: ModelKind) -> PathBuf {
        self.base_dir.join(kind.dir_name())
    }

    pub fn base_dir(&self) -> &Path { &self.base_dir }

    // ─── 各引擎期望的具体路径 / 子目录 ───────────────────────────────────
    //
    // 约定（与 sherpa-onnx release / NLLB optimum 导出一致）：
    //   {base}/vad/silero_vad.onnx
    //   {base}/asr_streamer/{lang}/          ← Zipformer 每语言独立子目录
    //   {base}/asr/                          ← Cohere encoder/decoder/tokens.txt
    //   {base}/asr_fallback/                 ← SenseVoice model.onnx + tokens.txt
    //   {base}/punctuation/model.onnx        ← ct-transformer
    //   {base}/tts/                          ← Supertonic 7 文件
    //   {base}/translate/                    ← NLLB encoder/decoder/tokenizer.json

    pub fn vad_model_path(&self) -> PathBuf {
        self.path_for(ModelKind::Vad).join("silero_vad.onnx")
    }

    pub fn zipformer_dir(&self, lang: &str) -> PathBuf {
        self.path_for(ModelKind::AsrStreamer).join(lang)
    }

    pub fn cohere_dir(&self) -> PathBuf {
        self.path_for(ModelKind::AsrFinalizer)
    }

    pub fn sensevoice_dir(&self) -> PathBuf {
        self.path_for(ModelKind::AsrFallback)
    }

    pub fn punctuation_model_path(&self) -> PathBuf {
        self.path_for(ModelKind::Punctuation).join("model.onnx")
    }

    pub fn tts_dir(&self) -> PathBuf {
        self.path_for(ModelKind::Tts)
    }

    pub fn nllb_dir(&self) -> PathBuf {
        self.path_for(ModelKind::Translate)
    }

    /// 检查模型目录是否存在且非空
    pub fn is_installed(&self, kind: ModelKind) -> bool {
        let p = self.path_for(kind);
        p.is_dir() && std::fs::read_dir(&p)
            .map(|mut d| d.next().is_some())
            .unwrap_or(false)
    }

    /// VAD 模型文件是否存在
    pub fn vad_installed(&self) -> bool {
        self.vad_model_path().is_file()
    }

    /// 标点模型文件是否存在（仅 SenseVoice 路径需要）
    pub fn punctuation_installed(&self) -> bool {
        self.punctuation_model_path().is_file()
    }

    /// Zipformer 是否为指定语言安装
    pub fn zipformer_installed(&self, lang: &str) -> bool {
        let d = self.zipformer_dir(lang);
        d.is_dir() && std::fs::read_dir(&d).map(|mut x| x.next().is_some()).unwrap_or(false)
    }

    /// 列出所有未安装的模型（plan 启动时检查）
    pub fn missing(&self, required: &[ModelKind]) -> Vec<ModelKind> {
        required.iter().filter(|&&k| !self.is_installed(k)).copied().collect()
    }

    /// SHA256 校验（plan § 6.3）— 真实实现待加 sha2 crate
    pub fn verify_sha256(&self, _kind: ModelKind, _expected: &str) -> crate::Result<bool> {
        // TODO: 用 sha2 crate 算文件 hash
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approx_size_summary() {
        // plan § 6.3：核心包 ~1.07GB（VAD + 标点 + Zipformer + Cohere + TTS + NLLB）
        let core: u32 = [
            ModelKind::Vad, ModelKind::Punctuation,
            ModelKind::AsrStreamer, ModelKind::AsrFinalizer,
            ModelKind::Tts, ModelKind::Translate,
        ].iter().map(|k| k.approx_size_mb()).sum();
        assert!(core >= 1000 && core <= 1200, "core pack ~1GB, got {core}MB");
    }
}
