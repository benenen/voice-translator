// 翻译引擎 — NLLB-200-distilled-600M
//
// 真实实现 (real-translate feature)：tract-onnx + tokenizers
// 默认 stub：返回 "[stub-translate {src}→{tgt}] <text>"
// 见 docs/plan/plan.md § 阶段 4
//
// ───────────────────────────────────────────────────────────────────────────
//  NLLB-200 ONNX 导出步骤（plan § 4.1）
// ───────────────────────────────────────────────────────────────────────────
//
//  # 1. 安装工具链
//  pip install -U "optimum[onnxruntime]" transformers sentencepiece
//
//  # 2. 导出 encoder + decoder ONNX（含 past_key_values 变体）
//  optimum-cli export onnx \
//      --model facebook/nllb-200-distilled-600M \
//      --task text2text-generation-with-past \
//      --opset 17 \
//      --device cpu \
//      nllb-onnx/
//
//  # 导出后目录结构：
//  #   nllb-onnx/
//  #     ├── encoder_model.onnx              ← 一次性跑 (Translator::new 加载)
//  #     ├── decoder_model.onnx              ← 无 past_key_values 的首步
//  #     ├── decoder_with_past_model.onnx    ← 带 past_key_values 的增量步
//  #     ├── tokenizer.json                  ← tokenizers crate from_file()
//  #     ├── tokenizer_config.json
//  #     ├── special_tokens_map.json
//  #     └── config.json
//
//  # 3. INT8 动态量化（体积 1.2GB → ~600MB，速度 ×1.5-2）
//  optimum-cli onnxruntime quantize --avx512 --onnx_model nllb-onnx/
//
//  # 4. 校验 (Python)
//  #   from onnx import load
//  #   m = load("nllb-onnx/encoder_model.onnx")
//  #   print([(i.name, i.type.tensor_type.shape) for i in m.graph.input])
//  #   期望 encoder 输入: input_ids[bsz, seq], attention_mask[bsz, seq]
//  #   期望 encoder 输出: last_hidden_state[bsz, seq, 1024]
//  #   decoder 输入: encoder_hidden_states + decoder_input_ids (+ past_key_values.*)
//  #   decoder 输出: logits[bsz, tgt_seq, 256206] (+ present.*)
//
// ───────────────────────────────────────────────────────────────────────────

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslateResult {
    pub text: String,
    pub src_lang: String,
    pub tgt_lang: String,
}

pub trait Translator: Send + Sync {
    fn translate(&self, text: &str, src: &str, tgt: &str) -> crate::Result<String>;
}

/// FLORES-200 语言码（NLLB 用，不是 ISO-639-1 简码）
pub fn iso_to_flores(lang: &str) -> &'static str {
    match lang {
        "en" => "eng_Latn", "zh" => "zho_Hans", "ja" => "jpn_Jpan",
        "ko" => "kor_Hang", "fr" => "fra_Latn", "de" => "deu_Latn",
        "es" => "spa_Latn", "it" => "ita_Latn", "pt" => "por_Latn",
        "ru" => "rus_Cyrl", "ar" => "arb_Arab", "vi" => "vie_Latn",
        "th" => "tha_Thai", "el" => "ell_Grek", "nl" => "nld_Latn",
        "pl" => "pol_Latn", "yue" => "yue_Hant",
        _ => "eng_Latn",
    }
}

// ─── Stub 实现 ───
pub struct StubTranslator;

impl Translator for StubTranslator {
    fn translate(&self, text: &str, src: &str, tgt: &str) -> crate::Result<String> {
        if text.trim().is_empty() {
            return Ok(String::new());
        }
        Ok(format!("[stub-translate {src}→{tgt}] {text}"))
    }
}

