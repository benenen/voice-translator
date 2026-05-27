// Silero-VAD 引擎 — 语音活动检测 + endpoint 检测
//
// 真实实现走 sherpa-onnx VoiceActivityDetector（real-asr feature）
// 默认 stub 用能量阈值 + 静默计时近似 VAD 行为，便于无模型时 cargo check / 单测
//
// 两条路径都通过同一个 `VadEngine` 类型暴露，调用方零修改。
// 真实代码全部 `#[cfg(feature = "real-asr")]` 门控；不开 feature 时编译产物与 stub 完全一致。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadState {
    /// 完全静默（持续无语音）
    Silence,
    /// 检测到语音中
    Speech,
    /// 静默 ≥ endpoint_silence_ms，触发终稿层
    Endpoint,
}

pub struct VadConfig {
    pub sample_rate: u32,
    pub endpoint_silence_ms: u32,
    /// stub 实现用：能量阈值，> 此值视为语音
    pub energy_threshold: f32,
    /// 真实实现用：Silero 神经网络分类阈值（0.0~1.0），> 此值视为语音
    pub silero_threshold: f32,
    /// 真实实现用：最短语音段长度（秒），过滤极短噪声
    pub min_speech_duration_s: f32,
    /// 真实实现用：VAD 内部缓冲秒数（>= 一句最长发声 + 余量）
    pub buffer_size_s: f32,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16000,
            endpoint_silence_ms: 500,
            energy_threshold: 0.01,
            silero_threshold: 0.5,
            min_speech_duration_s: 0.25,
            buffer_size_s: 60.0,
        }
    }
}

// ─── stub 路径（默认） ────────────────────────────────────────────────────
//
// 不开 real-asr feature 时，VadEngine 用最简能量门 + 静默计数实现，
// 保留原 stub 行为不变（19 个默认测试依赖此行为）。

#[cfg(not(feature = "real-asr"))]
pub struct VadEngine {
    cfg: VadConfig,
    in_speech: bool,
    silence_samples: u32,
}

#[cfg(not(feature = "real-asr"))]
impl VadEngine {
    pub fn new(_model_path: &str) -> crate::Result<Self> {
        Self::new_with_config(VadConfig::default(), _model_path)
    }

    pub fn new_with_config(cfg: VadConfig, _model_path: &str) -> crate::Result<Self> {
        Ok(Self { cfg, in_speech: false, silence_samples: 0 })
    }

    pub fn process(&mut self, samples: &[f32]) -> VadState {
        if samples.is_empty() {
            return if self.in_speech { VadState::Speech } else { VadState::Silence };
        }

        let energy = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
        let is_speech = energy > self.cfg.energy_threshold;

        let endpoint_thresh = self.cfg.endpoint_silence_ms * self.cfg.sample_rate / 1000;

        if is_speech {
            self.in_speech = true;
            self.silence_samples = 0;
            VadState::Speech
        } else if self.in_speech {
            self.silence_samples += samples.len() as u32;
            if self.silence_samples >= endpoint_thresh {
                self.in_speech = false;
                self.silence_samples = 0;
                VadState::Endpoint
            } else {
                VadState::Speech // 短静默仍视为说话中
            }
        } else {
            VadState::Silence
        }
    }

    pub fn reset(&mut self) {
        self.in_speech = false;
        self.silence_samples = 0;
    }
}

// ─── real-asr 路径：sherpa-onnx Silero-VAD ─────────────────────────────────
//
// sherpa-onnx 0.1.13 的 VoiceActivityDetector API（见 docs.rs）：
//   create(&VadModelConfig, buffer_size_in_seconds: f32) -> Option<Self>
//   accept_waveform(&self, &[f32])
//   detected(&self) -> bool      // 当前是否处在语音中
//   is_empty(&self) -> bool      // 完整语音段队列是否为空
//   front(&self) -> Option<SpeechSegment>
//   pop(&self)
//   flush(&self) / clear(&self) / reset(&self)
//
// 注意：VoiceActivityDetector 是 !Send / !Sync（持有 C 句柄）。
// 但本工程的所有调用走 `OnceLock<Mutex<Option<Pipeline>>>` 串行执行，
// VAD 句柄实际不并发访问 — 因此用 `SendVad` 新型包装并 `unsafe impl Send`。
// （sherpa-onnx 的 C VAD 句柄按 sherpa 官方示例可在 Tokio 多线程 runtime 中
// 串行使用，状态机内部不依赖线程局部存储。）

