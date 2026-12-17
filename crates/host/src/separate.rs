//! Voice separation: splits a clip's audio into the voices and everything else
//! (music and effects), so players' takes can replace the voices.
//!
//! Uses an MDX-Net model (Kim Vocal 2, from the Ultimate Vocal Remover project)
//! on ONNX Runtime. The model works on spectrograms: the audio is cut into
//! chunks of about six seconds, each chunk's short-time Fourier transform goes
//! in, the voices' spectrogram comes out, and its inverse transform is the
//! voices. Everything else is the original minus the voices. The transform
//! matches PyTorch's `stft` and `istft` with `center=True`, which the model was
//! trained with.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use ort::session::Session;
use ort::value::Tensor;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};

/// The model's settings, from UVR's model table for this model.
const N_FFT: usize = 7680;
const HOP: usize = 1024;
const DIM_F: usize = 3072;
const DIM_T: usize = 256;
const COMPENSATE: f32 = 1.009;
pub const SAMPLE_RATE: u32 = 44100;

pub const MODEL_URL: &str =
    "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/Kim_Vocal_2.onnx";
pub const MODEL_SHA256: &str = "ce74ef3b6a6024ce44211a07be9cf8bc6d87728cc852a68ab34eb8e58cde9c8b";
pub const MODEL_FILE: &str = "Kim_Vocal_2.onnx";

/// ONNX Runtime allows one environment a process: every model shares it.
pub fn onnx() -> Result<&'static ort::environment::Environment> {
    static ENVIRONMENT: std::sync::OnceLock<ort::environment::Environment> = std::sync::OnceLock::new();
    if let Some(environment) = ENVIRONMENT.get() {
        return Ok(environment);
    }
    let environment = ort::init().build().context("start ONNX Runtime")?;
    Ok(ENVIRONMENT.get_or_init(|| environment))
}

pub struct Separator {
    session: Session,
    window: Vec<f32>,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
}

/// Stereo audio, one vector per channel.
pub type Stereo = [Vec<f32>; 2];

impl Separator {
    pub fn load(model: &Path) -> Result<Self> {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let session = Session::builder(crate::separate::onnx()?)
            .context("start ONNX Runtime")?
            .with_intra_threads(threads)
            .map_err(|e| anyhow::anyhow!("set up ONNX Runtime: {e}"))?
            .commit_from_file(model)
            .with_context(|| format!("load the voice separation model {}", model.display()))?;
        // A periodic Hann window, as torch.hann_window makes by default.
        let window = hann();
        let mut planner = FftPlanner::new();
        Ok(Self { session, window, forward: planner.plan_fft_forward(N_FFT), inverse: planner.plan_fft_inverse(N_FFT) })
    }

    /// Splits `mix` (44.1 kHz stereo) into (voices, everything else).
    /// `progress` is called with the fraction done.
    pub fn separate(&mut self, mix: &Stereo, mut progress: impl FnMut(f32)) -> Result<(Stereo, Stereo)> {
        let n = mix[0].len();
        if mix[1].len() != n {
            bail!("the channels differ in length");
        }
        let chunk = HOP * (DIM_T - 1);
        let trim = N_FFT / 2;
        let gen_size = chunk - 2 * trim;
        let pad = gen_size - n % gen_size;
        let padded: Vec<Vec<f32>> = mix
            .iter()
            .map(|ch| {
                let mut p = vec![0.0; trim];
                p.extend_from_slice(ch);
                p.resize(trim + n + pad + trim, 0.0);
                p
            })
            .collect();

        let mut voices: Stereo = [Vec::with_capacity(n + pad), Vec::with_capacity(n + pad)];
        let steps = (n + pad) / gen_size;
        for (step, start) in (0..n + pad).step_by(gen_size).enumerate() {
            let mut input = vec![0.0f32; 4 * DIM_F * DIM_T];
            for c in 0..2 {
                let spec = self.stft(&padded[c][start..start + chunk]);
                for t in 0..DIM_T {
                    for f in 0..DIM_F {
                        let v = spec[t * (N_FFT / 2 + 1) + f];
                        input[((c * 2) * DIM_F + f) * DIM_T + t] = v.re;
                        input[((c * 2 + 1) * DIM_F + f) * DIM_T + t] = v.im;
                    }
                }
            }
            let tensor = Tensor::from_array(([1usize, 4, DIM_F, DIM_T], input.into_boxed_slice()))?;
            let outputs = self.session.run(ort::inputs![tensor])?;
            let out = outputs[0].try_extract_tensor::<f32>()?.1.to_vec();
            drop(outputs);
            for c in 0..2 {
                let mut spec = vec![Complex32::new(0.0, 0.0); DIM_T * (N_FFT / 2 + 1)];
                for t in 0..DIM_T {
                    for f in 0..DIM_F {
                        spec[t * (N_FFT / 2 + 1) + f] = Complex32::new(
                            out[((c * 2) * DIM_F + f) * DIM_T + t],
                            out[((c * 2 + 1) * DIM_F + f) * DIM_T + t],
                        );
                    }
                }
                let wave = self.istft(&spec, chunk);
                voices[c].extend(wave[trim..chunk - trim].iter().map(|s| s * COMPENSATE));
            }
            progress((step + 1) as f32 / steps as f32);
        }
        for channel in &mut voices {
            channel.truncate(n);
        }
        let rest: Stereo = [0, 1].map(|c| mix[c].iter().zip(&voices[c]).map(|(m, v)| m - v).collect());
        Ok((voices, rest))
    }

