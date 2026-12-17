//! Speech to text with OpenAI's Whisper model, run by candle (pure Rust).
//!
//! The clip's speech is found first (see `score::find_speech`), and each
//! stretch is transcribed on its own, split into sentences where Whisper
//! hears them. Every word is then timed from Whisper's cross-attention (the
//! method of OpenAI's `word_timestamps`): the decoder's alignment heads look
//! at the part of the audio each word is in, and a shortest path through
//! their attention gives each word's start and end. Words of any text can be
//! timed the same way, so a line can be split at the word the user picks.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use candle_core::{D, Device, IndexOp, Tensor};
use candle_nn::VarBuilder;
use candle_nn::ops::softmax;
use candle_transformers::models::whisper::{self as m, Config, audio::pcm_to_mel};

use crate::whisper_model::Whisper;

/// A Whisper model the host can download, pinned to one revision of
/// OpenAI's repository on Hugging Face, with its files' SHA-256.
pub struct SpeechModel {
    pub id: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub size_mb: u32,
    revision: &'static str,
    /// (file, sha256)
    files: [(&'static str, &'static str); 4],
}

impl SpeechModel {
    pub fn dir(&self, models: &Path) -> std::path::PathBuf {
        models.join(format!("whisper-{}", self.id))
    }

    /// Each file's name, URL and SHA-256.
    pub fn files(&self) -> impl Iterator<Item = (&'static str, String, &'static str)> + '_ {
        self.files.iter().map(move |(name, sha)| {
            let url = format!("https://huggingface.co/openai/whisper-{}/resolve/{}/{name}", self.id, self.revision);
            (*name, url, *sha)
        })
    }

    pub fn downloaded(&self, models: &Path) -> bool {
        self.files.iter().all(|(name, _)| self.dir(models).join(name).exists())
    }
}

const TOKENIZER: (&str, &str) = ("tokenizer.json", "27fc476bfe7f17299480be2273fc0608e4d5a99aba2ab5dec5374b4482d1a566");

/// The speech models to choose from, smallest first. Times are for a minute
/// of speech on a 4-core CPU; a gaming PC is quicker.
pub const MODELS: [SpeechModel; 5] = [
    SpeechModel {
        id: "tiny",
        name: "Tiny",
        note: "Fastest, often wrong. About 10 seconds a minute.",
        size_mb: 150,
        revision: "169d4a4341b33bc18d8881c4b69c2e104e1cc0af",
        files: [
            ("config.json", "ffdccec4f3211f4c63310f2b7098f309fe70f3952cedc5e4d11e43f5b2379b98"),
            ("generation_config.json", "a5d5325911f16e74001a72fa13d6e208eee51548f994646de1f4b4cc8b35b512"),
            TOKENIZER,
            ("model.safetensors", "7ebd0e69e78190ffe1438491fa05cc1f5c1aa3a4c4db3bc1723adbb551ea2395"),
        ],
    },
    SpeechModel {
        id: "base",
        name: "Base",
        note: "Fast, good on clear speech. About 30 seconds a minute.",
        size_mb: 290,
        revision: "e37978b90ca9030d5170a5c07aadb050351a65bb",
        files: [
            ("config.json", "a153c53883a6799b6f056b4a8d1a515c9926d03994682ba88a7616618d7da0c1"),
            ("generation_config.json", "444b3f636d2fff89dd9ecf549e2a085b61f7ff0fa0246d4628bac6a3b8cc9ba4"),
            TOKENIZER,
            ("model.safetensors", "07cadb9f25677c8d50df603e66a98fbd842cce45047139baeb16e6219a1e807b"),
        ],
    },
    SpeechModel {
        id: "small",
        name: "Small",
        note: "Recommended: accurate, even on shouted or muttered lines. About a minute a minute.",
        size_mb: 970,
        revision: "973afd24965f72e36ca33b3055d56a652f456b4d",
        files: [
            ("config.json", "e6a2b489da1b5aed65a8eb8d1e7466fa867ad5643a8bc138ba708bd56b2875c4"),
            ("generation_config.json", "71565b8ef50d0bf7a1193ed4bbed195b94e70c18894d81bba2f1233dcec3ab53"),
            TOKENIZER,
            ("model.safetensors", "1d7734884874f1a1513ed9aa760a4f8e97aaa02fd6d93a3a85d27b2ae9ca596b"),
        ],
    },
    SpeechModel {
        id: "large-v3-turbo",
        name: "Large turbo",
        note: "Most accurate, and better with accents and other languages. Slow without a strong CPU.",
        size_mb: 1620,
        revision: "41f01f3fe87f28c78e2fbf8b568835947dd65ed9",
        files: [
            ("config.json", "c5b526b3e3cd64cd8940dabb45e8ba726629e22d8ed389c29b552f9140daf04a"),
            ("generation_config.json", "cce11bfe3aaa6ae9e072ea2637caaec8795e68d9b67e655a5af16ee509681a4c"),
            ("tokenizer.json", "297b13372ac43916285644fb9687add3cc62ee2a1adb60da3dc25cc94c1871fd"),
            ("model.safetensors", "542566a422ae4f3fd23f1ba11add198fca01bbf82e66e6a2857b3f608b1eb9d1"),
        ],
    },
    SpeechModel {
        id: "medium",
        name: "Medium",
        note: "Accurate but the slowest by far; Large turbo is usually the better pick.",
        size_mb: 3060,
        revision: "abdf7c39ab9d0397620ccaea8974cc764cd0953e",
        files: [
            ("config.json", "18706810eb740d1dc54d1db181358d5f8578600d0f449e51dfd4798c0223a1f5"),
            ("generation_config.json", "503290bc2da3923915d96a96ab96ddaa76e7ea18fbd4c5c1822a2947c82c86db"),
            TOKENIZER,
            ("model.safetensors", "62f73550fa6db24b0c6f6c5962bd0dae80fa644e93cde9cd9c3792971b47fd28"),
        ],
    },
];