#[cfg(feature = "real-asr")]
mod real {
    use super::{VadConfig, VadState};
    use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

    /// 包装 VoiceActivityDetector 以满足 Pipeline 的 Send 需求。
    /// 句柄在工程内仅串行访问（OnceLock<Mutex<Pipeline>>）。
    pub(super) struct SendVad(pub(super) VoiceActivityDetector);
    unsafe impl Send for SendVad {}

    pub(super) struct Real {
        pub vad: SendVad,
        /// 保留配置用于诊断 / 未来 reset 时重建（field 暂未读，加 allow）
        #[allow(dead_code)]
        pub cfg: VadConfig,
        /// 本次 process 调用消耗的累计样本数（仅用于诊断 / endpoint_ms 估算）
        #[allow(dead_code)]
        pub total_samples: u64,
    }

    impl Real {
        pub fn new(cfg: VadConfig, model_path: &str) -> crate::Result<Self> {
            let silero = SileroVadModelConfig {
                model: Some(model_path.to_string()),
                threshold: cfg.silero_threshold,
                min_silence_duration: cfg.endpoint_silence_ms as f32 / 1000.0,
                min_speech_duration: cfg.min_speech_duration_s,
                window_size: 512, // Silero 推荐：16kHz → 512 样本/窗
                max_speech_duration: 20.0,
                ..Default::default()
            };
            let vad_cfg = VadModelConfig {
                silero_vad: silero,
                sample_rate: cfg.sample_rate as i32,
                num_threads: 1,
                provider: Some("cpu".to_string()),
                debug: false,
                ..Default::default()
            };

            let detector = VoiceActivityDetector::create(&vad_cfg, cfg.buffer_size_s)
                .ok_or_else(|| anyhow::anyhow!(
                    "sherpa-onnx VoiceActivityDetector::create failed (model_path={model_path})"
                ))?;

            Ok(Self {
                vad: SendVad(detector),
                cfg,
                total_samples: 0,
            })
        }

        pub fn process(&mut self, samples: &[f32]) -> VadState {
            if samples.is_empty() {
                // 空 chunk：仅汇报当前活跃状态，不调用 accept_waveform 防止扰动
                return if self.vad.0.detected() { VadState::Speech } else { VadState::Silence };
            }
            self.total_samples = self.total_samples.saturating_add(samples.len() as u64);

            // 推入新音频；Silero 内部按 window_size 切分
            self.vad.0.accept_waveform(samples);

            // 若有完整语音段出队 → 说明刚好经历了一次完整的"开始-结束"
            // → 此时静默 >= min_silence_duration，对应外部 Endpoint 状态。
            // 我们 pop 掉队首段（音频已被上层缓冲在 utterance_buf 中），保证下次
            // is_empty() 反映"是否有新完成段"。
            if !self.vad.0.is_empty() {
                self.vad.0.pop();
                return VadState::Endpoint;
            }

            if self.vad.0.detected() {
                VadState::Speech
            } else {
                VadState::Silence
            }
        }

        pub fn reset(&mut self) {
            // flush 把"半截"的语音段强制结束并入队；clear 清空队列；reset 抹除状态机
            self.vad.0.flush();
            self.vad.0.clear();
            self.vad.0.reset();
            self.total_samples = 0;
        }
    }
}

#[cfg(feature = "real-asr")]
pub struct VadEngine {
    inner: real::Real,
}