// ─── 真实 NLLB 实现（tract-onnx 0.21 + tokenizers 0.20）───
//
// 设计说明
// --------
// HuggingFace optimum 导出 NLLB 会产出三个 ONNX：
//   * encoder_model.onnx              — encoder 一次性 forward
//   * decoder_model.onnx              — 无 past，输入 (encoder_hidden_states,
//                                       decoder_input_ids)，输出 logits
//   * decoder_with_past_model.onnx    — 带 past_key_values 的增量步
//
// 在 tract-onnx 里同时维护两份 decoder 子图、并把上一步的 `present.*` 切回下
// 一步的 `past_key_values.*`，可行但相当繁琐：每一层 self-/cross-attn 有 4 个
// 输入张量（k/v × self/cross），distilled-600M 12 层 ⇒ 48 个 past tensor，
// 需要按命名规则 (past_key_values.{i}.{decoder|encoder}.{key|value}) 一一接线，
// 且每步都要把 present 的 4-D shape 拼回，对 tract 的静态优化也不友好。
//
// 因此本版实现遵循 plan § 4.2 末尾的兜底策略 ——
//   **「先实现无 KV cache 的版本（性能差但能跑），KV cache 留 TODO」**
//
// 即每一步都把已生成的全部 token 重新喂给 `decoder_model.onnx`，取 logits 的
// 最后一个时间步做 argmax。这样：
//   - 复杂度 O(N²)（N = 输出长度），手机上 ~30 token 仍可接受
//   - 不需要维护 past_key_values 接线
//   - 走通后再切到 decoder_with_past_model.onnx 作为热点优化
//
// 性能差异预期：plan 提到「不开 KV cache 性能会差 5-10x」。
// 后续 TODO：见文件尾。

#[cfg(feature = "real-translate")]
mod real {
    use super::*;
    use anyhow::{anyhow, Context};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use tokenizers::Tokenizer;
    use tract_onnx::prelude::*;

    /// 已优化、可运行的 ONNX 模型（input shape 用 symbolic dim）
    type RunModel = SimplePlan<TypedFact, Box<dyn TypedOp>, Graph<TypedFact, Box<dyn TypedOp>>>;

    const MAX_NEW_TOKENS: usize = 256;
    #[allow(dead_code)]
    const HIDDEN_SIZE: usize = 1024; // distilled-600M d_model（切到 1.3B 改这里）

    /// 一份 decoder 子图的 I/O 槽位映射。
    /// optimum 导出的 NLLB 输入/输出名稳定：
    ///   inputs:  encoder_hidden_states / encoder_attention_mask / decoder_input_ids
    ///            / past_key_values.{i}.{decoder|encoder}.{key|value}
    ///   outputs: logits / present.{i}.{decoder|encoder}.{key|value}
    /// 不依赖位置，按名字回填到对应 slot。
    struct DecoderIO {
        encoder_hidden_idx: Option<usize>,
        encoder_attn_mask_idx: Option<usize>,
        decoder_input_ids_idx: Option<usize>,
        /// past_key_values.* 输入：name → slot
        past_kv_inputs: Vec<(String, usize)>,
        n_inputs: usize,

        logits_idx: usize,
        /// present.* 输出：name → slot（用于回收作下一步的 past_key_values）
        present_outputs: Vec<(String, usize)>,
    }

