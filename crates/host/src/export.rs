//! Videos to download, with optional extras: subtitles drawn on the picture,
//! an opening cast card and scrolling end credits. Each extra is an ASS
//! subtitle file that ffmpeg's libass draws, in the Inter fonts that come
//! with the program (assets/fonts, under the SIL Open Font License).

use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;

use crate::media;
use crate::protocol::{ExportOptions, Line, Manifest};

const SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.otf");
const BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.otf");
const LICENSE: &[u8] = include_bytes!("../assets/fonts/OFL.txt");

/// Inter's line height, in font sizes.
const LINE: f64 = 1.21;
/// Inter's average letter width, in font sizes (a little generous).
const LETTER: f64 = 0.56;

/// Who voices a character in the dub.
pub struct Voice {
    pub character: String,
    /// A CSS colour such as #e0569b.
    pub color: String,
    /// The players' names; empty for the original voice.
    pub names: Vec<String>,
}

/// Makes the video at `out`. With no extras chosen, the plain video: the
/// picture as it is with the mix and a subtitle track. Otherwise everything
/// is drawn and encoded again: intro, clip and credits, one after another.
pub async fn export(
    clip: &Path,
    mix: &Path,
    manifest: &Manifest,
    voices: &[Voice],
    options: &ExportOptions,
    out: &Path,
    progress: impl FnMut(f32),
) -> Result<()> {
    if options.plain() {
        return media::export(clip, mix, manifest, out).await;
    }
    let clip = std::path::absolute(clip)?;
    let mix = std::path::absolute(mix)?;
    let out = std::path::absolute(out)?;
    let work = out.with_extension("work");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join("fonts"))?;
    std::fs::write(work.join("fonts/Inter-SemiBold.otf"), SEMIBOLD)?;
    std::fs::write(work.join("fonts/Inter-Bold.otf"), BOLD)?;
    std::fs::write(work.join("fonts/OFL.txt"), LICENSE)?;
    let result = run(&clip, &mix, manifest, voices, options, &out, &work, progress).await;
    let _ = std::fs::remove_dir_all(&work);
    result
}

