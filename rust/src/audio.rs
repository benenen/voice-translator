// 音频缓冲与 WAV 编解码

use std::collections::VecDeque;

/// 简易环形缓冲：FIFO，容量超出自动丢弃最早样本
pub struct RingBuffer<T: Copy + Default> {
    inner: VecDeque<T>,
    capacity: usize,
}

impl<T: Copy + Default> RingBuffer<T> {
    pub fn new(capacity: usize) -> Self {
        Self { inner: VecDeque::with_capacity(capacity), capacity }
    }

    pub fn write(&mut self, samples: &[T]) {
        for &s in samples {
            if self.inner.len() >= self.capacity {
                self.inner.pop_front();
            }
            self.inner.push_back(s);
        }
    }

    pub fn len(&self) -> usize { self.inner.len() }
    pub fn is_empty(&self) -> bool { self.inner.is_empty() }
    pub fn clear(&mut self) { self.inner.clear(); }

    /// 读取最近 n 个样本（不消费）
    pub fn read_last(&self, n: usize) -> Vec<T> {
        let take = n.min(self.inner.len());
        let start = self.inner.len() - take;
        self.inner.iter().skip(start).copied().collect()
    }

    pub fn drain_all(&mut self) -> Vec<T> {
        self.inner.drain(..).collect()
    }
}

/// 16-bit PCM ↔ f32 转换
pub fn pcm16_to_f32(pcm: &[i16]) -> Vec<f32> {
    pcm.iter().map(|&s| s as f32 / 32768.0).collect()
}

pub fn f32_to_pcm16(samples: &[f32]) -> Vec<i16> {
    samples.iter()
        .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
        .collect()
}

/// 将 f32 PCM 编码为 WAV 字节流 (单声道 16-bit)
pub fn encode_wav(samples: &[f32], sample_rate: u32) -> Vec<u8> {
    let pcm = f32_to_pcm16(samples);
    let data_size = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_size as usize);

    // RIFF header
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_size).to_le_bytes());
    out.extend_from_slice(b"WAVE");

    // fmt chunk
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());      // chunk size
    out.extend_from_slice(&1u16.to_le_bytes());       // PCM format
    out.extend_from_slice(&1u16.to_le_bytes());       // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes());       // block align
    out.extend_from_slice(&16u16.to_le_bytes());      // bits per sample

    // data chunk
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_size.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_fifo_evicts_oldest() {
        let mut rb = RingBuffer::<i16>::new(3);
        rb.write(&[1, 2, 3, 4, 5]);
        assert_eq!(rb.read_last(3), vec![3, 4, 5]);
    }

    #[test]
    fn pcm_roundtrip() {
        let pcm = vec![0, 16384, -16384, 32767, -32768];
        let f = pcm16_to_f32(&pcm);
        let back = f32_to_pcm16(&f);
        for (a, b) in pcm.iter().zip(back.iter()) {
            assert!((a - b).abs() <= 1, "pcm roundtrip drift > 1: {a} vs {b}");
        }
    }

    #[test]
    fn wav_header_44_bytes() {
        let wav = encode_wav(&[0.0; 100], 16000);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 200);
    }
}