    fn stft(&self, x: &[f32]) -> Vec<Complex32> {
        stft(&self.window, &*self.forward, x)
    }

    fn istft(&self, spec: &[Complex32], len: usize) -> Vec<f32> {
        istft(&self.window, &*self.inverse, spec, len)
    }
}

/// Short-time Fourier transform with the signal reflected by half a window at
/// each end. Returns frames of N_FFT/2+1 bins, frame after frame.
fn stft(window: &[f32], forward: &dyn Fft<f32>, x: &[f32]) -> Vec<Complex32> {
    let half = N_FFT / 2;
    let len = x.len();
    let reflect = |i: isize| -> f32 {
        let i = if i < 0 { -i } else { i } as usize;
        if i < len { x[i] } else { x[2 * (len - 1) - i] }
    };
    let frames = 1 + len / HOP;
    let bins = half + 1;
    let mut out = Vec::with_capacity(frames * bins);
    let mut buf = vec![Complex32::new(0.0, 0.0); N_FFT];
    for t in 0..frames {
        let origin = (t * HOP) as isize - half as isize;
        for (i, b) in buf.iter_mut().enumerate() {
            *b = Complex32::new(reflect(origin + i as isize) * window[i], 0.0);
        }
        forward.process(&mut buf);
        out.extend_from_slice(&buf[..bins]);
    }
    out
}

/// The inverse of `stft`, for a signal of `len` samples.
fn istft(window: &[f32], inverse: &dyn Fft<f32>, spec: &[Complex32], len: usize) -> Vec<f32> {
    let half = N_FFT / 2;
    let bins = half + 1;
    let frames = spec.len() / bins;
    let mut out = vec![0.0f32; len + N_FFT];
    let mut norm = vec![0.0f32; len + N_FFT];
    let mut buf = vec![Complex32::new(0.0, 0.0); N_FFT];
    for t in 0..frames {
        let frame = &spec[t * bins..(t + 1) * bins];
        buf[..bins].copy_from_slice(frame);
        for k in 1..half {
            buf[N_FFT - k] = frame[k].conj();
        }
        inverse.process(&mut buf);
        let origin = t * HOP;
        for i in 0..N_FFT {
            let w = window[i];
            out[origin + i] += buf[i].re / N_FFT as f32 * w;
            norm[origin + i] += w * w;
        }
    }
    (0..len)
        .map(|i| {
            let n = norm[i + half];
            if n > 1e-8 { out[i + half] / n } else { 0.0 }
        })
        .collect()
}

pub fn hann() -> Vec<f32> {
    (0..N_FFT).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N_FFT as f32).cos()).collect()
}

pub fn read_stereo(path: &Path) -> Result<Stereo> {
    let mut reader = hound::WavReader::open(path).with_context(|| format!("open {}", path.display()))?;
    let spec = reader.spec();
    if spec.sample_rate != SAMPLE_RATE || spec.channels != 2 {
        bail!("{} is not 44.1 kHz stereo", path.display());
    }
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => {
            reader.samples::<i16>().map(|s| s.map(|s| s as f32 / 32768.0)).collect::<Result<_, _>>()?
        }
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
    };
    let left = samples.iter().step_by(2).copied().collect();
    let right = samples.iter().skip(1).step_by(2).copied().collect();
    Ok([left, right])
}

pub fn write_stereo(path: &Path, audio: &Stereo) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    for (l, r) in audio[0].iter().zip(&audio[1]) {
        writer.write_sample((l.clamp(-1.0, 1.0) * 32767.0) as i16)?;
        writer.write_sample((r.clamp(-1.0, 1.0) * 32767.0) as i16)?;
    }
    writer.finalize()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The transform and its inverse give back the signal, which the model's
    /// output depends on.
    #[test]
    fn stft_round_trip() {
        let mut planner = FftPlanner::new();
        let (forward, inverse) = (planner.plan_fft_forward(N_FFT), planner.plan_fft_inverse(N_FFT));
        let window = hann();
        let len = HOP * (DIM_T - 1);
        let x: Vec<f32> =
            (0..len).map(|i| (i as f32 * 0.01).sin() * 0.5 + ((i * 7919 % 1000) as f32 / 1000.0 - 0.5) * 0.1).collect();
        let spec = stft(&window, &*forward, &x);
        assert_eq!(spec.len(), DIM_T * (N_FFT / 2 + 1));
        let y = istft(&window, &*inverse, &spec, len);
        let err = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(err < 1e-4, "largest difference {err}");
    }
}
