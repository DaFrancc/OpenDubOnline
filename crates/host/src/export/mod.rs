//! Videos to download, with optional extras: subtitles drawn on the picture,
//! an opening cast card and end credits. Each extra is an ASS subtitle file
//! that ffmpeg's libass draws, in the Inter fonts that come with the program
//! (assets/fonts, under the SIL Open Font License); the characters' pictures
//! on the card are laid over it with ffmpeg.
//!
//! Files:
//! - this file: the ffmpeg pipeline that puts the pieces together
//! - [`ass`]: writing ASS files and measuring text
//! - [`site`]: the site's colours and the credit with its QR code
//! - [`captions`]: subtitles on the picture
//! - [`intro`]: the opening card
//! - [`credits`]: the end credits

mod ass;
mod captions;
mod credits;
mod intro;
mod site;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::media;
use crate::protocol::{ExportOptions, IntroBackground, Manifest};

use ass::{BOLD, LICENSE, SEMIBOLD};
use captions::subtitles_ass;
use credits::credits_ass;
use intro::{Card, intro};

/// Tells the ass filter where the fonts are, in the work folder.
const FONTS: &str = ":fontsdir=fonts";

/// Who voices a character in the dub.
pub struct Voice {
    /// The character's id.
    pub id: String,
    pub character: String,
    /// A CSS colour such as #e0569b.
    pub color: String,
    /// The players' names; empty for the original voice.
    pub names: Vec<String>,
    /// The character's picture, if it has one.
    pub still: Option<PathBuf>,
}

/// Who recorded each line, by line id: the names a caption can show.
pub type Players = std::collections::HashMap<String, String>;

/// The names in `options` put in place of the clip's and the dub's: the
/// characters' names, who played them, and the title.
pub fn rename(manifest: &Manifest, voices: &mut [Voice], players: &mut Players, options: &ExportOptions) -> Manifest {
    let mut manifest = manifest.clone();
    if !options.title.trim().is_empty() {
        manifest.title = options.title.trim().chars().take(200).collect();
    }
    for (id, cast) in &options.cast {
        let (name, who) = (cast.name.trim(), cast.players.trim());
        if !name.is_empty()
            && let Some(c) = manifest.characters.iter_mut().find(|c| &c.id == id)
        {
            c.name = name.chars().take(100).collect();
        }
        for voice in voices.iter_mut().filter(|v| &v.id == id) {
            if !name.is_empty() {
                voice.character = name.chars().take(100).collect();
            }
            if !who.is_empty() {
                voice.names = vec![who.chars().take(100).collect()];
            }
        }
        if !who.is_empty() {
            for line in manifest.lines.iter().filter(|l| &l.character == id) {
                if let Some(p) = players.get_mut(&line.id) {
                    *p = who.chars().take(100).collect();
                }
            }
        }
    }
    manifest
}

/// The picture's size and frame rate.
struct Frame {
    w: f64,
    h: f64,
    fps: String,
}

/// ffmpeg's inputs, counted.
#[derive(Default)]
struct Inputs {
    args: Vec<String>,
    count: usize,
}

impl Inputs {
    fn file(&mut self, path: &Path) -> usize {
        self.args.extend(["-i".into(), path.to_string_lossy().into_owned()]);
        self.count += 1;
        self.count - 1
    }

    /// A picture, repeated for `seconds`.
    fn still(&mut self, path: &Path, frame: &Frame, seconds: f64) -> usize {
        self.args.extend(["-loop".into(), "1".into(), "-framerate".into(), frame.fps.clone()]);
        self.args.extend(["-t".into(), format!("{seconds:.3}")]);
        self.file(path)
    }
}

/// A folder for the files ffmpeg reads while making `out`, with the fonts.
fn work_folder(out: &Path) -> Result<PathBuf> {
    let work = out.with_extension("work");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join("fonts"))?;
    std::fs::write(work.join("fonts/Inter-SemiBold.otf"), SEMIBOLD)?;
    std::fs::write(work.join("fonts/Inter-Bold.otf"), BOLD)?;
    std::fs::write(work.join("fonts/OFL.txt"), LICENSE)?;
    Ok(work)
}

async fn frame(video: &Path) -> Result<(Frame, f64)> {
    let probe = media::probe(video).await?;
    let frame = Frame { w: f64::from(probe.width.max(16)), h: f64::from(probe.height.max(16)), fps: probe.fps };
    Ok((frame, probe.duration))
}