pub const DEFAULT_MODEL: &str = "small";

pub fn model(id: &str) -> Option<&'static SpeechModel> {
    MODELS.iter().find(|m| m.id == id)
}

/// A stretch of audio to transcribe, in seconds.
#[derive(Debug, Clone)]
pub struct Window {
    pub start: f64,
    pub end: f64,
    /// Split it where Whisper hears separate sentences. Off for lines the
    /// user placed: those keep one text.
    pub split: bool,
}

/// Text heard, with its time in the clip.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Heard {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Transcribes each window of 16 kHz mono audio. Returns what was heard in
/// each, in order. The language is detected once, from the longest window.
pub fn transcribe_windows(
    transcriber: &mut Transcriber,
    samples: &[f32],
    windows: &[Window],
    mut progress: impl FnMut(f32),
) -> Result<Vec<Vec<Heard>>> {
    let rate = m::SAMPLE_RATE as f64;
    // A little room either side, as words often start before the sound is loud.
    let bounds = |w: &Window| {
        let a = (((w.start - 0.15) * rate).max(0.0) as usize).min(samples.len());
        let b = (((w.end + 0.15) * rate) as usize).clamp(a, samples.len());
        (a, b)
    };
    let Some(longest) = windows.iter().max_by(|a, b| (a.end - a.start).total_cmp(&(b.end - b.start))) else {
        return Ok(Vec::new());
    };
    let (a, b) = bounds(longest);
    let language = transcriber.detect_language(&samples[a..b.min(a + m::N_SAMPLES)])?;

    let total: usize = windows.iter().map(|w| bounds(w).1 - bounds(w).0).sum::<usize>().max(1);
    let mut done = 0usize;
    let mut results = Vec::with_capacity(windows.len());
    for w in windows {
        let (wa, wb) = bounds(w);
        let mut heard: Vec<Heard> = Vec::new();
        let mut seek = wa;
        while seek + (0.3 * rate) as usize <= wb {
            let end = (seek + m::N_SAMPLES).min(wb);
            let decoded = transcriber.decode(&samples[seek..end], language)?;
            let t0 = seek as f64 / rate;
            let length = (end - seek) as f64 / rate;
            let mut pieces = decoded.pieces;
            let mut next = end;
            // Whisper read past the end of a 30 s chunk: carry on from the
            // last sentence it finished, so no sentence is cut in two.
            if end < wb {
                match pieces.last() {
                    Some(Piece { end: None, start, .. }) if *start > 1.0 => {
                        next = seek + (start * rate) as usize;
                        pieces.pop();
                    }
                    Some(Piece { end: Some(e), .. }) if *e > 1.0 && *e < length - 0.5 => {
                        next = seek + (e * rate) as usize;
                    }
                    _ => {}
                }
            }
            if decoded.likely_real {
                for p in pieces {
                    let text = p.text.trim().to_string();
                    if text.chars().any(char::is_alphanumeric) {
                        let end = p.end.unwrap_or(length).max(p.start + 0.2);
                        heard.push(Heard { start: t0 + p.start, end: t0 + end, text });
                    }
                }
            }
            done += next - seek;
            progress((done as f32 / total as f32).min(1.0));
            seek = next;
        }
        done += wb.saturating_sub(seek);
        results.push(fit(w, heard));
    }
    Ok(results)
}