#[allow(clippy::too_many_arguments)]
async fn run(
    clip: &Path,
    mix: &Path,
    manifest: &Manifest,
    voices: &[Voice],
    options: &ExportOptions,
    out: &Path,
    work: &Path,
    mut progress: impl FnMut(f32),
) -> Result<()> {
    let video = clip.join("video.mp4");
    let probe = media::probe(&video).await?;
    let (w, h) = (f64::from(probe.width.max(16)), f64::from(probe.height.max(16)));
    let fps = probe.fps.as_str();
    let length = if probe.duration > 0.0 { probe.duration } else { manifest.duration };
    let fonts = ":fontsdir=fonts";

    let mut args: Vec<String> = Vec::new();
    let mut inputs = 0;
    let mut input = |args: &mut Vec<String>, extra: &[String]| {
        args.extend_from_slice(extra);
        inputs += 1;
        inputs - 1
    };
    let mut graph = String::new();
    let mut parts: Vec<(&str, &str)> = Vec::new();
    let silence = |label: &str, seconds: f64| {
        format!("anullsrc=r=44100:cl=stereo,atrim=end={seconds:.3},aformat=sample_fmts=fltp[{label}];")
    };

    // The opening card, over a dark, blurred still of the clip.
    let mut intro = 0.0;
    if options.intro {
        let (ass, seconds) = intro_ass(&manifest.title, voices, w, h);
        std::fs::write(work.join("intro.ass"), ass)?;
        intro = seconds;
        let poster = clip.join("poster.jpg");
        let background = if poster.exists() {
            let still = [
                "-loop".into(),
                "1".into(),
                "-framerate".into(),
                fps.into(),
                "-t".into(),
                format!("{seconds:.3}"),
                "-i".into(),
                poster.to_string_lossy().into_owned(),
            ];
            let i = input(&mut args, &still);
            format!(
                "[{i}:v]boxblur=10:2,scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},\
                 drawbox=c=black@0.6:t=fill"
            )
        } else {
            format!("color=c=0x100e16:s={w}x{h}:r={fps}:d={seconds:.3}")
        };
        let _ = write!(
            graph,
            "{background},setsar=1,fps={fps},ass=intro.ass{fonts},fade=t=in:d=0.5,\
             fade=t=out:st={:.3}:d=0.6,format=yuv420p[vi];{}",
            seconds - 0.6,
            silence("ai", seconds)
        );
        parts.push(("vi", "ai"));
    }

    // The clip itself, with the lines on it if asked.
    let v = input(&mut args, &["-i".into(), video.to_string_lossy().into_owned()]);
    let a = input(&mut args, &["-i".into(), mix.to_string_lossy().into_owned()]);
    let subs = if options.subtitles && !manifest.lines.is_empty() {
        std::fs::write(work.join("subs.ass"), subtitles_ass(manifest, length, w, h))?;
        format!(",ass=subs.ass{fonts}")
    } else {
        String::new()
    };
    let _ = write!(
        graph,
        "[{v}:v]setsar=1,fps={fps}{subs},format=yuv420p[vm];\
         [{a}:a]aformat=sample_fmts=fltp:sample_rates=44100:channel_layouts=stereo,apad,atrim=end={length:.3}[am];"
    );
    parts.push(("vm", "am"));

    // White on black, rolling up.
    let mut credits = 0.0;
    if options.credits {
        let (ass, seconds) = credits_ass(&manifest.title, voices, options, w, h);
        std::fs::write(work.join("credits.ass"), ass)?;
        credits = seconds;
        let _ = write!(
            graph,
            "color=c=black:s={w}x{h}:r={fps}:d={seconds:.3},setsar=1,ass=credits.ass{fonts},format=yuv420p[vc];{}",
            silence("ac", seconds)
        );
        parts.push(("vc", "ac"));
    }

    for (v, a) in &parts {
        let _ = write!(graph, "[{v}][{a}]");
    }
    let _ = write!(graph, "concat=n={}:v=1:a=1[v][a]", parts.len());

    // Without lines on the picture, a subtitle track players can turn on.
    let soft = !options.subtitles && !manifest.lines.is_empty();
    let mut maps = vec!["-map".into(), "[v]".into(), "-map".into(), "[a]".into()];
    if soft {
        let mut moved = manifest.clone();
        for line in &mut moved.lines {
            line.start += intro;
            line.end += intro;
        }
        std::fs::write(work.join("lines.srt"), media::subtitles_srt(&moved))?;
        let s = input(&mut args, &["-i".into(), "lines.srt".into()]);
        maps.extend(["-map".into(), format!("{s}:s:0"), "-c:s".into(), "mov_text".into()]);
    }
    args.extend(["-filter_complex".into(), graph]);
    args.extend(maps);
    args.extend(
        [
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a",
            "192k", "-movflags", "+faststart",
        ]
        .map(String::from),
    );
    args.push(out.to_string_lossy().into_owned());
    media::ffmpeg_in(Some(work), &args, Some(intro + length + credits), &mut progress).await
}

// ASS writing.

fn ass_time(t: f64) -> String {
    let cs = (t.max(0.0) * 100.0).round() as u64;
    format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100)
}

/// A CSS colour as ASS writes it (blue, green, red), or white.
fn bgr(css: &str) -> String {
    let hex = css.trim().trim_start_matches('#');
    let hex: String = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 => hex.to_string(),
        _ => return "FFFFFF".into(),
    };
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return "FFFFFF".into();
    }
    format!("{}{}{}", &hex[4..6], &hex[2..4], &hex[0..2]).to_uppercase()
}

/// Text written as it is: braces and backslashes would be read as commands.
fn escape(text: &str) -> String {
    text.trim()
        .replace('\\', "/")
        .replace('{', "(")
        .replace('}', ")")
        .replace("\r\n", "\n")
        .replace('\n', "\\N")
}

/// How many rows `text` wraps to at `size` in `width` pixels: a guess.
fn rows(text: &str, size: f64, width: f64) -> f64 {
    let letters = text.chars().count().max(1) as f64;
    (letters * LETTER * size / width.max(1.0)).ceil().max(1.0)
}

fn header(w: f64, h: f64, styles: &[String]) -> String {
    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {h}\nWrapStyle: 0\n\
         ScaledBorderAndShadow: yes\nYCbCr Matrix: None\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, \
         Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, \
         MarginL, MarginR, MarginV, Encoding\n"
    );
    for style in styles {
        out.push_str(style);
        out.push('\n');
    }
    out.push_str("\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    out
}

