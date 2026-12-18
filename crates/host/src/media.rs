//! Video and audio work done with ffmpeg: converting imported videos, mixing
//! takes, and exporting the finished dub.
//!
//! ffmpeg is looked for beside the host program first, then on the PATH.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::protocol::{Line, Manifest};

pub fn tool(name: &str) -> PathBuf {
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && dir.join(&file).exists()
    {
        return dir.join(file);
    }
    PathBuf::from(file)
}

/// Runs ffmpeg with `args`. With `duration`, reports progress (0 to 1) as
/// ffmpeg works through that many seconds of output.
pub async fn ffmpeg(args: &[String], duration: Option<f64>, progress: impl FnMut(f32)) -> Result<()> {
    ffmpeg_in(None, args, duration, progress).await
}

/// Like [`ffmpeg`], run in the folder `dir`, so filters can name files there
/// without escaping a full path.
pub async fn ffmpeg_in(dir: Option<&Path>, args: &[String], duration: Option<f64>, mut progress: impl FnMut(f32)) -> Result<()> {
    let mut command = Command::new(tool("ffmpeg"));
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    command.args(["-hide_banner", "-nostdin", "-y", "-v", "error"]);
    if duration.is_some() {
        command.args(["-progress", "pipe:1", "-nostats"]);
    }
    command.args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = command.spawn().context("run ffmpeg (is it installed, or beside the host program?)")?;
    let stdout = child.stdout.take().expect("piped");
    let stderr = child.stderr.take().expect("piped");
    let errors = tokio::spawn(async move {
        let mut text = String::new();
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            text.push_str(&line);
            text.push('\n');
        }
        text
    });
    let mut lines = BufReader::new(stdout).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if let (Some(total), Some(us)) = (duration, line.strip_prefix("out_time_us="))
            && let Ok(us) = us.trim().parse::<f64>()
            && total > 0.0
        {
            progress((us / 1e6 / total).clamp(0.0, 1.0) as f32);
        }
    }
    let status = child.wait().await?;
    let errors = errors.await.unwrap_or_default();
    if !status.success() {
        let last = errors.lines().rev().take(3).collect::<Vec<_>>().join(" / ");
        bail!("ffmpeg failed: {last}");
    }
    Ok(())
}

pub struct Probe {
    pub duration: f64,
    pub has_video: bool,
    pub has_audio: bool,
    pub width: u32,
    pub height: u32,
    /// The picture's frame rate as ffmpeg writes it, such as 30/1.
    pub fps: String,
}

pub async fn probe(path: &Path) -> Result<Probe> {
    let output = Command::new(tool("ffprobe"))
        .args(["-v", "error", "-show_entries", "format=duration:stream=codec_type,width,height,r_frame_rate", "-of", "json"])
        .arg(path)
        .output()
        .await
        .context("run ffprobe (is it installed, or beside the host program?)")?;
    if !output.status.success() {
        bail!("this file is not a video ffmpeg can read");
    }
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let streams = json["streams"].as_array().cloned().unwrap_or_default();
    let has = |kind: &str| streams.iter().any(|s| s["codec_type"] == kind);
    let duration = json["format"]["duration"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0);
    let video = streams.iter().find(|s| s["codec_type"] == "video");
    let size = |key: &str| video.and_then(|v| v[key].as_u64()).unwrap_or(0) as u32;
    Ok(Probe {
        duration,
        has_video: has("video"),
        has_audio: has("audio"),
        width: size("width"),
        height: size("height"),
        fps: video
            .and_then(|v| v["r_frame_rate"].as_str())
            .filter(|r| r.split('/').all(|n| n.parse::<u32>().is_ok_and(|n| n > 0)))
            .unwrap_or("30/1")
            .to_string(),
    })
}

fn s(v: impl ToString) -> String {
    v.to_string()
}

