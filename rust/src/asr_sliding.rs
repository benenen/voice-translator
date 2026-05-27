// 双层 ASR 引擎
//   实时层：Streaming Zipformer，chunk 级增量推理 + 滑窗稳定性分析
//   终稿层：VAD endpoint 触发，Cohere/SenseVoice 整句一次性识别
//
// 见 docs/plan/plan.md § 3.0 / 3.1

use std::collections::VecDeque;
use serde::{Deserialize, Serialize};

use crate::asr_router::{AsrBackend, EndpointRouter};
use crate::vad::{VadEngine, VadState};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Correction {
    pub old_text: String,
    pub new_text: String,
    pub position: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowResult {
    /// 当前完整识别文本（稳定前缀 + 临时后缀）
    pub full_text: String,
    /// 已确认的字符数（前 N 个字白色，其余黄色）
    pub stable_len: usize,
    /// 本次新增的纠错事件
    pub corrections: Vec<Correction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinalResult {
    pub text: String,
    pub model: AsrBackend,
    pub utterance_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum WindowEvent {
    /// 实时层增量结果（Zipformer 滑窗）
    Partial(WindowResult),
    /// 终稿层最终结果（Cohere/SenseVoice 整句）
    Final(FinalResult),
}

/// 实时层 trait — Streaming Zipformer 实现 / stub 实现
pub trait StreamingAsr: Send {
    /// 喂入 chunk，返回当前完整解码文本（含临时后缀）
    fn accept_chunk(&mut self, samples: &[f32]) -> crate::Result<String>;
    /// 重置流式状态（一句话结束后调用）
    fn reset(&mut self);
}

pub struct StubStreamer {
    /// stub: 每次 accept_chunk 追加固定字符，模拟"边说边出字"
    fake_text: String,
    counter: usize,
}

impl StubStreamer {
    pub fn new() -> Self { Self { fake_text: String::new(), counter: 0 } }
}

impl StreamingAsr for StubStreamer {
    fn accept_chunk(&mut self, samples: &[f32]) -> crate::Result<String> {
        if samples.is_empty() { return Ok(self.fake_text.clone()); }
        self.counter += 1;
        if self.counter % 3 == 0 && self.fake_text.chars().count() < 20 {
            self.fake_text.push('字');
        }
        Ok(self.fake_text.clone())
    }
    fn reset(&mut self) {
        self.fake_text.clear();
        self.counter = 0;
    }
}

pub struct SlidingWindowAsr {
    // ─── 实时层 ───
    streamer: Box<dyn StreamingAsr>,

    // ─── 终稿层 ───
    endpoint_router: EndpointRouter,

    // ─── VAD ───
    vad: VadEngine,

    // ─── 参数 ───
    sample_rate: u32,
    history_size: usize,

    // ─── 整句缓冲（送终稿层） ───
    utterance_buf: Vec<f32>,

    // ─── 稳定性追踪（仅实时层） ───
    result_history: VecDeque<String>,
    stable_prefix: String,
    tentative_suffix: String,
    pending_corrections: Vec<Correction>,
}

impl SlidingWindowAsr {
    pub fn new(
        streamer: Box<dyn StreamingAsr>,
        endpoint_router: EndpointRouter,
        vad: VadEngine,
        sample_rate: u32,
    ) -> Self {
        Self {
            streamer,
            endpoint_router,
            vad,
            sample_rate,
            history_size: 5,
            utterance_buf: Vec::with_capacity(16000 * 30),
            result_history: VecDeque::with_capacity(5),
            stable_prefix: String::new(),
            tentative_suffix: String::new(),
            pending_corrections: Vec::new(),
        }
    }

    /// 每个音频 chunk 调用一次（建议 32-100ms / chunk）
    pub fn on_audio(&mut self, chunk: &[f32]) -> crate::Result<Vec<WindowEvent>> {
        let mut events = Vec::new();
        let vad_state = self.vad.process(chunk);

        // 完全静默且当前没在录句 → 跳过，省 CPU
        if vad_state == VadState::Silence && self.utterance_buf.is_empty() {
            return Ok(events);
        }

        // 累积整句音频（供终稿层）
        self.utterance_buf.extend_from_slice(chunk);

        // 实时层：Zipformer 增量推理
        let partial_text = self.streamer.accept_chunk(chunk)?;
        let result = self.analyze_stability(&partial_text);
        events.push(WindowEvent::Partial(result));

        // VAD endpoint → 终稿层
        if vad_state == VadState::Endpoint {
            let utterance_ms = (self.utterance_buf.len() as f32 / self.sample_rate as f32 * 1000.0) as u32;
            let (text, backend) = self.endpoint_router.recognize(&self.utterance_buf, self.sample_rate)?;
            events.push(WindowEvent::Final(FinalResult { text, model: backend, utterance_ms }));
            self.commit_and_reset();
        }

        Ok(events)
    }

    /// 见 plan § 3.2 / 3.3 — LCS 对齐 + 跨窗口逐字投票
    fn analyze_stability(&mut self, new_text: &str) -> WindowResult {
        self.result_history.push_back(new_text.to_string());
        while self.result_history.len() > self.history_size {
            self.result_history.pop_front();
        }

        // 用最新结果作为基准，与历史每帧做 LCS 对齐，统计每个字符的稳定度
        let stable = stable_prefix_by_vote(&self.result_history, /*min_votes=*/3);
        let stable_chars: usize = stable.chars().count();
        let new_chars: Vec<char> = new_text.chars().collect();
        let stable_str: String = new_chars.iter().take(stable_chars).collect();
        let tentative_str: String = new_chars.iter().skip(stable_chars).collect();

        // 纠错检测（LCS-based）
        let corrections = if let Some(c) = detect_correction(&self.stable_prefix, &stable_str) {
            self.pending_corrections.push(c.clone());
            vec![c]
        } else {
            vec![]
        };

        self.stable_prefix = stable_str.clone();
        self.tentative_suffix = tentative_str.clone();

        WindowResult {
            full_text: new_text.to_string(),
            stable_len: stable_chars,
            corrections,
        }
    }

    /// 一句结束：重置流式状态 + 缓冲 + 稳定性历史 + 纠错记录
    /// 不 reset 会让旧句残留进新句的滑窗投票
    fn commit_and_reset(&mut self) {
        self.streamer.reset();
        self.utterance_buf.clear();
        self.result_history.clear();
        self.stable_prefix.clear();
        self.tentative_suffix.clear();
        self.pending_corrections.clear();
        self.vad.reset();
    }
}

// ─── 稳定性投票：基于最新结果，统计每个字符在历史中出现的次数 ───
fn stable_prefix_by_vote(history: &VecDeque<String>, min_votes: usize) -> String {
    if history.is_empty() { return String::new(); }
    let latest: Vec<char> = history.back().unwrap().chars().collect();

    let mut stable_len = 0;
    for i in 0..latest.len() {
        let target = latest[i];
        let votes = history.iter()
            .filter(|h| {
                let chars: Vec<char> = h.chars().collect();
                chars.get(i).map_or(false, |&c| c == target)
            })
            .count();
        if votes >= min_votes {
            stable_len += 1;
        } else {
            break;
        }
    }
    latest.iter().take(stable_len).collect()
}

// ─── LCS 长度（plan § 3.3） ───
pub fn lcs_length(a: &[char], b: &[char]) -> usize {
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 { return 0; }
    let mut prev = vec![0usize; m + 1];
    let mut curr = vec![0usize; m + 1];
    for i in 0..n {
        for j in 0..m {
            curr[j + 1] = if a[i] == b[j] {
                prev[j] + 1
            } else {
                curr[j].max(prev[j + 1])
            };
        }
        std::mem::swap(&mut prev, &mut curr);
        curr.iter_mut().for_each(|x| *x = 0);
    }
    prev[m]
}

/// 纠错检测：LCS 对齐而非纯前缀（处理"中间插入"不误报）
pub fn detect_correction(old: &str, new: &str) -> Option<Correction> {
    if old.is_empty() || new.is_empty() { return None; }
    let oc: Vec<char> = old.chars().collect();
    let nc: Vec<char> = new.chars().collect();

    let lcs = lcs_length(&oc, &nc);
    if lcs == oc.len() {
        return None;   // old 完整保留在 new 中 → 延伸/中间插入，非纠错
    }

    // 找出公共前缀（保留下来的）
    let kept = oc.iter().zip(nc.iter()).take_while(|(a, b)| a == b).count();
    let old_replaced: String = oc.iter().skip(kept).collect();
    let new_replaced: String = nc.iter().skip(kept).collect();

    Some(Correction { old_text: old_replaced, new_text: new_replaced, position: kept })
}

// ─────────────────────────────────────────────────────────────────────────────
// 实时层真实实现：Streaming Zipformer（sherpa-onnx 1.13）
//
// 调用流程对照 plan § 3.1：
//   stream.accept_waveform(sr, chunk)
//   while recognizer.is_ready(&stream) { recognizer.decode(&stream); }
//   recognizer.get_result(&stream).text
//
// reset 用 recognizer.reset(&stream) — 0.1.x 没这个方法，1.13 才有。
// ─────────────────────────────────────────────────────────────────────────────
#[cfg(feature = "real-asr")]
pub struct ZipformerStreamer {
    recognizer: sherpa_onnx::OnlineRecognizer,
    stream: sherpa_onnx::OnlineStream,
    sample_rate: i32,
}

#[cfg(feature = "real-asr")]
impl ZipformerStreamer {
    /// `model_dir` 下需含 encoder/decoder/joiner.onnx + tokens.txt。
    /// 命名沿用 sherpa-onnx 官方流式 zipformer 包的约定。
    pub fn new(model_dir: &str, sample_rate: u32) -> crate::Result<Self> {
        let join = |name: &str| format!("{}/{}", model_dir.trim_end_matches('/'), name);

        let mut config = sherpa_onnx::OnlineRecognizerConfig::default();
        config.feat_config.sample_rate = sample_rate as i32;
        config.model_config.transducer.encoder = Some(join("encoder.onnx"));
        config.model_config.transducer.decoder = Some(join("decoder.onnx"));
        config.model_config.transducer.joiner = Some(join("joiner.onnx"));
        config.model_config.tokens = Some(join("tokens.txt"));
        config.model_config.num_threads = 2;
        config.model_config.provider = Some("cpu".to_string());
        config.decoding_method = Some("greedy_search".to_string());
        // 终稿层由外层 VAD endpoint 触发，这里不要让 sherpa 内部 endpoint
        // 再去 reset stream（双 reset 会丢上下文）
        config.enable_endpoint = false;

        let recognizer = sherpa_onnx::OnlineRecognizer::create(&config)
            .ok_or_else(|| anyhow::anyhow!(
                "OnlineRecognizer::create failed (check model paths under {})",
                model_dir
            ))?;
        let stream = recognizer.create_stream();
        Ok(Self { recognizer, stream, sample_rate: sample_rate as i32 })
    }
}

#[cfg(feature = "real-asr")]
impl StreamingAsr for ZipformerStreamer {
    fn accept_chunk(&mut self, samples: &[f32]) -> crate::Result<String> {
        if samples.is_empty() {
            // 仍然回传当前累计文本（避免空 chunk 把 UI 清空）
            return Ok(self
                .recognizer
                .get_result(&self.stream)
                .map(|r| r.text)
                .unwrap_or_default());
        }
        self.stream.accept_waveform(self.sample_rate, samples);
        while self.recognizer.is_ready(&self.stream) {
            self.recognizer.decode(&self.stream);
        }
        let text = self
            .recognizer
            .get_result(&self.stream)
            .map(|r| r.text)
            .unwrap_or_default();
        Ok(text)
    }

    fn reset(&mut self) {
        // 1.13 提供了 reset(stream)，0.1.x 需要重建 stream。这里走官方 API。
        self.recognizer.reset(&self.stream);
    }
}

#[cfg(all(test, feature = "real-asr"))]
mod real_tests {
    use super::*;

    /// 占位：需要 sherpa-onnx 静态库 + 真实 zipformer 模型才能跑。
    /// 跑法：先设置 SHERPA_ONNX_LIB_DIR，再 `cargo test --features real-asr -- --ignored`
    #[test]
    #[ignore]
    fn zipformer_streamer_accepts_chunks() {
        let model_dir = std::env::var("ZIPFORMER_MODEL_DIR")
            .expect("set ZIPFORMER_MODEL_DIR to a streaming-zipformer folder");
        let mut s = ZipformerStreamer::new(&model_dir, 16000).expect("create streamer");
        let chunk = vec![0.0_f32; 1600];
        let _ = s.accept_chunk(&chunk).expect("accept_chunk");
        s.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lcs_basic() {
        let a: Vec<char> = "今田天气真".chars().collect();
        let b: Vec<char> = "今天天气真".chars().collect();
        assert_eq!(lcs_length(&a, &b), 4);  // 今/天/气/真 共 4

        let a: Vec<char> = "今天天气真".chars().collect();
        let b: Vec<char> = "今天天气真不错".chars().collect();
        assert_eq!(lcs_length(&a, &b), 5);  // 完整保留
    }

    #[test]
    fn extension_not_correction() {
        assert!(detect_correction("今天天气真", "今天天气真不错").is_none());
    }

    #[test]
    fn middle_insertion_not_correction() {
        // old 完整出现在 new 中 → 不算纠错（前缀法会误报）
        assert!(detect_correction("今天气真", "今天天气真").is_none());
    }

    #[test]
    fn character_replace_is_correction() {
        let c = detect_correction("今田天气真", "今天天气真").unwrap();
        assert_eq!(c.position, 1);
        assert_eq!(c.old_text, "田天气真");
        assert_eq!(c.new_text, "天天气真");
    }

    #[test]
    fn stable_prefix_voting() {
        let mut h: VecDeque<String> = VecDeque::new();
        h.push_back("今田".into());
        h.push_back("今天".into());
        h.push_back("今天".into());
        h.push_back("今天".into());
        // "今" 出现 4 次 ≥ 3 → stable
        // "天" 在 i=1 位置出现 3 次 ≥ 3 → stable
        // "田" 仅 1 次 → 不 stable，停在 "今天" 的 stable_len=2
        assert_eq!(stable_prefix_by_vote(&h, 3), "今天");
    }
}