/// A style in Inter: white, no outline unless `box_pad`, which puts the text
/// on a dark see-through box with that much room around it.
fn style(name: &str, size: f64, align: u8, margin_x: f64, box_pad: Option<f64>) -> String {
    let (border, outline) = match box_pad {
        Some(pad) => (3, pad),
        None => (1, 0.0),
    };
    format!(
        "Style: {name},Inter,{size:.0},&H00FFFFFF,&H00FFFFFF,&H4C0A080E,&H00000000,0,0,0,0,100,100,0,0,\
         {border},{outline:.1},0,{align},{margin_x:.0},{margin_x:.0},0,1"
    )
}

fn event(out: &mut String, style: &str, start: f64, end: f64, text: &str) {
    let _ = writeln!(out, "Dialogue: 0,{},{},{style},,0,0,0,,{text}", ass_time(start), ass_time(end));
}

/// Each line along the bottom while it is said: it rises into place as it
/// fades in, and sinks as it fades out. Lines said at once stack upwards.
pub fn subtitles_ass(manifest: &Manifest, length: f64, w: f64, h: f64) -> String {
    let size = (h * 0.048).round();
    let pad = (size * 0.32).round();
    let margin_x = (w * 0.08).round();
    let bottom = h - (h * 0.065).round();
    let rise = size * 0.6;
    let gap = size * 0.3;
    let fade = 0.22;
    let fade_ms = (fade * 1000.0) as u32;
    let x = (w / 2.0).round();

    let mut out = header(w, h, &[style("Line", size, 2, margin_x, Some(pad))]);
    let mut lines: Vec<&Line> = manifest.lines.iter().filter(|l| !l.text.trim().is_empty()).collect();
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    // Each placed line: when it shows, and its lowest and highest pixel up from
    // the bottom edge.
    let mut placed: Vec<(f64, f64, f64, f64)> = Vec::new();
    for line in lines {
        let character = manifest.characters.iter().find(|c| c.id == line.character);
        let name = character.map_or("", |c| c.name.as_str());
        let color = character.map_or_else(|| "FFFFFF".into(), |c| bgr(&c.color));
        let words = escape(&line.text);
        let text = if name.is_empty() {
            words.clone()
        } else {
            format!("{{\\b1\\c&H{color}&}}{}:{{\\b0\\c&HFFFFFF&}} {words}", escape(name))
        };
        let start = (line.start - 0.1).max(0.0);
        let end = line.end.max(start + fade).min(length);
        let shown = (start, (end + fade).min(length));
        let tall = rows(&format!("{name}: {}", line.text), size, w - 2.0 * margin_x - 2.0 * pad) * size * LINE + 2.0 * pad;
        let overlapping: Vec<_> = placed.iter().filter(|p| p.0 < shown.1 && shown.0 < p.1).collect();
        let mut low = 0.0;
        let mut tries: Vec<f64> = std::iter::once(0.0).chain(overlapping.iter().map(|p| p.3 + gap)).collect();
        tries.sort_by(f64::total_cmp);
        for t in tries {
            if overlapping.iter().all(|p| t + tall + gap <= p.2 || t >= p.3 + gap) {
                low = t;
                break;
            }
        }
        placed.push((shown.0, shown.1, low, low + tall));
        let y = (bottom - low).round();
        let below = (y + rise).round();
        if end > start {
            let anim = (fade_ms as f64).min((end - start) * 1000.0) as u32;
            event(&mut out, "Line", start, end, &format!("{{\\move({x},{below},{x},{y},0,{anim})\\fad({anim},0)}}{text}"));
        }
        if shown.1 > end {
            event(&mut out, "Line", end, shown.1, &format!("{{\\move({x},{y},{x},{below})\\fad(0,{fade_ms})}}{text}"));
        }
    }
    out
}