    impl DecoderIO {
        fn introspect(model: &RunModel) -> crate::Result<Self> {
            let m = model.model();
            let mut me = DecoderIO {
                encoder_hidden_idx: None,
                encoder_attn_mask_idx: None,
                decoder_input_ids_idx: None,
                past_kv_inputs: vec![],
                n_inputs: m.inputs.len(),
                logits_idx: 0,
                present_outputs: vec![],
            };
            for (i, outlet) in m.inputs.iter().enumerate() {
                let name = m.node(outlet.node).name.clone();
                match name.as_str() {
                    "encoder_hidden_states" => me.encoder_hidden_idx = Some(i),
                    "encoder_attention_mask" => me.encoder_attn_mask_idx = Some(i),
                    "decoder_input_ids" | "input_ids" => me.decoder_input_ids_idx = Some(i),
                    n if n.starts_with("past_key_values.") => {
                        me.past_kv_inputs.push((n.to_string(), i))
                    }
                    other => {
                        log::debug!("decoder ONNX 输入 slot {i} = {other}（已忽略）");
                    }
                }
            }
            let mut logits_found = false;
            for (i, outlet) in m.outputs.iter().enumerate() {
                let label = m.outlet_label(*outlet).map(|s| s.to_string())
                    .unwrap_or_else(|| m.node(outlet.node).name.clone());
                match label.as_str() {
                    "logits" => { me.logits_idx = i; logits_found = true; }
                    n if n.starts_with("present.") => {
                        me.present_outputs.push((n.to_string(), i))
                    }
                    _ => {}
                }
            }
            if !logits_found {
                // 兜底：第 0 个输出当 logits（与原 stub 行为一致）
                log::warn!("decoder ONNX 未找到名为 'logits' 的输出，使用 slot 0 作为 logits");
            }
            if me.decoder_input_ids_idx.is_none() {
                return Err(anyhow!("decoder ONNX 缺 decoder_input_ids 输入"));
            }
            Ok(me)
        }
    }

    pub struct NllbTranslator {
        encoder: Arc<RunModel>,
        /// 首步 decoder（无 past_key_values 输入）
        decoder: Arc<RunModel>,
        decoder_io: DecoderIO,
        /// KV cache decoder；存在时启用增量解码
        decoder_with_past: Option<Arc<RunModel>>,
        decoder_with_past_io: Option<DecoderIO>,
        tokenizer: Tokenizer,
        eos_id: i64,
        pad_id: i64,
    }

    impl NllbTranslator {
        /// 加载 `<model_dir>/`：
        ///   - `encoder_model.onnx`              必需
        ///   - `decoder_model.onnx`              必需（首步无 past）
        ///   - `decoder_with_past_model.onnx`    **可选**，存在则启用 KV cache（5-10x 加速）
        ///   - `tokenizer.json`                  必需
        ///
        /// 若 decoder_with_past 不存在，自动退回 O(N²) 慢路径（plan § 4.2 兜底）。
        pub fn new(model_dir: &str) -> crate::Result<Self> {
            let dir = PathBuf::from(model_dir);
            let enc_path = dir.join("encoder_model.onnx");
            let dec_path = dir.join("decoder_model.onnx");
            let dec_past_path = dir.join("decoder_with_past_model.onnx");
            let tok_path = dir.join("tokenizer.json");

            for p in [&enc_path, &dec_path, &tok_path] {
                if !p.exists() {
                    return Err(anyhow!("missing required file: {}", p.display()));
                }
            }

            let tokenizer = Tokenizer::from_file(&tok_path)
                .map_err(|e| anyhow!("load tokenizer.json: {e}"))?;
            let eos_id = tokenizer.token_to_id("</s>")
                .ok_or_else(|| anyhow!("tokenizer 缺少 </s>"))? as i64;
            let pad_id = tokenizer.token_to_id("<pad>")
                .ok_or_else(|| anyhow!("tokenizer 缺少 <pad>"))? as i64;

            let encoder = Arc::new(load_onnx(&enc_path).context("encoder")?);
            let decoder = Arc::new(load_onnx(&dec_path).context("decoder")?);
            let decoder_io = DecoderIO::introspect(&decoder)?;

            let (decoder_with_past, decoder_with_past_io) = if dec_past_path.exists() {
                let m = Arc::new(load_onnx(&dec_past_path).context("decoder_with_past")?);
                let io = DecoderIO::introspect(&m)?;
                if io.past_kv_inputs.is_empty() {
                    log::warn!("decoder_with_past_model.onnx 没暴露 past_key_values.* 输入，退回慢路径");
                    (None, None)
                } else {
                    log::info!("KV cache 启用：{} 个 past_key_values 输入", io.past_kv_inputs.len());
                    (Some(m), Some(io))
                }
            } else {
                log::info!("decoder_with_past_model.onnx 不存在，使用 O(N²) 慢路径解码");
                (None, None)
            };

            Ok(Self {
                encoder, decoder, decoder_io,
                decoder_with_past, decoder_with_past_io,
                tokenizer, eos_id, pad_id,
            })
        }