/// Fits what was heard to its window: one text for a line the user placed;
/// otherwise the window's own edges, which come from the audio and are more
/// exact than Whisper's, where they are close.
fn fit(w: &Window, mut heard: Vec<Heard>) -> Vec<Heard> {
    if heard.is_empty() {
        return heard;
    }
    if !w.split || heard.len() == 1 {
        let text = heard.iter().map(|h| h.text.as_str()).collect::<Vec<_>>().join(" ");
        if !w.split {
            return vec![Heard { start: w.start, end: w.end, text }];
        }
    }
    let round = |t: f64| (t * 100.0).round() / 100.0;
    let last = heard.len() - 1;
    if (heard[0].start - w.start).abs() < 0.5 {
        heard[0].start = w.start;
    }
    if (heard[last].end - w.end).abs() < 0.5 {
        heard[last].end = w.end;
    }
    for h in &mut heard {
        // A sentence Whisper split from the one before can start in lower case.
        let mut chars = h.text.chars();
        if let Some(first) = chars.next().filter(|c| c.is_lowercase()) {
            h.text = first.to_uppercase().chain(chars).collect();
        }
        h.start = round(h.start.max(w.start - 0.15).max(0.0));
        h.end = round(h.end.min(w.end + 0.15)).max(h.start + 0.2);
    }
    heard
}

/// One sentence as Whisper timed it, in seconds from the chunk start. `end`
/// is missing when the chunk ran out first.
#[derive(Debug, Clone)]
struct Piece {
    start: f64,
    end: Option<f64>,
    text: String,
}

/// A word and when it is spoken, in seconds.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

/// Whisper-small's alignment heads, for when the model folder lacks its
/// generation_config.json: (layer, head) pairs of the decoder whose
/// cross-attention follows the words.
const DEFAULT_ALIGNMENT_HEADS: [(usize, usize); 10] =
    [(5, 3), (5, 9), (8, 0), (8, 4), (8, 7), (8, 8), (9, 0), (9, 7), (9, 9), (10, 5)];
/// Encoder frames per second.
const FRAMES_PER_SECOND: f64 = 50.0;

struct Decoded {
    pieces: Vec<Piece>,
    /// False for what is likely noise or music that Whisper put words to
    /// ("Thank you.", "♪").
    likely_real: bool,
}

pub struct Transcriber {
    model: Whisper,
    tokens: Tokens,
    filters: Vec<f32>,
    suppress: Tensor,
    device: Device,
    heads: Vec<(usize, usize)>,
}

impl Transcriber {
    pub fn load(dir: &Path) -> Result<Self> {
        let device = Device::Cpu;
        let config: Config = serde_json::from_slice(&std::fs::read(dir.join("config.json"))?)
            .context("read the speech model's settings")?;
        let tokens = Tokens::load(&dir.join("tokenizer.json"))?;
        // SAFETY: the file is ours and is not changed while it is mapped.
        let vb = unsafe { VarBuilder::from_mmaped_safetensors(&[dir.join("model.safetensors")], m::DTYPE, &device)? };
        let model = Whisper::load(&vb, config.clone()).context("load the speech model")?;
        #[derive(serde::Deserialize)]
        struct Generation {
            #[serde(default)]
            alignment_heads: Vec<(usize, usize)>,
            #[serde(default)]
            suppress_tokens: Vec<u32>,
        }
        let generation: Option<Generation> =
            std::fs::read(dir.join("generation_config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        // Newer models keep these in generation_config.json only.
        let suppressed = match &generation {
            Some(g) if config.suppress_tokens.is_empty() => g.suppress_tokens.clone(),
            _ => config.suppress_tokens.clone(),
        };
        let heads = generation
            .map(|g| g.alignment_heads)
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| DEFAULT_ALIGNMENT_HEADS.to_vec());
        let suppress: Vec<f32> = (0..config.vocab_size as u32)
            .map(|i| if suppressed.contains(&i) { f32::NEG_INFINITY } else { 0.0 })
            .collect();
        let suppress = Tensor::new(suppress.as_slice(), &device)?;
        let filters = mel_filters(config.num_mel_bins, m::N_FFT, m::SAMPLE_RATE);
        Ok(Self { model, tokens, filters, suppress, device, heads })
    }

    /// The log-mel spectrogram of up to 30 s of 16 kHz audio, padded to 30 s
    /// as Whisper expects.
    fn mel(&self, samples: &[f32]) -> Result<Tensor> {
        let samples = &samples[..samples.len().min(m::N_SAMPLES)];
        let n_mels = self.model.config.num_mel_bins;
        let mel = pcm_to_mel(&self.model.config, samples, &self.filters);
        let frames = mel.len() / n_mels;
        let mel = Tensor::from_vec(mel, (1, n_mels, frames), &self.device)?;
        Ok(mel.narrow(2, 0, frames.min(m::N_FRAMES))?)
    }

    /// Which language is spoken in this audio (16 kHz mono).
    pub fn detect_language(&mut self, samples: &[f32]) -> Result<u32> {
        let mel = self.mel(samples)?;
        let features = self.model.encoder.forward(&mel, true)?;
        self.language_of(&features)
    }

    fn language_of(&mut self, features: &Tensor) -> Result<u32> {
        let ids: Vec<u32> = self.tokens.languages.iter().map(|(_, id)| *id).collect();
        let tokens = Tensor::new(&[[self.tokens.sot]], &self.device)?;
        let ys = self.model.decoder.forward(&tokens, features, true)?;
        let logits = self.model.decoder.final_linear(&ys.i(..1)?)?.i(0)?.i(0)?;
        let logits = logits.index_select(&Tensor::new(ids.as_slice(), &self.device)?, 0)?;
        let probs: Vec<f32> = softmax(&logits, D::Minus1)?.to_vec1()?;
        let best = probs.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i);
        tracing::info!("language: {} ({:.0}%)", self.tokens.languages[best].0, probs[best] * 100.0);
        Ok(ids[best])
    }