/// The opening card: the title, then who plays whom, one by one. Returns the
/// file and how long the card lasts.
pub fn intro_ass(title: &str, voices: &[Voice], w: f64, h: f64) -> (String, f64) {
    let cast: Vec<&Voice> = voices.iter().filter(|v| !v.names.is_empty()).collect();
    let n = cast.len() as f64;
    let title_size = (h * 0.07).round();
    let small = (h * 0.03).round();
    let row = (h * 0.052).min(h * 0.55 / n.max(1.0) / 1.5).round();
    let row_step = row * 1.5;
    let block = title_size * LINE + if cast.is_empty() { 0.0 } else { h * 0.05 + small * LINE + h * 0.035 + n * row_step };
    let mut y = ((h - block) / 2.0).round();
    let x = (w / 2.0).round();
    let gap = (w * 0.03).round();
    let stagger = if cast.is_empty() { 0.0 } else { (2.2 / n).min(0.4) };
    let last = 0.9 + (n - 1.0).max(0.0) * stagger;
    let length = if cast.is_empty() { 3.0 } else { last + 0.6 + 2.2 + 0.6 };
    let rise = (h * 0.025).round();

    let mut out = header(w, h, &[style("Card", row, 8, w * 0.05, None)]);
    let mut show = |at: f64, align: u8, x: f64, y: f64, size: f64, extra: &str, text: &str| {
        let move_ms = 600;
        event(
            &mut out,
            "Card",
            at,
            length,
            &format!(
                "{{\\an{align}\\fs{size}{extra}\\move({x},{},{x},{y},0,{move_ms})\\fad(450,0)}}{text}",
                y + rise
            ),
        );
    };
    show(0.3, 8, x, y, title_size, "\\b1", &escape(title));
    y += title_size * LINE;
    if !cast.is_empty() {
        y += h * 0.05;
        show(0.6, 8, x, y, small, "\\fsp6\\c&HB4B4B4&", "STARRING");
        y += small * LINE + h * 0.035;
        let room = w / 2.0 - gap * 1.6 - w * 0.05;
        for (i, voice) in cast.iter().enumerate() {
            let at = 0.9 + i as f64 * stagger;
            let names = voice.names.join(" & ");
            let longest = names.chars().count().max(voice.character.chars().count()).max(1) as f64;
            let size = row.min((room / (longest * LETTER)).floor()).max(small);
            let mid = y + (row - size) / 2.0;
            show(at, 9, x - gap * 1.6, mid, size, "\\b1", &escape(&names));
            let as_size = (row * 0.55).max(small).round();
            show(at, 8, x, y + (row - as_size) / 2.0 + as_size * 0.1, as_size, "\\c&HB4B4B4&", "as");
            show(at, 7, x + gap * 1.6, mid, size, &format!("\\c&H{}&", bgr(&voice.color)), &escape(&voice.character));
            y += row_step;
        }
    }
    (out, length)
}

