//! Audio analysis: how well a take matches the original line, how loud to make
//! a take in the mix, and where the speech is in a clip.
//!
//! All of it works on loudness envelopes: the loudness of the audio 100 times
//! a second, in decibels mapped to 0 (silence, -60 dB or quieter) to 1 (full
//! scale).

use std::path::Path;

use anyhow::{Context, Result};

use crate::protocol::Segment;

pub const ENVELOPE_RATE: f64 = 100.0;
const FLOOR_DB: f32 = -60.0;

/// Mono audio and its sample rate.
pub struct Audio {
    pub samples: Vec<f32>,
    pub rate: u32,
}

impl Audio {
    /// Reads a WAV of any rate, mixing its channels down to one.
    pub fn read(path: &Path) -> Result<Self> {
        let mut reader = hound::WavReader::open(path).with_context(|| format!("open {}", path.display()))?;
        let spec = reader.spec();
        let channels = spec.channels.max(1) as usize;
        let interleaved: Vec<f32> = match (spec.sample_format, spec.bits_per_sample) {
            (hound::SampleFormat::Float, _) => reader.samples::<f32>().collect::<Result<_, _>>()?,
            (hound::SampleFormat::Int, bits) => {
                let scale = (1i64 << (bits - 1)) as f32;
                reader.samples::<i32>().map(|s| s.map(|s| s as f32 / scale)).collect::<Result<_, _>>()?
            }
        };
        let samples = interleaved.chunks(channels).map(|c| c.iter().sum::<f32>() / channels as f32).collect();
        Ok(Self { samples, rate: spec.sample_rate })
    }

    pub fn length(&self) -> f64 {
        self.samples.len() as f64 / self.rate as f64
    }

    /// The envelope from `from` seconds for `seconds`, with silence outside the audio.
    pub fn envelope(&self, from: f64, seconds: f64) -> Vec<f32> {
        let hop = self.rate as f64 / ENVELOPE_RATE;
        let window = (self.rate as f64 * 0.03) as isize;
        let count = (seconds * ENVELOPE_RATE).round().max(0.0) as usize;
        (0..count)
            .map(|i| {
                let centre = ((from * ENVELOPE_RATE + i as f64) * hop) as isize;
                let (a, b) = (centre - window / 2, centre + window / 2);
                let mut sum = 0.0f64;
                for j in a.max(0)..b.min(self.samples.len() as isize) {
                    let v = self.samples[j as usize] as f64;
                    sum += v * v;
                }
                let rms = (sum / window.max(1) as f64).sqrt() as f32;
                to_level(rms)
            })
            .collect()
    }