    /// Transcribes up to 30 s of 16 kHz mono audio greedily, with Whisper's
    /// timestamps, following the rules of OpenAI's decoder.
    fn decode(&mut self, samples: &[f32], language: u32) -> Result<Decoded> {
        let mel = self.mel(samples)?;
        let features = self.model.encoder.forward(&mel, true)?;
        let prefix = [self.tokens.sot, language, self.tokens.transcribe];
        let (eot, ts) = (self.tokens.eot as usize, self.tokens.no_timestamps as usize + 1);
        // Timestamps are every 20 ms; none past the end of the audio.
        let last_ts = ts + ((samples.len() as f64 / m::SAMPLE_RATE as f64 / 0.02).ceil() as usize).min(1500);
        let mut tokens = prefix.to_vec();
        let mut no_speech = 0.0;
        let mut sum_logprob = 0.0;
        let mut text_tokens = 0usize;
        for i in 0..self.model.config.max_target_positions / 2 {
            let input = Tensor::new(tokens.as_slice(), &self.device)?.unsqueeze(0)?;
            let ys = self.model.decoder.forward(&input, &features, i == 0)?;
            if i == 0 {
                let logits = self.model.decoder.final_linear(&ys.i(..1)?)?.i(0)?.i(0)?;
                no_speech = softmax(&logits, 0)?.i(self.tokens.no_speech as usize)?.to_scalar::<f32>()? as f64;
            }
            let (_, len, _) = ys.dims3()?;
            let logits = self.model.decoder.final_linear(&ys.i((..1, len - 1..))?)?.i(0)?.i(0)?;
            let mut v: Vec<f32> = logits.broadcast_add(&self.suppress)?.to_vec1()?;
            let size = v.len();
            let none = f32::NEG_INFINITY;
            v[ts - 1] = none;
            v[last_ts.min(size)..].fill(none);
            let seq = &tokens[prefix.len()..];
            let is_ts = |t: u32| t as usize >= ts;
            if seq.is_empty() {
                // Start with a timestamp, within the first second.
                v[..ts].fill(none);
                v[(ts + 51).min(size)..].fill(none);
            } else {
                let last_was_ts = is_ts(seq[seq.len() - 1]);
                let before_was_ts = seq.len() < 2 || is_ts(seq[seq.len() - 2]);
                if last_was_ts {
                    if before_was_ts {
                        v[ts..].fill(none); // a sentence starts: words next
                    } else {
                        v[..eot].fill(none); // a sentence ended: a timestamp or the end next
                    }
                }
                // Timestamps never go backwards.
                if let Some(&t) = seq.iter().rev().find(|t| is_ts(**t)) {
                    let floor = if last_was_ts && !before_was_ts { t as usize } else { t as usize + 1 };
                    v[ts..floor.min(size)].fill(none);
                }
            }
            let log_probs = log_softmax(&v);
            // When a timestamp is likelier than any one word, take one.
            let ts_mass = log_sum_exp(&log_probs[ts..]);
            let best_text = log_probs[..ts].iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if ts_mass > best_text {
                v[..ts].fill(none);
            }
            let next = argmax(&v);
            if next == eot {
                break;
            }
            if next < eot {
                sum_logprob += log_probs[next].max(-30.0);
                text_tokens += 1;
            }
            tokens.push(next as u32);
            let words: Vec<u32> = tokens[prefix.len()..].iter().copied().filter(|t| (*t as usize) < eot).collect();
            if repeating(&words) {
                break;
            }
        }

        // Sentences as Whisper timed them, then each one timed again from
        // its words, which is closer.
        let mut pieces = Vec::new();
        let mut start = None;
        let mut words: Vec<u32> = Vec::new();
        let mut spans: Vec<(usize, usize)> = Vec::new();
        let mut all: Vec<u32> = Vec::new();
        for &t in &tokens[prefix.len()..] {
            if is_ts_token(t, ts) {
                let time = (t as usize - ts) as f64 * 0.02;
                if words.is_empty() {
                    start = Some(time);
                } else {
                    let text = self.tokens.decode(&words);
                    pieces.push(Piece { start: start.unwrap_or(0.0), end: Some(time), text });
                    spans.push((all.len(), all.len() + words.len()));
                    all.append(&mut words);
                    start = None;
                }
            } else if (t as usize) < eot {
                words.push(t);
            }
        }
        if !words.is_empty() {
            pieces.push(Piece { start: start.unwrap_or(0.0), end: None, text: self.tokens.decode(&words) });
            spans.push((all.len(), all.len() + words.len()));
            all.append(&mut words);
        }
        if !all.is_empty() {
            let times = self.token_times(&features, language, &all, samples.len())?;
            let breaks: Vec<usize> = spans.iter().map(|(a, _)| *a).collect();
            let words = self.tokens.group(&all, &times, &breaks);
            let limit = longest_word(words.iter().map(|(w, _)| w));
            for (piece, (a, b)) in pieces.iter_mut().zip(spans) {
                let mut mine: Vec<Word> =
                    words.iter().filter(|(_, first)| *first >= a && *first < b).map(|(w, _)| w.clone()).collect();
                tidy(&mut mine, limit);
                if let (Some(first), Some(last)) = (mine.first(), mine.last()) {
                    piece.start = first.start;
                    piece.end = Some(last.end);
                }
            }
        }
        let confidence = if text_tokens == 0 { f64::NEG_INFINITY } else { sum_logprob / text_tokens as f64 };
        let likely_real = !(no_speech > m::NO_SPEECH_THRESHOLD && confidence < m::LOGPROB_THRESHOLD);
        tracing::debug!("heard {pieces:?} no speech {no_speech:.2} confidence {confidence:.2}");
        Ok(Decoded { pieces, likely_real })
    }
}

