//! PCM16 WAV encoding, RMS energy, silence trimming, and Adaptive Noise-Floor VAD with 350ms pre-roll.

use std::collections::VecDeque;

pub const SAMPLE_RATE_HZ: u32 = 16_000;
pub const PREROLL_MS: usize = 350;
pub const PREROLL_SAMPLES: usize = (SAMPLE_RATE_HZ as usize * PREROLL_MS) / 1000; // 5600
pub const VAD_SILENCE_MS: u64 = 700;
pub const VAD_MAX_UTTERANCE_MS: u64 = 20_000;

/// Encodes mono 16-bit signed PCM samples into a standard 44-byte RIFF/WAVE buffer.
pub fn encode_pcm16_wav(samples: &[i16], sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let riff_len = 36u32.saturating_add(data_len);
    let byte_rate = sample_rate.saturating_mul(2);

    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_len.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM format = 1
    out.extend_from_slice(&1u16.to_le_bytes()); // Mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // Block align
    out.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Computes normalized RMS amplitude in `0.0..=1.0`.
pub fn pcm16_rms(samples: &[i16]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples
        .iter()
        .map(|&s| {
            let f = f64::from(s) / 32768.0;
            f * f
        })
        .sum();
    (sum_sq / samples.len() as f64).sqrt().clamp(0.0, 1.0)
}

/// Trims leading and trailing near-silence while keeping 40 ms of padding.
pub fn trim_silence_pcm16(samples: &[i16], sample_rate: u32) -> Vec<i16> {
    if samples.is_empty() {
        return Vec::new();
    }
    let loud: i16 = 450;
    let pad = ((sample_rate as usize) * 40) / 1000;
    let mut start = 0usize;
    while start < samples.len() && samples[start].saturating_abs() < loud {
        start += 1;
    }
    if start >= samples.len() {
        return samples.to_vec();
    }
    let mut end = samples.len() - 1;
    while end > start && samples[end].saturating_abs() < loud {
        end -= 1;
    }
    let lo = start.saturating_sub(pad);
    let hi = (end + 1 + pad).min(samples.len());
    samples[lo..hi].to_vec()
}

/// Adaptive noise-floor Voice Activity Detector with 350ms ring pre-roll and PTT support.
#[derive(Debug)]
pub struct AdaptiveVad {
    preroll: VecDeque<i16>,
    active_buf: Vec<i16>,
    noise_floor: f64,
    speaking: bool,
    onset_streak: u32,
    silence_ms: u64,
    utterance_ms: u64,
    ptt_active: bool,
    ptt_buf: Vec<i16>,
}

impl Default for AdaptiveVad {
    fn default() -> Self {
        Self {
            preroll: VecDeque::with_capacity(PREROLL_SAMPLES + 512),
            active_buf: Vec::new(),
            noise_floor: 0.006,
            speaking: false,
            onset_streak: 0,
            silence_ms: 0,
            utterance_ms: 0,
            ptt_active: false,
            ptt_buf: Vec::new(),
        }
    }
}

impl AdaptiveVad {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_speaking(&self) -> bool {
        self.speaking || self.ptt_active
    }

    pub fn start_ptt(&mut self) {
        self.ptt_active = true;
        self.ptt_buf.clear();
        self.ptt_buf.extend(self.preroll.iter().copied());
    }

    pub fn finish_ptt(&mut self) -> Option<Vec<i16>> {
        self.ptt_active = false;
        if self.ptt_buf.is_empty() {
            return None;
        }
        let samples = std::mem::take(&mut self.ptt_buf);
        let trimmed = trim_silence_pcm16(&samples, SAMPLE_RATE_HZ);
        if trimmed.len() < (SAMPLE_RATE_HZ as usize / 6) {
            return None;
        }
        Some(trimmed)
    }

    pub fn reset_vad(&mut self) {
        self.speaking = false;
        self.onset_streak = 0;
        self.silence_ms = 0;
        self.utterance_ms = 0;
        self.active_buf.clear();
    }

    fn push_preroll(&mut self, samples: &[i16]) {
        for &s in samples {
            if self.preroll.len() >= PREROLL_SAMPLES {
                self.preroll.pop_front();
            }
            self.preroll.push_back(s);
        }
    }

    /// Feeds a 16 kHz mono PCM frame (`frame_ms`, typically 30 ms).
    /// Returns `(normalized_level, completed_utterance_samples)` when a VAD utterance finishes.
    pub fn feed(&mut self, samples: &[i16], frame_ms: u64) -> (f64, Option<Vec<i16>>) {
        let rms = pcm16_rms(samples);
        let level = (rms / 0.14).clamp(0.0, 1.0);

        if self.ptt_active {
            self.ptt_buf.extend_from_slice(samples);
            self.push_preroll(samples);
            return (level, None);
        }

        let thresh = (self.noise_floor * 2.6).clamp(0.014, 0.09);
        let is_speech = rms >= thresh;

        if !self.speaking {
            if is_speech {
                self.onset_streak += 1;
                if self.onset_streak >= 2 {
                    self.speaking = true;
                    self.silence_ms = 0;
                    self.utterance_ms = frame_ms;
                    self.active_buf.clear();
                    self.active_buf.extend(self.preroll.iter().copied());
                    self.active_buf.extend_from_slice(samples);
                }
            } else {
                self.onset_streak = 0;
                self.noise_floor = (self.noise_floor * 0.94 + rms * 0.06).clamp(0.002, 0.035);
            }
            self.push_preroll(samples);
            return (level, None);
        }

        self.active_buf.extend_from_slice(samples);
        self.utterance_ms = self.utterance_ms.saturating_add(frame_ms);
        if is_speech {
            self.silence_ms = 0;
        } else {
            self.silence_ms = self.silence_ms.saturating_add(frame_ms);
        }
        self.push_preroll(samples);

        if self.silence_ms >= VAD_SILENCE_MS || self.utterance_ms >= VAD_MAX_UTTERANCE_MS {
            let captured = std::mem::take(&mut self.active_buf);
            self.reset_vad();
            let trimmed = trim_silence_pcm16(&captured, SAMPLE_RATE_HZ);
            if trimmed.len() >= (SAMPLE_RATE_HZ as usize / 5) {
                return (level, Some(trimmed));
            }
        }

        (level, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_and_adaptive_vad_preroll_work() {
        let samples = vec![1000i16; 480];
        let wav = encode_pcm16_wav(&samples, 16_000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 480 * 2);

        let mut vad = AdaptiveVad::new();
        let quiet = vec![40i16; 480];
        let loud = vec![6000i16; 480];

        // Seed pre-roll with quiet frames
        for _ in 0..5 {
            let (_, done) = vad.feed(&quiet, 30);
            assert!(done.is_none());
        }
        // Trigger onset (2 loud frames)
        vad.feed(&loud, 30);
        vad.feed(&loud, 30);
        assert!(vad.is_speaking());

        // Sustain speech then silence until 700ms cutoff
        for _ in 0..8 {
            vad.feed(&loud, 30);
        }
        let mut finished = None;
        for _ in 0..30 {
            let (_, out) = vad.feed(&quiet, 30);
            if out.is_some() {
                finished = out;
                break;
            }
        }
        let utt = finished.expect("VAD should emit completed utterance");
        assert!(utt.len() >= 480 * 8);
    }

    #[test]
    fn ptt_mode_captures_preroll_and_held_audio() {
        let mut vad = AdaptiveVad::new();
        let pre = vec![800i16; 480];
        vad.feed(&pre, 30);
        vad.start_ptt();
        for _ in 0..10 {
            vad.feed(&vec![3000i16; 480], 30);
        }
        let out = vad.finish_ptt().expect("PTT audio");
        assert!(out.len() >= 480 * 10);
    }
}