#[cfg(feature = "real-asr")]
impl VadEngine {
    /// 真实实现：传入 silero-vad.onnx 路径
    pub fn new(model_path: &str) -> crate::Result<Self> {
        Self::new_with_config(VadConfig::default(), model_path)
    }

    pub fn new_with_config(cfg: VadConfig, model_path: &str) -> crate::Result<Self> {
        Ok(Self { inner: real::Real::new(cfg, model_path)? })
    }

    /// 喂入一个 chunk，返回当前 VAD 状态
    pub fn process(&mut self, samples: &[f32]) -> VadState {
        self.inner.process(samples)
    }

    pub fn reset(&mut self) {
        self.inner.reset();
    }
}

// ─── 测试 ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn loud(n: usize) -> Vec<f32> { vec![0.3; n] }
    fn quiet(n: usize) -> Vec<f32> { vec![0.0; n] }

    // ─── stub 行为（默认 feature 集，必须保持不变） ───
    #[cfg(not(feature = "real-asr"))]
    #[test]
    fn endpoint_fires_after_silence() {
        let mut vad = VadEngine::new("stub").unwrap();
        assert_eq!(vad.process(&loud(1600)), VadState::Speech);
        // 不足 endpoint 阈值，仍是 Speech
        assert_eq!(vad.process(&quiet(3200)), VadState::Speech);
        // 累计够了 → Endpoint
        assert_eq!(vad.process(&quiet(8000)), VadState::Endpoint);
    }

    #[cfg(not(feature = "real-asr"))]
    #[test]
    fn silence_without_prior_speech_stays_silence() {
        let mut vad = VadEngine::new("stub").unwrap();
        assert_eq!(vad.process(&quiet(16000)), VadState::Silence);
    }

    // ─── 真实路径（占位，需要 silero-vad.onnx 才能跑） ───
    //
    // 运行方式：
    //   wget -O /tmp/silero_vad.onnx \
    //     https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx
    //   cargo test --features real-asr -- --ignored real_vad
    #[cfg(feature = "real-asr")]
    #[test]
    #[ignore = "需要 silero_vad.onnx 实模型；CI 不下模型时跳过"]
    fn real_vad_detects_loud_then_endpoints_on_silence() {
        let path = std::env::var("SILERO_VAD_PATH")
            .unwrap_or_else(|_| "/tmp/silero_vad.onnx".into());
        let mut vad = VadEngine::new(&path).expect("VAD init");

        // 1 秒"语音"（注：纯正弦/常数 0.3 在 Silero 上未必被判为 speech，
        // 真实测试请喂 wav。这里只验证 API 流不 panic / 不 deadlock）
        let speech = (0..16000)
            .map(|i| 0.3 * (i as f32 * 2.0 * std::f32::consts::PI * 220.0 / 16000.0).sin())
            .collect::<Vec<_>>();
        for chunk in speech.chunks(512) {
            let _ = vad.process(chunk);
        }
        // 1 秒静默 → 应至少出现一次 Endpoint
        let mut saw_endpoint = false;
        for chunk in quiet(16000).chunks(512) {
            if vad.process(chunk) == VadState::Endpoint {
                saw_endpoint = true;
            }
        }
        assert!(saw_endpoint, "真实 Silero 在 ≥500ms 静默后应触发 Endpoint");
    }

    #[cfg(feature = "real-asr")]
    #[test]
    #[ignore = "需要 silero_vad.onnx 实模型；reset 行为占位测试"]
    fn real_vad_reset_clears_state() {
        let path = std::env::var("SILERO_VAD_PATH")
            .unwrap_or_else(|_| "/tmp/silero_vad.onnx".into());
        let mut vad = VadEngine::new(&path).expect("VAD init");
        for chunk in loud(16000).chunks(512) {
            let _ = vad.process(chunk);
        }
        vad.reset();
        // reset 后第一帧静默应直接 Silence（无残留 in_speech）
        assert_eq!(vad.process(&quiet(512)), VadState::Silence);
    }
}