/// Makes the video at `out`. With no extras chosen, the plain video: the
/// picture as it is with the mix and a subtitle track. Otherwise everything
/// is drawn and encoded again: intro, clip and credits, one after another.
#[allow(clippy::too_many_arguments)]
pub async fn export(
    clip: &Path,
    mix: &Path,
    manifest: &Manifest,
    voices: &[Voice],
    players: &Players,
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
    let work = work_folder(&out)?;
    let result = run(&clip, &mix, manifest, voices, players, options, &out, &work, progress).await;
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// A picture of the opening card once everything on it is in place, as a
/// JPEG at `out`, to show before making the video.
pub async fn preview_intro(clip: &Path, manifest: &Manifest, voices: &[Voice], options: &ExportOptions, out: &Path) -> Result<()> {
    let clip = std::path::absolute(clip)?;
    let out = std::path::absolute(out)?;
    let work = work_folder(&out)?;
    let result = async {
        let (frame, _) = frame(&clip.join("video.mp4")).await?;
        let card = intro(&manifest.title, voices, options, frame.w, frame.h);
        std::fs::write(work.join("intro.ass"), &card.ass)?;
        let mut inputs = Inputs::default();
        let mut graph = intro_graph(&card, options, &clip, &frame, &mut inputs);
        graph.push_str("[vi]scale=960:-2[preview]");
        let mut args = inputs.args;
        args.extend(["-filter_complex".into(), graph, "-map".into(), "[preview]".into()]);
        args.extend(["-ss".into(), format!("{:.3}", card.settled), "-frames:v".into(), "1".into()]);
        args.extend(["-q:v".into(), "3".into(), out.to_string_lossy().into_owned()]);
        media::ffmpeg_in(Some(&work), &args, None, |_| {}).await
    }
    .await;
    let _ = std::fs::remove_dir_all(&work);
    result
}

#[allow(clippy::too_many_arguments)]
async fn run(
    clip: &Path,
    mix: &Path,
    manifest: &Manifest,
    voices: &[Voice],
    players: &Players,
    options: &ExportOptions,
    out: &Path,
    work: &Path,
    mut progress: impl FnMut(f32),
) -> Result<()> {
    let video = clip.join("video.mp4");
    let (frame, probed) = frame(&video).await?;
    let (w, h, fps) = (frame.w, frame.h, frame.fps.clone());
    let length = if probed > 0.0 { probed } else { manifest.duration };
    let mut inputs = Inputs::default();
    let mut graph = String::new();
    let silence = |label: &str, seconds: f64| {
        format!("anullsrc=r=44100:cl=stereo,atrim=end={seconds:.3},aformat=sample_fmts=fltp[{label}];")
    };

    // The opening card.
    let card = options.intro.then(|| intro(&manifest.title, voices, options, w, h));
    if let Some(card) = &card {
        std::fs::write(work.join("intro.ass"), &card.ass)?;
        graph.push_str(&intro_graph(card, options, clip, &frame, &mut inputs));
        graph.push_str(&silence("ai", card.length));
    }

    // The clip itself, with the lines on it if asked.
    let v = inputs.file(&video);
    let a = inputs.file(mix);
    let subs = if options.subtitles && !manifest.lines.is_empty() {
        std::fs::write(work.join("subs.ass"), subtitles_ass(manifest, players, &options.captions, length, w, h))?;
        format!(",ass=subs.ass{FONTS}")
    } else {
        String::new()
    };
    let _ = write!(
        graph,
        "[{v}:v]setsar=1,fps={fps}{subs},format=yuv420p,settb=AVTB[vm];\
         [{a}:a]aformat=sample_fmts=fltp:sample_rates=44100:channel_layouts=stereo,apad,atrim=end={length:.3}[am];"
    );

    // The card and the clip: one after the other, or dissolving into it.
    let mut parts: Vec<(&str, &str)> = Vec::new();
    let mut overlap = 0.0;
    match &card {
        Some(card) if card.crossfade > 0.0 => {
            overlap = card.crossfade;
            let _ = write!(
                graph,
                "[vi][vm]xfade=transition=fade:duration={overlap:.3}:offset={:.3}[vx];\
                 [ai][am]acrossfade=d={overlap:.3}[ax];",
                card.length - overlap
            );
            parts.push(("vx", "ax"));
        }
        Some(_) => parts.extend([("vi", "ai"), ("vm", "am")]),
        None => parts.push(("vm", "am")),
    }

    // White on black, rolling up.
    let mut credits = 0.0;
    if options.credits {
        let (ass, seconds) = credits_ass(&manifest.title, voices, options, w, h);
        std::fs::write(work.join("credits.ass"), ass)?;
        credits = seconds;
        let _ = write!(
            graph,
            "color=c=black:s={w}x{h}:r={fps}:d={seconds:.3},setsar=1,ass=credits.ass{FONTS},format=yuv420p,\
             settb=AVTB[vc];{}",
            silence("ac", seconds)
        );
        parts.push(("vc", "ac"));
    }

    for (v, a) in &parts {
        let _ = write!(graph, "[{v}][{a}]");
    }
    let _ = write!(graph, "concat=n={}:v=1:a=1[v][a]", parts.len());

    // Where the clip starts in the finished video.
    let start = card.as_ref().map_or(0.0, |c| c.length) - overlap;
    // Without lines on the picture, a subtitle track players can turn on.
    let mut maps = vec!["-map".into(), "[v]".into(), "-map".into(), "[a]".into()];
    if !options.subtitles && !manifest.lines.is_empty() {
        let mut moved = manifest.clone();
        for line in &mut moved.lines {
            line.start += start;
            line.end += start;
        }
        std::fs::write(work.join("lines.srt"), media::subtitles_srt(&moved))?;
        let s = inputs.file(Path::new("lines.srt"));
        maps.extend(["-map".into(), format!("{s}:s:0"), "-c:s".into(), "mov_text".into()]);
    }
    let mut args = inputs.args;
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
    media::ffmpeg_in(Some(work), &args, Some(start + length + credits), &mut progress).await
}

/// The filters that draw the opening card, ending in `[vi]`.
fn intro_graph(card: &Card, options: &ExportOptions, clip: &Path, frame: &Frame, inputs: &mut Inputs) -> String {
    let Frame { w, h, fps } = frame;
    let seconds = card.length;
    let poster = clip.join("poster.jpg");
    let mut graph = if options.intro_background == IntroBackground::Clip && poster.exists() {
        let i = inputs.still(&poster, frame, seconds);
        format!(
            "[{i}:v]boxblur=12:2,scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},\
             drawbox=c=0x{}@0.72:t=fill,",
            css_hex(site::BACKGROUND)
        )
    } else {
        format!("color=c=0x{}:s={w}x{h}:r={fps}:d={seconds:.3},", css_hex(site::BACKGROUND))
    };
    let _ = write!(graph, "setsar=1,fps={fps},ass=intro.ass{FONTS}[card0];");
    let mut last = "card0".to_string();
    for (n, photo) in card.photos.iter().enumerate() {
        let i = inputs.still(&photo.file, frame, seconds);
        let size = photo.size.round();
        let c = size / 2.0;
        let rise = photo.rise;
        let at = photo.at;
        let _ = write!(
            graph,
            "[{i}:v]scale={size}:{size}:force_original_aspect_ratio=increase,crop={size}:{size},format=rgba,\
             geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='255*clip({c}-hypot(X+0.5-{c},Y+0.5-{c})+0.5,0,1)',\
             fade=t=in:st={at:.3}:d=0.45:alpha=1[photo{n}];\
             [{last}][photo{n}]overlay=x={x:.0}:y='{y:.0}+{rise:.1}*min(1,max(0,1-(t-{at:.3})/0.6))':eval=frame[card{m}];",
            x = photo.x,
            y = photo.y,
            m = n + 1
        );
        last = format!("card{}", n + 1);
    }
    let out = if card.crossfade > 0.0 { String::new() } else { format!(",fade=t=out:st={:.3}:d=0.6", seconds - 1.0) };
    let _ = write!(graph, "[{last}]fade=t=in:d=0.5{out},format=yuv420p,settb=AVTB[vi];");
    graph
}

/// An ASS colour (blue, green, red) as ffmpeg's (red, green, blue).
fn css_hex(bgr: &str) -> String {
    format!("{}{}{}", &bgr[4..6], &bgr[2..4], &bgr[0..2])
}

/// Renders a sample video with every extra, and a preview of the card, to
/// look at by eye: `OPENDUB_SAMPLE=clipdir cargo test sample_export --
/// --ignored`, where the folder has video.mp4, poster.jpg and lines.json
/// (characters and lines). OPENDUB_CROSSFADE=1 dissolves the card into the clip.
#[cfg(test)]
#[tokio::test]
#[ignore]
async fn sample_export() {
    let dir = PathBuf::from(std::env::var("OPENDUB_SAMPLE").expect("OPENDUB_SAMPLE"));
    let mut manifest: Manifest = serde_json::from_str(&std::fs::read_to_string(dir.join("lines.json")).unwrap()).unwrap();
    manifest.title = "The Knock at the Door".into();
    for (i, line) in manifest.lines.iter_mut().enumerate() {
        line.id = i.to_string();
    }
    let voices: Vec<Voice> = manifest
        .characters
        .iter()
        .map(|c| Voice {
            id: c.id.clone(),
            character: c.name.clone(),
            color: c.color.clone(),
            names: if c.id == "bob" { vec!["Robin".into()] } else { vec!["Hosty".into()] },
            still: if c.id == "alice" { Some(dir.join("poster.jpg")) } else { None },
        })
        .collect();
    let crossfade = std::env::var("OPENDUB_CROSSFADE").is_ok();
    let options = ExportOptions {
        subtitles: true,
        intro: true,
        intro_tagline: "A Friday night production".into(),
        intro_transition: if crossfade { crate::protocol::IntroTransition::Crossfade } else { crate::protocol::IntroTransition::Separate },
        intro_crossfade: 1.5,
        credits: true,
        credits_above: "Recorded one Friday night\nover a lot of pizza".into(),
        credits_below: "No winds were harmed.".into(),
        credits_speed: 1.5,
        ..Default::default()
    };
    preview_intro(&dir, &manifest, &voices, &options, &dir.join("preview.jpg")).await.unwrap();
    let players: Players = manifest.lines.iter().map(|l| (l.id.clone(), if l.character == "bob" { "Robin" } else { "Hosty" }.to_string())).collect();
    export(&dir, &dir.join("video.mp4"), &manifest, &voices, &players, &options, &dir.join("out.mp4"), |_| {}).await.unwrap();
}