fn is_ts_token(t: u32, ts: usize) -> bool {
    t as usize >= ts
}

fn argmax(v: &[f32]) -> usize {
    v.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i)
}

fn log_softmax(v: &[f32]) -> Vec<f64> {
    let max = v.iter().copied().fold(f32::NEG_INFINITY, f32::max) as f64;
    let sum: f64 = v.iter().map(|x| (*x as f64 - max).exp()).sum();
    let log_sum = max + sum.ln();
    v.iter().map(|x| *x as f64 - log_sum).collect()
}

fn log_sum_exp(v: &[f64]) -> f64 {
    let max = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if max == f64::NEG_INFINITY {
        return max;
    }
    max + v.iter().map(|x| (x - max).exp()).sum::<f64>().ln()
}

impl Transcriber {
    /// When each word of `text` is spoken in up to 30 s of 16 kHz mono
    /// audio, in seconds from its start.
    pub fn word_times(&mut self, samples: &[f32], text: &str) -> Result<Vec<Word>> {
        let samples = &samples[..samples.len().min(m::N_SAMPLES)];
        let encoded = self
            .tokens
            .encoder
            .encode(format!(" {}", text.trim()), false)
            .map_err(|e| anyhow!("could not read the line's words: {e}"))?;
        let tokens: Vec<u32> = encoded.get_ids().to_vec();
        if tokens.is_empty() {
            return Ok(Vec::new());
        }
        if tokens.len() > 200 {
            anyhow::bail!("the line is too long to time its words");
        }
        let mel = self.mel(samples)?;
        let features = self.model.encoder.forward(&mel, true)?;
        let language = self.language_of(&features)?;
        let times = self.token_times(&features, language, &tokens, samples.len())?;
        let mut words: Vec<Word> = self.tokens.group(&tokens, &times, &[]).into_iter().map(|(w, _)| w).collect();
        let limit = longest_word(&words);
        tidy(&mut words, limit);
        Ok(words)
    }

    /// Start and end of each text token, in seconds from the audio's start,
    /// from the alignment heads' attention while reading the tokens back.
    fn token_times(
        &mut self,
        features: &Tensor,
        language: u32,
        text: &[u32],
        samples: usize,
    ) -> Result<Vec<(f64, f64)>> {
        let mut tokens = vec![self.tokens.sot, language, self.tokens.transcribe, self.tokens.no_timestamps];
        let first = tokens.len() - 1; // the row that predicts the first word
        tokens.extend_from_slice(text);
        tokens.push(self.tokens.eot);
        let frames = (samples / m::HOP_LENGTH / 2).clamp(1, m::N_FRAMES / 2);

        for block in &mut self.model.decoder.blocks {
            if let Some(attention) = block.cross_attention() {
                attention.keep_qk = true;
            }
        }
        let input = Tensor::new(tokens.as_slice(), &self.device)?.unsqueeze(0)?;
        let result = self.model.decoder.forward(&input, features, true);
        let mut heads = Vec::new();
        for (layer, block) in self.model.decoder.blocks.iter_mut().enumerate() {
            if let Some(attention) = block.cross_attention() {
                attention.keep_qk = false;
                let qk = attention.qk.take();
                for &(l, h) in &self.heads {
                    if l == layer
                        && let Some(qk) = &qk
                    {
                        // (tokens, audio frames) for this head, up to the end of the audio.
                        let w: Vec<Vec<f32>> = qk.i((0, h))?.narrow(1, 0, frames)?.to_vec2()?;
                        heads.push(w);
                    }
                }
            }
        }
        result?;
        let rows = text.len() + 1; // from the first word's row to the last's, and the end
        let mut matrix = vec![vec![0f64; frames]; rows];
        for mut w in heads {
            for row in &mut w {
                softmax_in_place(row);
            }
            // Each frame scaled across the tokens, then smoothed over time.
            for f in 0..frames {
                let n = w.len() as f64;
                let mean = w.iter().map(|r| r[f] as f64).sum::<f64>() / n;
                let var = w.iter().map(|r| (r[f] as f64 - mean).powi(2)).sum::<f64>() / n;
                let std = var.sqrt().max(1e-10);
                for r in w.iter_mut() {
                    r[f] = ((r[f] as f64 - mean) / std) as f32;
                }
            }
            for (i, row) in w.iter().skip(first).take(rows).enumerate() {
                let smooth = median_filter(row, 7);
                for (f, v) in smooth.iter().enumerate() {
                    matrix[i][f] += *v as f64 / self.heads.len() as f64;
                }
            }
        }
        let path = dtw(&matrix);
        // The frame where the path first reaches each token's row.
        let mut starts = vec![f64::NAN; rows];
        for (row, frame) in path {
            if starts[row].is_nan() {
                starts[row] = frame as f64 / FRAMES_PER_SECOND;
            }
        }
        for i in 1..rows {
            if starts[i].is_nan() || starts[i] < starts[i - 1] {
                starts[i] = starts[i - 1];
            }
        }
        Ok((0..text.len()).map(|i| (starts[i], starts[i + 1].max(starts[i]))).collect())
    }
}