fn p(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Converts any video into the files a clip needs, in `dir`:
/// - video.mp4: H.264 and AAC, which every browser plays, at most 1920 wide
/// - audio.m4a: its sound alone, for playback while recording
/// - original.flac: its sound as 44.1 kHz stereo, for separation and scoring
/// - poster.jpg: a frame to show in the clip list
pub async fn convert(source: &Path, dir: &Path, probe: &Probe, mut progress: impl FnMut(f32)) -> Result<()> {
    let video = dir.join("video.mp4");
    let mut args = vec![s("-i"), p(source), s("-map"), s("0:v:0")];
    if probe.has_audio {
        args.extend([
            s("-map"),
            s("0:a:0"),
            s("-c:a"),
            s("aac"),
            s("-b:a"),
            s("192k"),
            s("-ac"),
            s("2"),
            s("-ar"),
            s("44100"),
        ]);
    }
    args.extend([
        s("-vf"),
        s("scale='min(1920,iw)':-2,format=yuv420p"),
        s("-c:v"),
        s("libx264"),
        s("-preset"),
        s("veryfast"),
        s("-crf"),
        s("22"),
        s("-movflags"),
        s("+faststart"),
        p(&video),
    ]);
    ffmpeg(&args, Some(probe.duration), &mut progress).await?;
    if probe.has_audio {
        audio_files(dir).await?;
    }
    poster(dir, probe.duration).await
}

/// audio.m4a and original.flac, from the clip's video.mp4.
async fn audio_files(dir: &Path) -> Result<()> {
    let video = dir.join("video.mp4");
    ffmpeg(&[s("-i"), p(&video), s("-vn"), s("-c:a"), s("copy"), p(&dir.join("audio.m4a"))], None, |_| {}).await?;
    decode_flac(&video, &dir.join("original.flac")).await
}

/// Makes a clip folder `to` from the part of clip folder `from` between
/// `start` and `end` seconds. The picture is encoded again so the cut is
/// exact to the frame.
pub async fn cut(
    from: &Path,
    to: &Path,
    start: f64,
    end: f64,
    has_audio: bool,
    separated: bool,
    mut progress: impl FnMut(f32),
) -> Result<()> {
    let (ss, t) = (format!("{start:.3}"), format!("{:.3}", end - start));
    let mut args =
        vec![s("-ss"), ss.clone(), s("-i"), p(&from.join("video.mp4")), s("-t"), t.clone(), s("-map"), s("0:v:0")];
    if has_audio {
        args.extend([s("-map"), s("0:a:0"), s("-c:a"), s("aac"), s("-b:a"), s("192k")]);
    }
    args.extend([
        s("-c:v"),
        s("libx264"),
        s("-preset"),
        s("veryfast"),
        s("-crf"),
        s("22"),
        s("-pix_fmt"),
        s("yuv420p"),
        s("-movflags"),
        s("+faststart"),
        p(&to.join("video.mp4")),
    ]);
    ffmpeg(&args, Some(end - start), &mut progress).await?;
    if has_audio {
        audio_files(to).await?;
    }
    if separated {
        for name in ["voices", "background"] {
            let flac = to.join(format!("{name}.flac"));
            let input = crate::sound::find(from, name);
            let mut args = vec![s("-ss"), ss.clone(), s("-i"), p(&input), s("-t"), t.clone()];
            args.extend(crate::sound::FLAC.map(s));
            args.push(p(&flac));
            ffmpeg(&args, None, |_| {}).await?;
            encode_m4a(&flac, &to.join(format!("{name}.m4a"))).await?;
        }
    }
    poster(to, end - start).await
}

/// One clip to join: its folder, length and whether it has sound.
pub struct JoinPart {
    pub dir: PathBuf,
    pub duration: f64,
    pub has_audio: bool,
}

/// Makes clip folder `to` from clips played one after another. Pictures are
/// fitted to the first clip's size; clips without sound get silence. The
/// separated voices are joined too when every clip has them.
pub async fn join(parts: &[JoinPart], to: &Path, separated: bool, mut progress: impl FnMut(f32)) -> Result<()> {
    let first = probe(&parts[0].dir.join("video.mp4")).await?;
    let (w, h) = (first.width.max(2) / 2 * 2, first.height.max(2) / 2 * 2);
    let any_audio = parts.iter().any(|p| p.has_audio);
    let mut args = Vec::new();
    for part in parts {
        args.extend([s("-i"), p(&part.dir.join("video.mp4"))]);
    }
    let mut graph = String::new();
    let mut inputs = String::new();
    for (i, part) in parts.iter().enumerate() {
        graph += &format!(
            "[{i}:v]scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,\
             format=yuv420p,trim=0:{d:.3},setpts=PTS-STARTPTS[v{i}];",
            d = part.duration
        );
        inputs += &format!("[v{i}]");
        if any_audio {
            graph += &audio_part(&format!("{i}:a"), part.has_audio, part.duration, &format!("a{i}"));
            inputs += &format!("[a{i}]");
        }
    }
    graph +=
        &format!("{inputs}concat=n={}:v=1:a={}[v]{}", parts.len(), any_audio as u8, if any_audio { "[a]" } else { "" });
    args.extend([s("-filter_complex"), graph, s("-map"), s("[v]")]);
    if any_audio {
        args.extend([s("-map"), s("[a]"), s("-c:a"), s("aac"), s("-b:a"), s("192k")]);
    }
    args.extend([
        s("-c:v"),
        s("libx264"),
        s("-preset"),
        s("veryfast"),
        s("-crf"),
        s("22"),
        s("-movflags"),
        s("+faststart"),
        p(&to.join("video.mp4")),
    ]);
    let total: f64 = parts.iter().map(|p| p.duration).sum();
    ffmpeg(&args, Some(total), &mut progress).await?;
    if any_audio {
        audio_files(to).await?;
    }
    if separated {
        for name in ["voices", "background"] {
            let mut args = Vec::new();
            let mut graph = String::new();
            let mut inputs = String::new();
            for (i, part) in parts.iter().enumerate() {
                args.extend([s("-i"), p(&crate::sound::find(&part.dir, name))]);
                graph += &audio_part(&format!("{i}:a"), true, part.duration, &format!("a{i}"));
                inputs += &format!("[a{i}]");
            }
            graph += &format!("{inputs}concat=n={}:v=0:a=1[a]", parts.len());
            let flac = to.join(format!("{name}.flac"));
            args.extend([s("-filter_complex"), graph, s("-map"), s("[a]")]);
            args.extend(crate::sound::FLAC.map(s));
            args.push(p(&flac));
            ffmpeg(&args, None, |_| {}).await?;
            encode_m4a(&flac, &to.join(format!("{name}.m4a"))).await?;
        }
    }
    poster(to, total).await
}

/// A filter making one clip's sound exactly `duration` long, 44.1 kHz stereo
/// (or silence, for a clip without sound), labelled `out`.
fn audio_part(input: &str, has_audio: bool, duration: f64, out: &str) -> String {
    if has_audio {
        format!(
            "[{input}]aresample=44100,aformat=sample_fmts=fltp:channel_layouts=stereo,apad,\
             atrim=0:{duration:.3},asetpts=PTS-STARTPTS[{out}];"
        )
    } else {
        format!("aevalsrc=0|0:c=stereo:s=44100:d={duration:.3},aformat=sample_fmts=fltp[{out}];")
    }
}

/// 16 kHz mono FLAC, as the speech model wants.
pub async fn speech_flac(input: &Path, out: &Path) -> Result<()> {
    let mut args = vec![s("-i"), p(input), s("-ac"), s("1"), s("-ar"), s("16000")];
    args.extend(crate::sound::FLAC.map(s));
    args.push(p(out));
    ffmpeg(&args, None, |_| {}).await
}

pub async fn poster(dir: &Path, duration: f64) -> Result<()> {
    let at = (duration / 2.0).min(1.0);
    ffmpeg(
        &[
            s("-ss"),
            format!("{at:.2}"),
            s("-i"),
            p(&dir.join("video.mp4")),
            s("-frames:v"),
            s("1"),
            s("-vf"),
            s("scale=480:-2"),
            p(&dir.join("poster.jpg")),
        ],
        None,
        |_| {},
    )
    .await
}

/// Encodes a sound file as AAC for browsers.
pub async fn encode_m4a(wav: &Path, out: &Path) -> Result<()> {
    ffmpeg(&[s("-i"), p(wav), s("-c:a"), s("aac"), s("-b:a"), s("192k"), p(out)], None, |_| {}).await
}

/// Decodes any audio to 44.1 kHz stereo FLAC.
pub async fn decode_flac(input: &Path, out: &Path) -> Result<()> {
    let mut args = vec![s("-i"), p(input), s("-vn"), s("-ac"), s("2"), s("-ar"), s("44100")];
    args.extend(crate::sound::FLAC.map(s));
    args.push(p(out));
    ffmpeg(&args, None, |_| {}).await
}

/// A recorded take, ready to mix.
pub struct MixTake<'a> {
    pub line: &'a Line,
    pub file: PathBuf,
    /// Clip time of the take's first sample.
    pub start: f64,
    /// Length in seconds.
    pub length: f64,
    pub gain: f32,
}

