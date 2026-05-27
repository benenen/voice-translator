// Flutter + Rust 离线语音翻译 — Rust 后端入口
//
// 模块组织（对应 plan 阶段 2-6）：
//   audio        — WAV 编解码 + 环形缓冲区
//   vad          — Silero-VAD 语音活动检测
//   asr_router   — 终稿层路由 (Cohere ↔ SenseVoice)
//   asr_sliding  — 双层 ASR (Streaming Zipformer 实时 + Cohere endpoint 终稿)
//   translate    — NLLB-200 翻译引擎
//   tts          — Supertonic 3 语音合成
//   pipeline     — 完整流程编排
//   models       — 模型路径管理 / 下载校验
//   api          — flutter_rust_bridge 暴露给 Dart 的接口

pub mod audio;
pub mod vad;
pub mod asr_router;
pub mod asr_sliding;
pub mod translate;
pub mod tts;
pub mod pipeline;
pub mod models;
pub mod api;

pub use api::*;

/// 工程通用 Result
pub type Result<T> = anyhow::Result<T>;