        /// plan § 4.2 完整流程
        fn run(&self, text: &str, src_flores: &str, tgt_flores: &str) -> crate::Result<String> {
            if text.trim().is_empty() {
                return Ok(String::new());
            }

            // 1. encode
            let src_token = format!("__{src_flores}__");
            let prompt = format!("{src_token} {text}");
            let encoded = self.tokenizer.encode(prompt, true)
                .map_err(|e| anyhow!("tokenizer encode: {e}"))?;
            let input_ids: Vec<i64> = encoded.get_ids().iter().map(|&x| x as i64).collect();
            let attn_mask_vec: Vec<i64> =
                encoded.get_attention_mask().iter().map(|&x| x as i64).collect();
            let seq_len = input_ids.len();
            if seq_len == 0 { return Ok(String::new()); }

            // 2. encoder forward 一次
            let ids_t = tract_ndarray::Array2::from_shape_vec((1, seq_len), input_ids)?.into_tensor();
            let mask_t = tract_ndarray::Array2::from_shape_vec((1, seq_len), attn_mask_vec.clone())?
                .into_tensor();
            let enc_outputs = self.encoder.run(tvec!(ids_t.into(), mask_t.into()))
                .context("encoder.run")?;
            let enc_hidden: TValue = enc_outputs.into_iter().next()
                .ok_or_else(|| anyhow!("encoder produced no output"))?;
            let attn_mask_tval: TValue =
                tract_ndarray::Array2::from_shape_vec((1, seq_len), attn_mask_vec)?
                    .into_tensor().into();

            // 3. decoder 自回归（greedy）— 强制首 token = tgt 语言 token
            //    NLLB decoder_start_token_id=</s>，再接 __<tgt>__ BOS
            let tgt_bos = self.tokenizer.token_to_id(&format!("__{tgt_flores}__"))
                .ok_or_else(|| anyhow!("tokenizer 缺少 __{tgt_flores}__"))? as i64;
            let mut generated: Vec<i64> = vec![self.eos_id, tgt_bos];

            // KV cache：None = 还没跑过首步；Some(map) = present_kv 已存，下一步用增量解码
            let mut past_kv: Option<HashMap<String, TValue>> = None;

            loop {
                let use_cache = self.decoder_with_past.is_some() && past_kv.is_some();
                let (model, io) = if use_cache {
                    (self.decoder_with_past.as_ref().unwrap().as_ref(),
                     self.decoder_with_past_io.as_ref().unwrap())
                } else {
                    (self.decoder.as_ref(), &self.decoder_io)
                };

                // 喂的 input_ids：用 cache 时只喂最后一个 token，否则喂全部
                let dec_ids_vec: Vec<i64> = if use_cache {
                    vec![*generated.last().unwrap()]
                } else {
                    generated.clone()
                };
                let dec_ids: TValue =
                    tract_ndarray::Array2::from_shape_vec((1, dec_ids_vec.len()), dec_ids_vec)?
                        .into_tensor().into();

                // 按 slot 顺序组装输入（按内省的索引回填）
                let mut slots: Vec<Option<TValue>> = (0..io.n_inputs).map(|_| None).collect();
                if let Some(i) = io.encoder_hidden_idx { slots[i] = Some(enc_hidden.clone()); }
                if let Some(i) = io.encoder_attn_mask_idx { slots[i] = Some(attn_mask_tval.clone()); }
                if let Some(i) = io.decoder_input_ids_idx { slots[i] = Some(dec_ids); }
                if use_cache {
                    let past = past_kv.as_ref().unwrap();
                    for (name, slot) in &io.past_kv_inputs {
                        let p = past.get(name)
                            .ok_or_else(|| anyhow!("KV cache 缺 {name}"))?
                            .clone();
                        slots[*slot] = Some(p);
                    }
                }
                let mut input_tvec: TVec<TValue> = TVec::with_capacity(io.n_inputs);
                for (i, opt) in slots.into_iter().enumerate() {
                    input_tvec.push(opt.ok_or_else(|| {
                        anyhow!("decoder 输入 slot {i} 未填（model={})", if use_cache { "with_past" } else { "first" })
                    })?);
                }

                let dec_outputs = model.run(input_tvec).context("decoder.run")?;

                // 取 logits
                let logits_tv = dec_outputs.get(io.logits_idx)
                    .ok_or_else(|| anyhow!("decoder 第 {} 输出（logits）缺失", io.logits_idx))?
                    .clone();
                let logits = logits_tv.to_array_view::<f32>()?;
                let dims = logits.shape();
                if dims.len() != 3 {
                    return Err(anyhow!("decoder logits rank != 3: {:?}", dims));
                }
                let vocab = dims[2];
                let last_step = dims[1] - 1;
                let mut best = 0usize;
                let mut best_v = f32::NEG_INFINITY;
                for v in 0..vocab {
                    let lv = logits[[0, last_step, v]];
                    if lv > best_v { best_v = lv; best = v; }
                }
                let next = best as i64;
                if next == self.eos_id || next == self.pad_id { break; }
                generated.push(next);
                if generated.len() >= MAX_NEW_TOKENS + 2 { break; }

                // 回收 present.* 作下一步的 past_key_values.*（只在 with_past 模型存在时）
                if self.decoder_with_past.is_some() {
                    let mut next_past: HashMap<String, TValue> =
                        HashMap::with_capacity(io.present_outputs.len());
                    for (present_name, out_slot) in &io.present_outputs {
                        let past_name = present_name.replacen("present.", "past_key_values.", 1);
                        let val = dec_outputs.get(*out_slot)
                            .ok_or_else(|| anyhow!("present output {present_name} 缺失"))?
                            .clone();
                        next_past.insert(past_name, val);
                    }
                    past_kv = Some(next_past);
                }
            }

            // 4. decode；跳过开头的 </s> + 语言 token
            let skip = 2usize.min(generated.len());
            let tail: Vec<u32> = generated[skip..].iter().map(|&x| x as u32).collect();
            let text = self.tokenizer.decode(&tail, true)
                .map_err(|e| anyhow!("tokenizer decode: {e}"))?;
            Ok(text)
        }
    }