/// How much before and after a line a take is kept, in seconds. The rest of a
/// take (the run-up, breathing, the room) is left out of the mix.
pub const TAKE_LEAD: f64 = 0.35;
pub const TAKE_TAIL: f64 = 0.8;

/// Mixes the clip's background with the takes into `out` (AAC).
///
/// With separated voices, the background is the music and effects, and the
/// original voices stay everywhere except under a line someone recorded.
/// Without, the original sound is turned right down under recorded lines.
pub async fn mix(clip: &Path, manifest: &Manifest, takes: &[MixTake<'_>], out: &Path) -> Result<()> {
    let mut args = Vec::new();
    let mut filter = String::new();
    let mut labels = Vec::new();
    let duration = manifest.duration;

    // The windows where a take replaces the original voice.
    let windows: Vec<(f64, f64)> = takes.iter().map(|t| (t.line.start - 0.1, t.line.end + 0.1)).collect();
    let inside = if windows.is_empty() {
        s("0")
    } else {
        windows.iter().map(|(a, b)| format!("between(t,{a:.3},{b:.3})")).collect::<Vec<_>>().join("+")
    };

    let mut input;
    if manifest.has_audio {
        if manifest.separated {
            args.extend([s("-i"), p(&crate::sound::find(clip, "background")), s("-i"), p(&crate::sound::find(clip, "voices"))]);
            let _ = write!(filter, "[0:a]aformat=sample_rates=44100:channel_layouts=stereo[bg];");
            let _ = write!(
                filter,
                "[1:a]aformat=sample_rates=44100:channel_layouts=stereo,volume='1-min(1,{inside})':eval=frame[orig];"
            );
            labels.extend([s("[bg]"), s("[orig]")]);
            input = 2;
        } else {
            args.extend([s("-i"), p(&crate::sound::find(clip, "original"))]);
            let _ = write!(
                filter,
                "[0:a]aformat=sample_rates=44100:channel_layouts=stereo,volume='1-0.88*min(1,{inside})':eval=frame[orig];"
            );
            labels.push(s("[orig]"));
            input = 1;
        }
    } else {
        // A silent bed the length of the clip, so takes have something to sit on.
        args.extend([s("-f"), s("lavfi"), s("-t"), format!("{duration:.3}"), s("-i"), s("anullsrc=r=44100:cl=stereo")]);
        labels.push(s("[0:a]"));
        input = 1;
    }

    for (i, take) in takes.iter().enumerate() {
        let from = (take.line.start - TAKE_LEAD).max(take.start).max(0.0);
        let to = (take.line.end + TAKE_TAIL).min(take.start + take.length);
        if to - from < 0.05 {
            continue;
        }
        let fade_out = (to - from - 0.15).max(0.0);
        args.extend([s("-i"), p(&take.file)]);
        let delay = (from * 1000.0).round() as i64;
        let _ = write!(
            filter,
            "[{input}:a]aformat=sample_rates=44100:channel_layouts=mono,atrim=start={:.4}:end={:.4},asetpts=PTS-STARTPTS,\
             afade=t=in:d=0.03,afade=t=out:st={fade_out:.3}:d=0.15,volume={:.3},pan=stereo|c0=c0|c1=c0,\
             adelay=delays={delay}:all=1[t{i}];",
            from - take.start,
            to - take.start,
            take.gain,
        );
        labels.push(format!("[t{i}]"));
        input += 1;
    }

    let _ = write!(
        filter,
        "{}amix=inputs={}:normalize=0:duration=first,alimiter=limit=0.95,atrim=end={duration:.3}[out]",
        labels.join(""),
        labels.len()
    );
    args.extend([
        s("-filter_complex"),
        filter,
        s("-map"),
        s("[out]"),
        s("-c:a"),
        s("aac"),
        s("-b:a"),
        s("192k"),
        p(out),
    ]);
    ffmpeg(&args, None, |_| {}).await
}

/// The finished dub as a video: the clip's picture, the mix, and the lines as
/// a subtitle track players can turn on.
pub async fn export(clip: &Path, mix: &Path, manifest: &Manifest, out: &Path) -> Result<()> {
    let srt = out.with_extension("srt");
    std::fs::write(&srt, subtitles_srt(manifest))?;
    let mut args = vec![s("-i"), p(&clip.join("video.mp4")), s("-i"), p(mix)];
    let has_lines = !manifest.lines.is_empty();
    if has_lines {
        args.extend([s("-i"), p(&srt)]);
    }
    args.extend([s("-map"), s("0:v:0"), s("-map"), s("1:a:0")]);
    if has_lines {
        args.extend([s("-map"), s("2:s:0"), s("-c:s"), s("mov_text")]);
    }
    args.extend([s("-c:v"), s("copy"), s("-c:a"), s("copy"), s("-movflags"), s("+faststart"), p(out)]);
    let result = ffmpeg(&args, None, |_| {}).await;
    let _ = std::fs::remove_file(&srt);
    result
}

fn srt_time(t: f64) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub fn subtitles_srt(manifest: &Manifest) -> String {
    let mut lines: Vec<&Line> = manifest.lines.iter().collect();
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let name = manifest.characters.iter().find(|c| c.id == line.character).map_or("", |c| c.name.as_str());
        let text = if name.is_empty() { line.text.clone() } else { format!("{name}: {}", line.text) };
        let _ = write!(out, "{}\n{} --> {}\n{}\n\n", i + 1, srt_time(line.start), srt_time(line.end), text);
    }
    out
}

pub fn subtitles_vtt(manifest: &Manifest) -> String {
    let srt = subtitles_srt(manifest);
    let mut out = String::from("WEBVTT\n\n");
    for line in srt.lines() {
        if line.contains(" --> ") {
            out.push_str(&line.replace(',', "."));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_times() {
        assert_eq!(srt_time(3723.456), "01:02:03,456");
        let manifest = Manifest {
            characters: vec![crate::protocol::Character { id: "a".into(), name: "Alice".into(), ..Default::default() }],
            lines: vec![Line { id: "1".into(), character: "a".into(), start: 1.5, end: 2.25, text: "Hi".into() }],
            ..Default::default()
        };
        assert_eq!(subtitles_srt(&manifest), "1\n00:00:01,500 --> 00:00:02,250\nAlice: Hi\n\n");
        assert!(subtitles_vtt(&manifest).contains("00:00:01.500 --> 00:00:02.250"));
    }
}