/// The longest a word should take: twice the usual length, as OpenAI's
/// decoder reckons it.
fn longest_word<'a>(words: impl IntoIterator<Item = &'a Word>) -> f64 {
    let mut lengths: Vec<f64> = words.into_iter().map(|w| w.end - w.start).filter(|d| *d > 0.0).collect();
    lengths.sort_by(f64::total_cmp);
    let median = lengths.get(lengths.len() / 2).copied().unwrap_or(0.35);
    2.0 * median.min(0.7)
}

/// The attention path stays on a word through the silence before the next,
/// and the first word starts with the audio. Words at the edges of the text
/// and of sentences are cut to `limit`, from the side that faces the silence.
fn tidy(words: &mut [Word], limit: f64) {
    let n = words.len();
    for i in 0..n {
        let after_sentence = i == 0 || words[i - 1].text.ends_with(['.', '!', '?']);
        let ends_sentence = i + 1 == n || words[i].text.ends_with(['.', '!', '?']);
        let w = &mut words[i];
        if w.end - w.start > limit {
            if after_sentence {
                w.start = w.end - limit;
            } else if ends_sentence {
                w.end = w.start + limit;
            }
        }
    }
}

fn softmax_in_place(row: &mut [f32]) {
    let max = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut sum = 0.0;
    for v in row.iter_mut() {
        *v = (*v - max).exp();
        sum += *v;
    }
    for v in row.iter_mut() {
        *v /= sum;
    }
}

/// Median over a window of `width` (odd), with the edges mirrored.
fn median_filter(row: &[f32], width: usize) -> Vec<f32> {
    let half = width / 2;
    let n = row.len() as isize;
    if n <= half as isize {
        return row.to_vec();
    }
    let at = |i: isize| {
        let i = if i < 0 {
            -i
        } else if i >= n {
            2 * (n - 1) - i
        } else {
            i
        };
        row[i.clamp(0, n - 1) as usize]
    };
    let mut window = vec![0f32; width];
    (0..n)
        .map(|i| {
            for (k, w) in window.iter_mut().enumerate() {
                *w = at(i + k as isize - half as isize);
            }
            window.sort_by(f32::total_cmp);
            window[half]
        })
        .collect()
}

/// The path from the first token and frame to the last that collects the most
/// attention, moving forward in time, in words, or both at each step.
/// Returns (token row, frame) pairs in order.
fn dtw(attention: &[Vec<f64>]) -> Vec<(usize, usize)> {
    let (n, m) = (attention.len(), attention.first().map_or(0, Vec::len));
    if n == 0 || m == 0 {
        return Vec::new();
    }
    let mut cost = vec![vec![f64::INFINITY; m + 1]; n + 1];
    let mut trace = vec![vec![0u8; m + 1]; n + 1];
    cost[0][0] = 0.0;
    for j in 1..=m {
        for i in 1..=n {
            let (c0, c1, c2) = (cost[i - 1][j - 1], cost[i - 1][j], cost[i][j - 1]);
            let (c, t) = if c0 < c1 && c0 < c2 {
                (c0, 0)
            } else if c1 < c0 && c1 < c2 {
                (c1, 1)
            } else {
                (c2, 2)
            };
            cost[i][j] = -attention[i - 1][j - 1] + c;
            trace[i][j] = t;
        }
    }
    let (mut i, mut j) = (n, m);
    let mut path = Vec::new();
    while i > 0 || j > 0 {
        path.push((i.saturating_sub(1), j.saturating_sub(1)));
        let t = if i == 0 {
            2
        } else if j == 0 {
            1
        } else {
            trace[i][j]
        };
        match t {
            0 => {
                i -= 1;
                j -= 1;
            }
            1 => i -= 1,
            _ => j -= 1,
        }
    }
    path.reverse();
    path
}

