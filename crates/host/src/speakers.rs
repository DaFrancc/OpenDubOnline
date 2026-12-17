//! Telling voices apart: which lines the same person says.
//!
//! Each line's voice becomes a "voiceprint" (an embedding) from WeSpeaker's
//! ResNet34 model, trained on VoxCeleb (CC BY 4.0,
//! https://huggingface.co/Wespeaker/wespeaker-voxceleb-resnet34-LM). Lines
//! whose voiceprints are alike are grouped, most alike first, until the
//! groups left sound like different people.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};
use ort::session::Session;
use ort::value::Tensor;
use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

pub const MODEL_URL: &str = "https://huggingface.co/Wespeaker/wespeaker-voxceleb-resnet34-LM/resolve/f0c48c298fd835726c27956a5d617bad7115627e/voxceleb_resnet34_LM.onnx";
pub const MODEL_SHA256: &str = "7bb2f06e9df17cdf1ef14ee8a15ab08ed28e8d0ef5054ee135741560df2ec068";
pub const MODEL_FILE: &str = "voxceleb_resnet34_LM.onnx";

/// The audio must be 16 kHz mono.
pub const RATE: usize = 16000;
const FRAME: usize = 400; // 25 ms
const SHIFT: usize = 160; // 10 ms
const N_FFT: usize = 512;
const MELS: usize = 80;

/// How alike two groups' voices must be to be one person: the cosine of
/// their voiceprints, on average. Different people are usually near 0.1;
/// one person's calm lines near 0.7, but shouted or crying ones can be as
/// low as 0.3.
pub const SAME_PERSON: f32 = 0.25;

/// Lines shorter than this give unreliable voiceprints: they join the group
/// they sound most like, but do not shape the groups.
const RELIABLE: f64 = 1.0;

pub struct Voiceprints {
    session: Session,
    window: Vec<f32>,
    banks: Vec<Vec<(usize, f32)>>,
    fft: Arc<dyn Fft<f32>>,
}

impl Voiceprints {
    pub fn load(model: &Path) -> Result<Self> {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let session = Session::builder(crate::separate::onnx()?)
            .context("start ONNX Runtime")?
            .with_intra_threads(threads)
            .map_err(|e| anyhow::anyhow!("set up ONNX Runtime: {e}"))?
            .commit_from_file(model)
            .with_context(|| format!("load the speaker model {}", model.display()))?;
        let window = (0..FRAME)
            .map(|i| 0.54 - 0.46 * (2.0 * std::f32::consts::PI * i as f32 / (FRAME - 1) as f32).cos())
            .collect();
        Ok(Self { session, window, banks: mel_banks(), fft: FftPlanner::new().plan_fft_forward(N_FFT) })
    }

    /// Log mel filter bank energies, 80 a frame, as Kaldi (and so WeSpeaker)
    /// computes them, less their mean. Returns the frames, one after another.
    pub fn features(&self, samples: &[f32]) -> Vec<f32> {
        if samples.len() < FRAME {
            return Vec::new();
        }
        let frames = 1 + (samples.len() - FRAME) / SHIFT;
        let mut out = Vec::with_capacity(frames * MELS);
        let mut buffer = vec![Complex32::new(0.0, 0.0); N_FFT];
        let mut x = [0.0f32; FRAME];
        for f in 0..frames {
            // Kaldi works on 16-bit sample values.
            for (i, v) in x.iter_mut().enumerate() {
                *v = samples[f * SHIFT + i] * 32768.0;
            }
            let mean = x.iter().sum::<f32>() / FRAME as f32;
            x.iter_mut().for_each(|v| *v -= mean);
            for i in (1..FRAME).rev() {
                x[i] -= 0.97 * x[i - 1];
            }
            x[0] -= 0.97 * x[0];
            for (i, b) in buffer.iter_mut().enumerate() {
                *b = Complex32::new(if i < FRAME { x[i] * self.window[i] } else { 0.0 }, 0.0);
            }
            self.fft.process(&mut buffer);
            for bank in &self.banks {
                let energy: f32 = bank.iter().map(|&(bin, w)| buffer[bin].norm_sqr() * w).sum();
                out.push(energy.max(f32::EPSILON).ln());
            }
        }
        for m in 0..MELS {
            let mean = (0..frames).map(|f| out[f * MELS + m]).sum::<f32>() / frames as f32;
            (0..frames).for_each(|f| out[f * MELS + m] -= mean);
        }
        out
    }

    /// A voiceprint of `samples` (16 kHz), of length one.
    pub fn voiceprint(&mut self, samples: &[f32]) -> Result<Vec<f32>> {
        // Very short sounds are repeated up to a second.
        let mut audio = samples.to_vec();
        if audio.is_empty() {
            audio = vec![0.0; RATE];
        }
        while audio.len() < RATE {
            let more = audio.len().min(RATE - audio.len());
            audio.extend_from_within(..more);
        }
        audio.truncate(20 * RATE);
        let features = self.features(&audio);
        let frames = features.len() / MELS;
        let tensor = Tensor::from_array(([1usize, frames, MELS], features.into_boxed_slice()))?;
        let outputs = self.session.run(ort::inputs![tensor])?;
        let mut print = outputs[0].try_extract_tensor::<f32>()?.1.to_vec();
        let norm = print.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
        print.iter_mut().for_each(|v| *v /= norm);
        Ok(print)
    }

