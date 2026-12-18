//! Sound files kept on disk. They are FLAC: lossless like WAV, at about half
//! the size. WAVs from older versions are still read, and squeezed into FLAC
//! at the next start.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context, Result, bail};

/// Samples from a sound file, channels interleaved, from -1 to 1.
pub struct Decoded {
    pub samples: Vec<f32>,
    pub channels: usize,
    pub rate: u32,
}

/// Reads a FLAC or WAV file, whatever its name says.
pub fn decode(path: &Path) -> Result<Decoded> {
    let mut magic = [0u8; 4];
    {
        use std::io::Read;
        std::fs::File::open(path)
            .with_context(|| format!("open {}", path.display()))?
            .read_exact(&mut magic)
            .with_context(|| format!("read {}", path.display()))?;
    }
    if &magic == b"fLaC" {
        let mut reader = claxon::FlacReader::open(path).with_context(|| format!("open {}", path.display()))?;
        let info = reader.streaminfo();
        let scale = (1i64 << (info.bits_per_sample - 1)) as f32;
        let samples = reader.samples().map(|s| s.map(|s| s as f32 / scale)).collect::<Result<Vec<_>, _>>()?;
        return Ok(Decoded { samples, channels: info.channels.max(1) as usize, rate: info.sample_rate });
    }
    let mut reader = hound::WavReader::open(path).with_context(|| format!("open {}", path.display()))?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader.samples::<i32>().map(|s| s.map(|s| s as f32 / scale)).collect::<Result<_, _>>()?
        }
    };
    Ok(Decoded { samples, channels: spec.channels.max(1) as usize, rate: spec.sample_rate })
}

/// The file holding sound `name` in `dir`: name.flac, or an older name.wav.
pub fn find(dir: &Path, name: &str) -> PathBuf {
    let flac = dir.join(format!("{name}.flac"));
    let wav = dir.join(format!("{name}.wav"));
    if !flac.exists() && wav.exists() { wav } else { flac }
}

/// ffmpeg's arguments for writing 16-bit FLAC.
pub const FLAC: [&str; 4] = ["-c:a", "flac", "-sample_fmt", "s16"];

/// Writes any sound file as 16-bit FLAC at `out`, all or nothing. Blocks.
pub fn compress(input: &Path, out: &Path) -> Result<()> {
    let part = out.with_extension("part.flac");
    let output = std::process::Command::new(crate::media::tool("ffmpeg"))
        .args(["-hide_banner", "-nostdin", "-y", "-v", "error", "-i"])
        .arg(input)
        .args(FLAC)
        .arg(&part)
        .stdin(Stdio::null())
        .output()
        .context("run ffmpeg (is it installed, or beside the host program?)")?;
    if !output.status.success() {
        let _ = std::fs::remove_file(&part);
        bail!("ffmpeg could not write FLAC: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    std::fs::rename(&part, out)?;
    Ok(())
}

/// Turns every WAV under `dir` (clips and takes) into FLAC and removes it,
/// and removes files that are made again when needed. Blocks; for the start.
pub fn squeeze(dir: &Path) -> (u32, u64) {
    let (mut files, mut saved) = (0, 0);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let before = entry.metadata().map_or(0, |m| m.len());
            // Left behind by an older version or a stopped job: made again on demand.
            let temporary = (name.starts_with("speech-") && name.ends_with(".wav"))
                || name.contains(".part.")
                || name.ends_with(".part")
                || name == "dub.mp4"
                || (name.starts_with("export-") && name.ends_with(".mp4"));
            if temporary {
                if std::fs::remove_file(&path).is_ok() {
                    files += 1;
                    saved += before;
                }
                continue;
            }
            if path.extension().is_some_and(|e| e == "wav") {
                let flac = path.with_extension("flac");
                if !flac.exists() && compress(&path, &flac).is_err() {
                    continue;
                }
                let after = std::fs::metadata(&flac).map_or(0, |m| m.len());
                if std::fs::remove_file(&path).is_ok() {
                    files += 1;
                    saved += before.saturating_sub(after);
                }
            }
        }
    }
    (files, saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WAVs become FLACs with the same samples, and leftovers go.
    #[test]
    fn squeezes_wavs() {
        let dir = std::env::temp_dir().join(format!("odub-squeeze-{}", crate::game::new_id()));
        std::fs::create_dir_all(dir.join("takes")).unwrap();
        let spec = hound::WavSpec { channels: 1, sample_rate: 8000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(dir.join("takes/a.wav"), spec).unwrap();
        for i in 0..8000 {
            w.write_sample(((i as f32 * 0.05).sin() * 10000.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        std::fs::write(dir.join("speech-voices.wav"), b"old").unwrap();
        let before = decode(&dir.join("takes/a.wav")).unwrap();
        let (files, _) = squeeze(&dir);
        assert_eq!(files, 2);
        assert!(!dir.join("takes/a.wav").exists() && !dir.join("speech-voices.wav").exists());
        let after = decode(&dir.join("takes/a.flac")).unwrap();
        assert_eq!((after.rate, after.channels), (8000, 1));
        assert_eq!(after.samples, before.samples);
        assert_eq!(find(&dir.join("takes"), "a"), dir.join("takes/a.flac"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