/// True when the end of `tokens` is the same run of 1–8 tokens three times
/// over: Whisper looping on itself.
fn repeating(tokens: &[u32]) -> bool {
    (1..=8).any(|n| {
        tokens.len() >= 3 * n && {
            let end = &tokens[tokens.len() - n..];
            (1..3).all(|k| &tokens[tokens.len() - (k + 1) * n..tokens.len() - k * n] == end)
        }
    }) && tokens.len() > 12
}

/// The tokenizer, enough of it to read Whisper's output: GPT-2's byte-level
/// pieces, plus the special tokens.
struct Tokens {
    pieces: Vec<Vec<u8>>,
    encoder: tokenizers::Tokenizer,
    sot: u32,
    eot: u32,
    transcribe: u32,
    no_timestamps: u32,
    no_speech: u32,
    languages: Vec<(String, u32)>,
}

impl Tokens {
    fn load(path: &Path) -> Result<Self> {
        #[derive(serde::Deserialize)]
        struct File {
            model: Model,
            added_tokens: Vec<Added>,
        }
        #[derive(serde::Deserialize)]
        struct Model {
            vocab: HashMap<String, u32>,
        }
        #[derive(serde::Deserialize)]
        struct Added {
            id: u32,
            content: String,
        }
        let file: File = serde_json::from_slice(&std::fs::read(path)?).context("read the speech model's words")?;
        let bytes = byte_decoder();
        let size = file.model.vocab.values().chain(file.added_tokens.iter().map(|a| &a.id)).max().map_or(0, |m| m + 1);
        let mut pieces = vec![Vec::new(); size as usize];
        for (piece, id) in &file.model.vocab {
            pieces[*id as usize] = piece.chars().filter_map(|c| bytes.get(&c).copied()).collect();
        }
        let special: HashMap<&str, u32> = file.added_tokens.iter().map(|a| (a.content.as_str(), a.id)).collect();
        let find = |name: &str| special.get(name).copied().ok_or_else(|| anyhow!("the speech model has no {name}"));
        let languages = LANGUAGES
            .iter()
            .filter_map(|code| special.get(format!("<|{code}|>").as_str()).map(|id| (code.to_string(), *id)))
            .collect();
        let encoder =
            tokenizers::Tokenizer::from_file(path).map_err(|e| anyhow!("read the speech model's words: {e}"))?;
        Ok(Self {
            encoder,
            sot: find(m::SOT_TOKEN)?,
            eot: find(m::EOT_TOKEN)?,
            transcribe: find(m::TRANSCRIBE_TOKEN)?,
            no_timestamps: find(m::NO_TIMESTAMPS_TOKEN)?,
            no_speech: m::NO_SPEECH_TOKENS
                .iter()
                .find_map(|t| special.get(t).copied())
                .ok_or_else(|| anyhow!("no-speech"))?,
            pieces,
            languages,
        })
    }

    /// Groups tokens into words with the times of their tokens. A word starts
    /// at a token that begins with a space, or at one of `breaks`; the rest of
    /// a word and its punctuation belong to it, and a "word" of punctuation
    /// alone (a dash, a quote) joins the next. Returns each word and the index
    /// of its first token.
    fn group(&self, tokens: &[u32], times: &[(f64, f64)], breaks: &[usize]) -> Vec<(Word, usize)> {
        let mut words: Vec<(Vec<u32>, usize, usize)> = Vec::new(); // tokens, first, last index
        for (i, &t) in tokens.iter().enumerate() {
            let piece = self.pieces.get(t as usize).map_or(&[][..], Vec::as_slice);
            match words.last_mut() {
                Some((toks, _, last)) if piece.first() != Some(&b' ') && !breaks.contains(&i) => {
                    toks.push(t);
                    *last = i;
                }
                _ => words.push((vec![t], i, i)),
            }
        }
        let mut out: Vec<(Word, usize)> = Vec::new();
        let mut carry: Option<(String, usize)> = None;
        for (toks, first, last) in words {
            let text = self.decode(&toks).trim().to_string();
            if !text.chars().any(char::is_alphanumeric) {
                match &mut carry {
                    Some((c, _)) => *c = format!("{c} {text}"),
                    None => carry = Some((text, first)),
                }
                continue;
            }
            let (text, first) = match carry.take() {
                Some((c, f)) => (format!("{c} {text}"), f),
                None => (text, first),
            };
            out.push((Word { text, start: times[first].0, end: times[last].1 }, first));
        }
        if let Some((c, first)) = carry {
            match out.last_mut() {
                Some((w, _)) => w.text = format!("{} {c}", w.text),
                None => out.push((Word { text: c, start: times[first].0, end: times[tokens.len() - 1].1 }, first)),
            }
        }
        out
    }