    impl Translator for NllbTranslator {
        fn translate(&self, text: &str, src: &str, tgt: &str) -> crate::Result<String> {
            let src_f = iso_to_flores(src);
            let tgt_f = iso_to_flores(tgt);
            self.run(text, src_f, tgt_f)
        }
    }

    /// 加载 ONNX → 类型推断 → 优化 → 可运行
    ///
    /// 用 symbolic dim 让 batch / seq_len 动态可变（手机上 batch 恒 1，
    /// seq_len 每步递增）。
    fn load_onnx(path: &Path) -> crate::Result<RunModel> {
        let model = tract_onnx::onnx()
            .model_for_path(path)
            .with_context(|| format!("open {}", path.display()))?
            .into_typed()
            .with_context(|| format!("into_typed {}", path.display()))?
            .into_decluttered()
            .with_context(|| format!("decluttered {}", path.display()))?
            .into_optimized()
            .with_context(|| format!("optimize {}", path.display()))?
            .into_runnable()
            .with_context(|| format!("runnable {}", path.display()))?;
        Ok(model)
    }
}

#[cfg(feature = "real-translate")]
pub use real::NllbTranslator;

// ─── 翻译缓存（plan § 4.3）— 短语缓存 ───
use std::collections::HashMap;
use parking_lot::Mutex;

