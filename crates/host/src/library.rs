//! Clips on disk, and .odub packages.
//!
//! Each clip is a folder named by its id:
//!
//! | File | What |
//! |---|---|
//! | manifest.json | characters, lines and cuts ([`Manifest`]) |
//! | video.mp4 | the picture and sound, H.264 and AAC |
//! | poster.jpg | a frame for the clip list |
//! | audio.m4a | the sound alone, for playback while recording |
//! | original.flac | the sound as 44.1 kHz stereo, for separation, scoring and mixing |
//! | voices.flac, voices.m4a | the separated voices (after separation) |
//! | background.flac, background.m4a | everything but the voices (after separation) |
//! | stills/ | pictures of the characters |
//!
//! A package (.odub) is a zip of the same files less the FLACs, which are made
//! again when it is opened, plus subtitles.vtt for other players.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};

use crate::media;
use crate::protocol::Manifest;

pub fn load_all(clips: &Path) -> Vec<(String, Manifest)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(clips) else { return out };
    for entry in entries.flatten() {
        let dir = entry.path();
        let id = entry.file_name().to_string_lossy().into_owned();
        match read_manifest(&dir) {
            Ok(m) if dir.join("video.mp4").exists() => out.push((id, m)),
            // A clip whose import never finished.
            _ => {
                tracing::info!("removing unfinished clip {}", dir.display());
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    out
}

pub fn read_manifest(dir: &Path) -> Result<Manifest> {
    let bytes = std::fs::read(dir.join("manifest.json"))?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn write_manifest(dir: &Path, manifest: &Manifest) -> Result<()> {
    let part = dir.join("manifest.json.part");
    std::fs::write(&part, serde_json::to_vec_pretty(manifest)?)?;
    std::fs::rename(part, dir.join("manifest.json"))?;
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Ids become file names, so they are kept to letters, digits, - and _.
pub fn validate(m: &Manifest) -> Result<()> {
    if m.title.trim().is_empty() || m.title.chars().count() > 100 {
        bail!("the title must be 1 to 100 characters");
    }
    let mut seen = std::collections::HashSet::new();
    for c in &m.characters {
        if !valid_id(&c.id) || !seen.insert(c.id.as_str()) {
            bail!("character ids must be unique and plain");
        }
        if c.name.trim().is_empty() || c.name.chars().count() > 40 {
            bail!("character names must be 1 to 40 characters");
        }
        if let Some(still) = &c.still
            && !still.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_')
        {
            bail!("a still has a strange file name");
        }
    }
    let mut lines = std::collections::HashSet::new();
    for l in &m.lines {
        if !valid_id(&l.id) || !lines.insert(l.id.as_str()) {
            bail!("line ids must be unique and plain");
        }
        if !m.characters.iter().any(|c| c.id == l.character) {
            bail!("a line belongs to no character");
        }
        if !(l.start.is_finite() && l.end.is_finite() && l.start >= 0.0 && l.end > l.start) {
            bail!("a line must end after it starts");
        }
        if l.text.chars().count() > 500 {
            bail!("a line's text is too long");
        }
    }
    if m.cuts.iter().any(|c| !c.is_finite() || *c < 0.0) {
        bail!("a cut has a strange time");
    }
    Ok(())
}

/// Makes sure the voice separation model is in `path`, downloading it if not.
/// `progress` is called with the fraction downloaded.
pub fn ensure_model(path: &Path, progress: impl FnMut(f32)) -> Result<()> {
    download(crate::separate::MODEL_URL, crate::separate::MODEL_SHA256, path, progress)
}

/// Downloads a speech model's files, if they are not there yet.
pub fn ensure_speaker_model(path: &Path, progress: impl FnMut(f32)) -> Result<()> {
    download(crate::speakers::MODEL_URL, crate::speakers::MODEL_SHA256, path, progress)
}

pub fn ensure_speech_model(
    model: &crate::transcribe::SpeechModel,
    models: &Path,
    mut progress: impl FnMut(f32),
) -> Result<()> {
    let dir = model.dir(models);
    std::fs::create_dir_all(&dir)?;
    // Progress by bytes: the weights are nearly all of it.
    for (name, url, sha) in model.files() {
        let big = name.ends_with(".safetensors");
        download(&url, sha, &dir.join(name), |p| {
            if big {
                progress(p)
            }
        })?;
    }
    Ok(())
}

/// Downloads `url` to `path`, unless it is there already, and checks it.
fn download(url: &str, sha256: &str, path: &Path, mut progress: impl FnMut(f32)) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    tracing::info!("downloading {url}");
    // The system's certificates, so downloads work behind proxies that the
    // system trusts (antivirus, company networks).
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(tls).build().into();
    let response = agent.get(url).call().context("download a model")?;
    let total: Option<u64> =
        response.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    let mut reader = response.into_body().into_with_config().limit(u64::MAX).reader();
    let part = path.with_extension("part");
    let mut file = std::fs::File::create(&part)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf).context("download a model")?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])?;
        done += n as u64;
        if let Some(total) = total {
            progress(done as f32 / total as f32);
        }
    }
    file.flush()?;
    drop(file);
    let hash: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if hash != sha256 {
        let _ = std::fs::remove_file(&part);
        bail!("the downloaded model is not the expected file ({url})");
    }
    std::fs::rename(&part, path)?;
    Ok(())
}

const PACKED: &[&str] = &["manifest.json", "video.mp4", "poster.jpg", "audio.m4a", "voices.m4a", "background.m4a"];