    fn decode(&self, tokens: &[u32]) -> String {
        let bytes: Vec<u8> = tokens
            .iter()
            .filter(|t| **t < self.eot)
            .flat_map(|t| self.pieces.get(*t as usize).into_iter().flatten().copied())
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// GPT-2 writes each byte as a printable character; this undoes that.
fn byte_decoder() -> HashMap<char, u8> {
    let printable = |b: u8| (b'!'..=b'~').contains(&b) || (0xA1..=0xAC).contains(&b) || (0xAE..=0xFF).contains(&b);
    let mut map = HashMap::new();
    let mut extra = 0u32;
    for b in 0..=255u8 {
        let c = if printable(b) {
            char::from(b)
        } else {
            extra += 1;
            char::from_u32(255 + extra).unwrap()
        };
        map.insert(c, b);
    }
    map
}

/// The mel filterbank Whisper was trained with (librosa's, Slaney-style),
/// `n_mels` rows of `n_fft / 2 + 1`.
pub fn mel_filters(n_mels: usize, n_fft: usize, rate: usize) -> Vec<f32> {
    let f_sp = 200.0 / 3.0;
    let min_log_mel = 1000.0 / f_sp;
    let log_step = 6.4f64.ln() / 27.0;
    let hz_to_mel = |f: f64| if f >= 1000.0 { min_log_mel + (f / 1000.0).ln() / log_step } else { f / f_sp };
    let mel_to_hz = |m: f64| if m >= min_log_mel { 1000.0 * (log_step * (m - min_log_mel)).exp() } else { m * f_sp };
    let bins = n_fft / 2 + 1;
    let top = hz_to_mel(rate as f64 / 2.0);
    let points: Vec<f64> = (0..n_mels + 2).map(|i| mel_to_hz(top * i as f64 / (n_mels + 1) as f64)).collect();
    let mut filters = vec![0f32; n_mels * bins];
    for i in 0..n_mels {
        let (l, c, r) = (points[i], points[i + 1], points[i + 2]);
        let norm = 2.0 / (r - l);
        for k in 0..bins {
            let f = k as f64 * rate as f64 / n_fft as f64;
            let w = ((f - l) / (c - l)).min((r - f) / (r - c)).max(0.0);
            filters[i * bins + k] = (w * norm) as f32;
        }
    }
    filters
}

const LANGUAGES: [&str; 99] = [
    "en", "zh", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl", "ca", "nl", "ar", "sv", "it", "id", "hi", "fi",
    "vi", "he", "uk", "el", "ms", "cs", "ro", "da", "hu", "ta", "no", "th", "ur", "hr", "bg", "lt", "la", "mi", "ml",
    "cy", "sk", "te", "fa", "lv", "bn", "sr", "az", "sl", "kn", "et", "mk", "br", "eu", "is", "hy", "ne", "mn", "bs",
    "kk", "sq", "sw", "gl", "mr", "pa", "si", "km", "sn", "yo", "so", "af", "oc", "ka", "be", "tg", "sd", "gu", "am",
    "yi", "lo", "uz", "fo", "ht", "ps", "tk", "nn", "mt", "sa", "lb", "my", "bo", "tl", "mg", "as", "tt", "haw", "ln",
    "ha", "ba", "jw", "su",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_decoder_covers_every_byte() {
        let map = byte_decoder();
        assert_eq!(map.len(), 256);
        assert_eq!(map[&'Ġ'], b' ');
        assert_eq!(map[&'a'], b'a');
    }

    #[test]
    fn mel_filters_shape() {
        let f = mel_filters(80, 400, 16000);
        assert_eq!(f.len(), 80 * 201);
        // Every filter has some weight, and none reaches past Nyquist.
        for row in f.chunks(201) {
            assert!(row.iter().any(|w| *w > 0.0));
        }
    }

    #[test]
    fn dtw_follows_the_diagonal() {
        // Token 0 is heard in frames 0-2, token 1 in 3-5 (attention is
        // scaled, so it is negative where a token is not heard).
        let a = vec![vec![1.0, 1.0, 1.0, -1.0, -1.0, -1.0], vec![-1.0, -1.0, -1.0, 1.0, 1.0, 1.0]];
        let path = dtw(&a);
        let first = path.iter().find(|(r, _)| *r == 1).unwrap().1;
        assert_eq!(first, 3);
        assert_eq!(path.last(), Some(&(1, 5)));
    }

    #[test]
    fn median_keeps_steps_and_drops_spikes() {
        let row = [0.0, 0.0, 9.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
        let m = median_filter(&row, 3);
        assert_eq!(m[2], 0.0);
        assert_eq!(m[7], 1.0);
    }

    #[test]
    fn spots_loops() {
        let mut t: Vec<u32> = (0..10).collect();
        assert!(!repeating(&t));
        t.extend([5, 6, 5, 6, 5, 6]);
        assert!(repeating(&t));
    }
}