pub struct CachedTranslator<T: Translator> {
    inner: T,
    cache: Mutex<HashMap<(String, String, String), String>>,
    max_entries: usize,
}

impl<T: Translator> CachedTranslator<T> {
    pub fn new(inner: T, max_entries: usize) -> Self {
        Self { inner, cache: Mutex::new(HashMap::new()), max_entries }
    }
}

impl<T: Translator> Translator for CachedTranslator<T> {
    fn translate(&self, text: &str, src: &str, tgt: &str) -> crate::Result<String> {
        let key = (src.to_string(), tgt.to_string(), text.to_string());
        if let Some(hit) = self.cache.lock().get(&key) {
            return Ok(hit.clone());
        }
        let result = self.inner.translate(text, src, tgt)?;
        let mut cache = self.cache.lock();
        if cache.len() >= self.max_entries {
            // 简易淘汰：随便丢一个（生产用 LRU）
            if let Some(k) = cache.keys().next().cloned() {
                cache.remove(&k);
            }
        }
        cache.insert(key, result.clone());
        Ok(result)
    }
}

// ─── 测试 ───
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flores_mapping() {
        assert_eq!(iso_to_flores("zh"), "zho_Hans");
        assert_eq!(iso_to_flores("yue"), "yue_Hant");
        assert_eq!(iso_to_flores("unknown"), "eng_Latn");
    }

    #[test]
    fn cache_hit() {
        let t = CachedTranslator::new(StubTranslator, 10);
        let a = t.translate("hello", "en", "zh").unwrap();
        let b = t.translate("hello", "en", "zh").unwrap();
        assert_eq!(a, b);
    }

    /// 真实模型端到端冒烟测试 — 需要本地 NLLB ONNX
    ///
    /// 运行方式：
    ///   NLLB_MODEL_DIR=/path/to/nllb-onnx \
    ///     cargo test --features real-translate -- --ignored nllb_real_smoke --nocapture
    #[cfg(feature = "real-translate")]
    #[test]
    #[ignore]
    fn nllb_real_smoke() {
        let dir = std::env::var("NLLB_MODEL_DIR")
            .expect("NLLB_MODEL_DIR not set; point it at the optimum-exported nllb-onnx/ dir");
        let t = NllbTranslator::new(&dir).expect("NllbTranslator::new failed");
        let out = t.translate("你好，世界。", "zh", "en").expect("translate failed");
        eprintln!("zh→en => {out:?}");
        assert!(!out.trim().is_empty(), "translation should be non-empty");
    }
}

// ─── 后续 TODO（plan § 4.3 / 4.4）───
//
// 1. KV cache：用 decoder_with_past_model.onnx 做增量步。
//    需要：
//      - 加载第二张子图
//      - 维护 present_key_values → past_key_values 的张量回流（12 层 × 4 = 48）
//      - 首步用无 past 的 decoder，后续步走 with_past
//    预期：~5-10x 解码加速（plan § 4.3）
//
// 2. INT8 量化路径：tract 对 INT8 ONNX 支持有限，量化模型可能需要切到
//    ort crate（plan § 4.4 方案 B）。
//
// 3. Beam search（num_beams=2）：质量↑ 延迟≈2x；目前是 greedy。
//
// 4. 长句切分：>200 token 按句号/逗号切片，分段翻译并拼接（plan § 4.3）。
//
// 5. 多线程：tract 默认串行，set_input_fact + num_threads 调优；与 ASR 错峰。
//
// 6. attention_mask 完整传递：上面只把 encoder mask 用于 encoder，decoder
//    侧 cross-attn 默认全 1；如果导出的 decoder 输入显式包含
//    encoder_attention_mask，需要按 ONNX 的实际 input 顺序再补一个张量。