/// End credits, white on black, rolling up from the bottom: the person's own
/// text, the title, the cast, then the rest of their text. Returns the file and
/// how long the credits last.
pub fn credits_ass(title: &str, voices: &[Voice], options: &ExportOptions, w: f64, h: f64) -> (String, f64) {
    let body = (h * 0.045).round();
    let small = (h * 0.026).round();
    let big = (h * 0.07).round();
    let own = (h * 0.04).round();
    let width = w * 0.8;
    // Each row: its size, its look and its text.
    let mut rows_out: Vec<(f64, String, String)> = Vec::new();
    let gap = |rows: &mut Vec<(f64, String, String)>, size: f64| rows.push((size, String::new(), "\\h".into()));
    let text_block = |rows: &mut Vec<(f64, String, String)>, text: &str| {
        for line in text.trim().lines() {
            rows.push((own, "\\b0\\c&HFFFFFF&".into(), if line.trim().is_empty() { "\\h".into() } else { escape(line) }));
        }
    };
    if !options.credits_above.trim().is_empty() {
        text_block(&mut rows_out, &options.credits_above);
        gap(&mut rows_out, big);
    }
    rows_out.push((big, "\\b1\\c&HFFFFFF&".into(), escape(title)));
    gap(&mut rows_out, big);
    rows_out.push((small, "\\b0\\fsp6\\c&HB4B4B4&".into(), "CAST".into()));
    gap(&mut rows_out, small);
    for voice in voices {
        rows_out.push((small, "\\b0\\fsp3\\c&HB4B4B4&".into(), escape(&voice.character.to_uppercase())));
        if voice.names.is_empty() {
            rows_out.push((body, "\\b0\\fsp0\\c&HFFFFFF&".into(), "Original voice".into()));
        }
        for name in &voice.names {
            rows_out.push((body, "\\b1\\fsp0\\c&HFFFFFF&".into(), escape(name)));
        }
        gap(&mut rows_out, body);
    }
    gap(&mut rows_out, body);
    rows_out.push((small, "\\b0\\fsp2\\c&HB4B4B4&".into(), "Dubbed with OpenDubOnline".into()));
    if !options.credits_below.trim().is_empty() {
        gap(&mut rows_out, big);
        text_block(&mut rows_out, &options.credits_below);
    }

    let mut tall = 0.0;
    let mut text = String::new();
    for (i, (size, look, words)) in rows_out.iter().enumerate() {
        if i > 0 {
            text.push_str("\\N");
        }
        let _ = write!(text, "{{\\fs{size}\\fsp0{look}}}{words}");
        tall += rows(words, *size, width) * size * LINE;
    }
    // A little extra, so the last row is surely gone before the end.
    let tall = (tall * 1.04 + h * 0.04).round();
    let speed = if options.credits_speed > 0.0 { options.credits_speed.clamp(0.25, 4.0) } else { 1.0 };
    let pixels_per_second = h * 0.1 * speed;
    let roll = (h + tall) / pixels_per_second;
    let length = roll + 0.4;
    let x = (w / 2.0).round();
    let mut out = header(w, h, &[style("Credits", body, 8, w * 0.1, None)]);
    let ms = (roll * 1000.0).round() as u64;
    event(&mut out, "Credits", 0.0, length, &format!("{{\\move({x},{h},{x},{},0,{ms})}}{text}", -tall));
    (out, length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Character;

    #[test]
    fn colors_and_times() {
        assert_eq!(bgr("#e0569b"), "9B56E0");
        assert_eq!(bgr("#abc"), "CCBBAA");
        assert_eq!(bgr("red"), "FFFFFF");
        assert_eq!(ass_time(3723.456), "1:02:03.46");
        assert_eq!(escape("a {b}\\c\nd"), "a (b)/c\\Nd");
    }

    #[test]
    fn overlapping_lines_stack() {
        let manifest = Manifest {
            characters: vec![Character { id: "a".into(), name: "Al".into(), color: "#ff0000".into(), ..Default::default() }],
            lines: vec![
                Line { id: "1".into(), character: "a".into(), start: 1.0, end: 3.0, text: "One".into() },
                Line { id: "2".into(), character: "a".into(), start: 2.0, end: 4.0, text: "Two".into() },
            ],
            ..Default::default()
        };
        let ass = subtitles_ass(&manifest, 10.0, 1280.0, 720.0);
        let ys: Vec<&str> = ass.lines().filter(|l| l.starts_with("Dialogue")).collect();
        assert_eq!(ys.len(), 4);
        // Both rise into place and sink away; the second sits above the first.
        assert!(ys[0].contains("\\move(640,694,640,673,0,220)\\fad(220,0)"));
        assert!(ys[1].contains("\\fad(0,220)"));
        assert!(ys[0].contains("\\c&H0000FF&}Al:"));
        let first_y = 673.0;
        let second: f64 = ys[2].split("\\move(").nth(1).unwrap().split(',').nth(3).unwrap().parse().unwrap();
        assert!(second < first_y - 40.0, "{second}");
    }
}

/// Renders a sample video with every extra, to look at by eye:
/// `OPENDUB_SAMPLE=clipdir cargo test sample_export -- --ignored`, where the
/// folder has video.mp4, poster.jpg and lines.json (characters and lines).
#[cfg(test)]
#[tokio::test]
#[ignore]
async fn sample_export() {
    let dir = std::path::PathBuf::from(std::env::var("OPENDUB_SAMPLE").expect("OPENDUB_SAMPLE"));
    let mut manifest: Manifest = serde_json::from_str(&std::fs::read_to_string(dir.join("lines.json")).unwrap()).unwrap();
    manifest.title = "The Knock at the Door".into();
    for (i, line) in manifest.lines.iter_mut().enumerate() {
        line.id = i.to_string();
    }
    let voices: Vec<Voice> = manifest
        .characters
        .iter()
        .map(|c| Voice {
            character: c.name.clone(),
            color: c.color.clone(),
            names: if c.id == "bob" { vec![] } else { vec![format!("{}'s friend", c.name)] },
        })
        .collect();
    let options = ExportOptions {
        subtitles: true,
        intro: true,
        credits: true,
        credits_above: "Recorded one Friday night\nover a lot of pizza".into(),
        credits_below: "No winds were harmed.".into(),
        credits_speed: 1.5,
    };
    export(&dir, &dir.join("video.mp4"), &manifest, &voices, &options, &dir.join("out.mp4"), |_| {}).await.unwrap();
}