    /// Groups spans of `samples` (16 kHz) by who speaks them: into `count`
    /// groups if given, else as many as there seem to be voices. Returns a
    /// group for each span, numbered from 0 by first appearance.
    pub fn group(&mut self, samples: &[f32], spans: &[(f64, f64)], count: Option<usize>) -> Result<Vec<usize>> {
        let mut prints = Vec::with_capacity(spans.len());
        for &(start, end) in spans {
            let a = ((start.max(0.0) * RATE as f64) as usize).min(samples.len());
            let b = ((end * RATE as f64) as usize).clamp(a, samples.len());
            prints.push(self.voiceprint(&samples[a..b])?);
        }
        let reliable: Vec<bool> = spans.iter().map(|&(s, e)| e - s >= RELIABLE).collect();
        Ok(cluster(&prints, &reliable, SAME_PERSON, count))
    }
}

/// Kaldi's triangular mel filters over the FFT bins: (bin, weight) pairs.
fn mel_banks() -> Vec<Vec<(usize, f32)>> {
    let mel = |f: f64| 1127.0 * (1.0 + f / 700.0).ln();
    let (low, high) = (mel(20.0), mel(RATE as f64 / 2.0));
    let delta = (high - low) / (MELS + 1) as f64;
    (0..MELS)
        .map(|m| {
            let left = low + m as f64 * delta;
            let (center, right) = (left + delta, left + 2.0 * delta);
            (0..N_FFT / 2)
                .filter_map(|bin| {
                    let at = mel(bin as f64 * RATE as f64 / N_FFT as f64);
                    if at <= left || at >= right {
                        return None;
                    }
                    let w = if at <= center { (at - left) / (center - left) } else { (right - at) / (right - center) };
                    Some((bin, w as f32))
                })
                .collect()
        })
        .collect()
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Groups voiceprints: the reliable ones by average linkage, merging the
/// most alike groups while they are at least `threshold` alike (or, given a
/// `count`, until there are that many); then each unreliable one joins the
/// group it is most like. Groups are numbered by their first member.
pub fn cluster(prints: &[Vec<f32>], reliable: &[bool], threshold: f32, count: Option<usize>) -> Vec<usize> {
    let n = prints.len();
    if n == 0 {
        return Vec::new();
    }
    // With too few long lines to go on, use them all.
    let long = reliable.iter().filter(|r| **r).count();
    let use_all = long < 2 || count.is_some_and(|c| long < c);
    let core: Vec<usize> = (0..n).filter(|&i| use_all || reliable[i]).collect();
    let mut groups: Vec<Vec<usize>> = core.iter().map(|&i| vec![i]).collect();
    let alike = |a: &[usize], b: &[usize]| {
        let total: f32 = a.iter().flat_map(|&i| b.iter().map(move |&j| cosine(&prints[i], &prints[j]))).sum();
        total / (a.len() * b.len()) as f32
    };
    loop {
        let mut best: Option<(usize, usize, f32)> = None;
        for i in 0..groups.len() {
            for j in i + 1..groups.len() {
                let s = alike(&groups[i], &groups[j]);
                if best.is_none_or(|(_, _, b)| s > b) {
                    best = Some((i, j, s));
                }
            }
        }
        match best {
            Some((i, j, s)) if count.map_or(s >= threshold, |c| groups.len() > c.max(1)) => {
                let merged = groups.remove(j);
                groups[i].extend(merged);
            }
            _ => break,
        }
    }
    let mut of = vec![usize::MAX; n];
    for (g, members) in groups.iter().enumerate() {
        for &i in members {
            of[i] = g;
        }
    }
    for (i, group) in of.iter_mut().enumerate() {
        if *group == usize::MAX {
            *group = (0..groups.len())
                .max_by(|&a, &b| alike(&[i], &groups[a]).total_cmp(&alike(&[i], &groups[b])))
                .unwrap_or(0);
        }
    }
    // Number the groups in order of first appearance.
    let mut order: Vec<usize> = Vec::new();
    of.iter()
        .map(|&g| match order.iter().position(|&o| o == g) {
            Some(k) => k,
            None => {
                order.push(g);
                order.len() - 1
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mel_banks_cover_the_spectrum() {
        let banks = mel_banks();
        assert_eq!(banks.len(), MELS);
        assert!(banks.iter().all(|b| !b.is_empty()));
        assert!(banks[0][0].0 >= 1 && banks[MELS - 1].last().unwrap().0 < N_FFT / 2);
    }

    #[test]
    fn clusters_by_likeness() {
        let v = |x: f32, y: f32| {
            let n = (x * x + y * y).sqrt();
            vec![x / n, y / n]
        };
        let prints = vec![v(1.0, 0.1), v(0.1, 1.0), v(1.0, 0.0), v(0.0, 1.0), v(0.9, 0.2)];
        let all = vec![true; 5];
        assert_eq!(cluster(&prints, &all, 0.5, None), vec![0, 1, 0, 1, 0]);
        // An unreliable one joins the group it is most like.
        let some = vec![true, true, true, true, false];
        assert_eq!(cluster(&prints, &some, 0.5, None), vec![0, 1, 0, 1, 0]);
        // A high bar keeps everyone apart, unless a count is given.
        assert_eq!(cluster(&prints, &all, 1.01, None), vec![0, 1, 2, 3, 4]);
        assert_eq!(cluster(&prints, &all, 1.01, Some(2)), vec![0, 1, 0, 1, 0]);
        assert_eq!(cluster(&prints, &all, 0.5, Some(1)), vec![0; 5]);
    }
}