    /// Root-mean-square level of the louder half of the audio between `from`
    /// and `to`: roughly the level of the speech, ignoring pauses.
    pub fn speech_level(&self, from: f64, to: f64) -> f32 {
        let a = ((from * self.rate as f64) as usize).min(self.samples.len());
        let b = ((to * self.rate as f64) as usize).clamp(a, self.samples.len());
        let block = (self.rate as usize / 50).max(1);
        let mut blocks: Vec<f32> = self.samples[a..b]
            .chunks(block)
            .map(|c| (c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())
            .collect();
        if blocks.is_empty() {
            return 0.0;
        }
        blocks.sort_by(|x, y| y.total_cmp(x));
        let loud = &blocks[..blocks.len().div_ceil(2)];
        (loud.iter().map(|v| v * v).sum::<f32>() / loud.len() as f32).sqrt()
    }
}

fn to_level(rms: f32) -> f32 {
    let db = 20.0 * rms.max(1e-6).log10();
    ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
}

/// The part of the clip compared for a line: a little before and after it.
pub fn compare_window(start: f64, end: f64) -> (f64, f64) {
    ((start - 0.25).max(0.0), end + 0.5)
}

/// Scores a take against the original: how alike the two loudness envelopes
/// are (correlation), at the best small shift, less a little for being early
/// or late. 0 to 100.
pub fn score(reference: &[f32], take: &[f32]) -> u32 {
    let max_lag = (0.3 * ENVELOPE_RATE) as isize;
    let n = reference.len().min(take.len()) as isize;
    if n < 20 {
        return 0;
    }
    let mut best = (f32::MIN, 0isize);
    for lag in -max_lag..=max_lag {
        let pairs: Vec<(f32, f32)> = (0..n)
            .filter_map(|i| {
                let j = i + lag;
                (j >= 0 && j < n).then(|| (reference[i as usize], take[j as usize]))
            })
            .collect();
        let c = correlation(&pairs);
        if c > best.0 {
            best = (c, lag);
        }
    }
    let (corr, lag) = best;
    let timing = 1.0 - (lag.unsigned_abs() as f32 / ENVELOPE_RATE as f32 / 0.6).min(0.5);
    (corr.max(0.0).powf(0.8) * timing * 100.0).round().clamp(0.0, 100.0) as u32
}

fn correlation(pairs: &[(f32, f32)]) -> f32 {
    let n = pairs.len() as f32;
    if n < 2.0 {
        return 0.0;
    }
    let (ma, mb) = pairs.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
    let (ma, mb) = (ma / n, mb / n);
    let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
    for (x, y) in pairs {
        cov += (x - ma) * (y - mb);
        va += (x - ma) * (x - ma);
        vb += (y - mb) * (y - mb);
    }
    if va < 1e-9 || vb < 1e-9 { 0.0 } else { cov / (va * vb).sqrt() }
}

/// Finds stretches of speech in the voices of a clip: where the envelope is
/// within 30 dB of its loudest, joining gaps under 0.4 s and dropping blips
/// under 0.3 s.
pub fn find_speech(voices: &Audio) -> Vec<Segment> {
    find_voice(voices, 30.0)
}

/// Quieter vocal sounds too (grunts, gasps, screams under the music): sound
/// within 37 dB of the loudest. Only meaningful on separated voices, where
/// any sound is someone's voice.
pub fn find_sounds(voices: &Audio) -> Vec<Segment> {
    find_voice(voices, 37.0)
}

/// Stretches within `range_db` of the loudest moment, with short gaps joined
/// and tiny blips dropped.
fn find_voice(voices: &Audio, range_db: f32) -> Vec<Segment> {
    let env = voices.envelope(0.0, voices.length());
    let peak = env.iter().copied().fold(0.0, f32::max);
    if peak <= 0.0 {
        return Vec::new();
    }
    let threshold = peak - range_db / -FLOOR_DB;
    let mut segments: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for (i, &v) in env.iter().enumerate() {
        match (v >= threshold, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                segments.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        segments.push((s, env.len()));
    }
    let gap = (0.4 * ENVELOPE_RATE) as usize;
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for seg in segments {
        match merged.last_mut() {
            Some(last) if seg.0 - last.1 < gap => last.1 = seg.1,
            _ => merged.push(seg),
        }
    }
    let r = ENVELOPE_RATE;
    merged
        .into_iter()
        .filter(|(a, b)| (b - a) as f64 >= 0.3 * r)
        .map(|(a, b)| Segment {
            start: ((a as f64 / r) - 0.1).max(0.0),
            end: (b as f64 / r + 0.1).min(voices.length()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, spans: &[(f64, f64)], length: f64) -> Audio {
        let samples = (0..(length * rate as f64) as usize)
            .map(|i| {
                let t = i as f64 / rate as f64;
                let on = spans.iter().any(|(a, b)| t >= *a && t < *b);
                if on { (t * 2.0 * std::f64::consts::PI * 220.0).sin() as f32 * 0.5 } else { 0.0 }
            })
            .collect();
        Audio { samples, rate }
    }

    #[test]
    fn same_speech_scores_high_and_offset_less() {
        let a = tone(48000, &[(0.2, 0.6), (0.8, 1.5)], 2.0);
        let b = tone(44100, &[(0.2, 0.6), (0.8, 1.5)], 2.0);
        let late = tone(44100, &[(0.45, 0.85), (1.05, 1.75)], 2.0);
        let other = tone(44100, &[(1.0, 1.9)], 2.0);
        let (ea, eb, el, eo) =
            (a.envelope(0.0, 2.0), b.envelope(0.0, 2.0), late.envelope(0.0, 2.0), other.envelope(0.0, 2.0));
        let same = score(&ea, &eb);
        assert!(same >= 95, "same speech scored {same}");
        let late = score(&ea, &el);
        assert!(late < same && late > 50, "late speech scored {late}");
        assert!(score(&ea, &eo) < 40, "different speech scored {}", score(&ea, &eo));
    }

    #[test]
    fn finds_speech() {
        let audio = tone(44100, &[(1.0, 2.0), (2.2, 3.0), (5.0, 5.1), (6.0, 7.5)], 8.0);
        let found = find_speech(&audio);
        let rounded: Vec<(f64, f64)> =
            found.iter().map(|s| ((s.start * 10.0).round() / 10.0, (s.end * 10.0).round() / 10.0)).collect();
        assert_eq!(rounded, vec![(0.9, 3.1), (5.9, 7.6)]);
    }

    #[test]
    fn speech_level_ignores_pauses() {
        let audio = tone(44100, &[(0.0, 1.0)], 2.0);
        let level = audio.speech_level(0.0, 2.0);
        assert!((level - 0.5 / 2f32.sqrt()).abs() < 0.02, "level {level}");
    }
}