/// Writes a clip as a package.
pub fn pack(dir: &Path, manifest: &Manifest, out: &Path) -> Result<()> {
    let file = std::fs::File::create(out)?;
    let mut zip = zip::ZipWriter::new(file);
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for name in PACKED {
        let path = dir.join(name);
        if path.exists() {
            zip.start_file(*name, if name.ends_with(".json") { deflated } else { stored })?;
            std::io::copy(&mut std::fs::File::open(&path)?, &mut zip)?;
        }
    }
    for character in &manifest.characters {
        if let Some(still) = &character.still {
            let path = dir.join("stills").join(still);
            if path.exists() {
                zip.start_file(format!("stills/{still}"), stored)?;
                std::io::copy(&mut std::fs::File::open(&path)?, &mut zip)?;
            }
        }
    }
    if !manifest.lines.is_empty() {
        zip.start_file("subtitles.vtt", deflated)?;
        zip.write_all(media::subtitles_vtt(manifest).as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

/// Opens a package into `dir` and makes the files it leaves out.
pub async fn unpack(package: &Path, dir: &Path) -> Result<Manifest> {
    let package = package.to_path_buf();
    let target = dir.to_path_buf();
    let mut manifest = tokio::task::spawn_blocking(move || extract(&package, &target)).await??;
    validate(&manifest).context("the package's manifest")?;
    let probe = media::probe(&dir.join("video.mp4")).await.context("the package's video")?;
    manifest.format = 1;
    manifest.duration = probe.duration;
    manifest.has_audio = probe.has_audio;
    if probe.has_audio {
        media::decode_flac(&dir.join("video.mp4"), &dir.join("original.flac")).await?;
        if !dir.join("audio.m4a").exists() {
            media::ffmpeg(
                &[
                    "-i".into(),
                    path(dir, "video.mp4"),
                    "-vn".into(),
                    "-c:a".into(),
                    "copy".into(),
                    path(dir, "audio.m4a"),
                ],
                None,
                |_| {},
            )
            .await?;
        }
    }
    manifest.separated = probe.has_audio && dir.join("voices.m4a").exists() && dir.join("background.m4a").exists();
    if manifest.separated {
        media::decode_flac(&dir.join("voices.m4a"), &dir.join("voices.flac")).await?;
        media::decode_flac(&dir.join("background.m4a"), &dir.join("background.flac")).await?;
    }
    if !dir.join("poster.jpg").exists() {
        media::poster(dir, manifest.duration).await?;
    }
    for character in &mut manifest.characters {
        if character.still.as_ref().is_some_and(|s| !dir.join("stills").join(s).exists()) {
            character.still = None;
        }
    }
    write_manifest(dir, &manifest)?;
    Ok(manifest)
}

fn path(dir: &Path, name: &str) -> String {
    dir.join(name).to_string_lossy().into_owned()
}

fn extract(package: &Path, dir: &Path) -> Result<Manifest> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(package)?).context("this is not an .odub package")?;
    std::fs::create_dir_all(dir.join("stills"))?;
    let mut manifest = None;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(name) = entry.enclosed_name() else { continue };
        let name = name.to_string_lossy().replace('\\', "/");
        let target: PathBuf = if PACKED.contains(&name.as_str()) {
            dir.join(&name)
        } else if let Some(still) = name.strip_prefix("stills/")
            && !still.is_empty()
            && still.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
        {
            dir.join("stills").join(still)
        } else {
            continue;
        };
        let mut out = std::fs::File::create(&target)?;
        std::io::copy(&mut entry, &mut out)?;
        if name == "manifest.json" {
            manifest = Some(serde_json::from_slice(&std::fs::read(&target)?)?);
        }
    }
    if !dir.join("video.mp4").exists() {
        bail!("the package has no video");
    }
    manifest.ok_or_else(|| anyhow!("the package has no manifest"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Character, Line};

    fn manifest() -> Manifest {
        Manifest {
            format: 1,
            title: "Test".into(),
            characters: vec![Character { id: "a".into(), name: "Alice".into(), ..Default::default() }],
            lines: vec![Line { id: "l1".into(), character: "a".into(), start: 1.0, end: 2.0, text: "Hi".into() }],
            ..Default::default()
        }
    }

    #[test]
    fn validation() {
        assert!(validate(&manifest()).is_ok());
        let mut bad = manifest();
        bad.lines[0].id = "../x".into();
        assert!(validate(&bad).is_err());
        let mut bad = manifest();
        bad.lines[0].character = "nobody".into();
        assert!(validate(&bad).is_err());
        let mut bad = manifest();
        bad.lines[0].end = 0.5;
        assert!(validate(&bad).is_err());
    }

    #[test]
    fn package_keeps_only_known_files() {
        let tmp = std::env::temp_dir().join(format!("odub-test-{}", crate::game::new_id()));
        let src = tmp.join("src");
        std::fs::create_dir_all(src.join("stills")).unwrap();
        let mut m = manifest();
        m.characters[0].still = Some("a.jpg".into());
        write_manifest(&src, &m).unwrap();
        std::fs::write(src.join("video.mp4"), b"video").unwrap();
        std::fs::write(src.join("original.wav"), b"left out").unwrap();
        std::fs::write(src.join("stills/a.jpg"), b"jpg").unwrap();
        let package = tmp.join("clip.odub");
        pack(&src, &m, &package).unwrap();
        let out = tmp.join("out");
        let read = extract(&package, &out).unwrap();
        assert_eq!(read.lines.len(), 1);
        assert!(out.join("video.mp4").exists() && out.join("stills/a.jpg").exists());
        assert!(!out.join("original.wav").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
