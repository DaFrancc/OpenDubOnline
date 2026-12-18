//! Videos to download, with optional extras: subtitles drawn on the picture,
//! an opening cast card and end credits. Each extra is an ASS subtitle file
//! that ffmpeg's libass draws, in the Inter fonts that come with the program
//! (assets/fonts, under the SIL Open Font License); the characters' pictures
//! on the card are laid over it with ffmpeg.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::media;
use crate::protocol::{
    CaptionLook, CaptionMotion, CaptionNames, CaptionOptions, CaptionPosition, ExportOptions, IntroBackground, IntroTransition,
    Line, Manifest,
};

const SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.otf");
const BOLD: &[u8] = include_bytes!("../assets/fonts/Inter-Bold.otf");
const LICENSE: &[u8] = include_bytes!("../assets/fonts/OFL.txt");

/// A line's height, in font sizes: libass sizes a font by its height from
/// top to bottom, not by its em as browsers do.
const LINE: f64 = 1.0;
/// Inter's average letter width, in font sizes (a little generous).
const LETTER: f64 = 0.56;
/// Tells the ass filter where the fonts are, in the work folder.
const FONTS: &str = ":fontsdir=fonts";

/// The site's colours, as ASS writes them (blue, green, red).
mod site {
    pub const BACKGROUND: &str = "1B1315";
    pub const PANEL: &str = "291D20";
    pub const LINE: &str = "47353A";
    pub const TEXT: &str = "F3E9EC";
    pub const MUTED: &str = "B39EA4";
    pub const ACCENT: &str = "7E5FFF";
    /// The dark letters on a coloured avatar.
    pub const INK: &str = "170F12";
}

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

fn event(out: &mut String, style: &str, start: f64, end: f64, text: &str) {
    let _ = writeln!(out, "Dialogue: 0,{},{},{style},,0,0,0,,{text}", ass_time(start), ass_time(end));
}

/// Widths of text in the bundled fonts, so boxes fit their words and lines
/// break where they should (libass is told not to break them itself).
mod measure {
    use std::sync::OnceLock;

    struct Faces {
        semibold: ttf_parser::Face<'static>,
        bold: ttf_parser::Face<'static>,
    }

    fn faces() -> &'static Faces {
        static FACES: OnceLock<Faces> = OnceLock::new();
        FACES.get_or_init(|| Faces {
            semibold: ttf_parser::Face::parse(super::SEMIBOLD, 0).expect("the bundled font"),
            bold: ttf_parser::Face::parse(super::BOLD, 0).expect("the bundled font"),
        })
    }

    /// How wide `text` is at ASS font size `size`.
    pub fn width(text: &str, size: f64, bold: bool) -> f64 {
        let faces = faces();
        let face = if bold { &faces.bold } else { &faces.semibold };
        // libass's size is the font's full height, as VSFilter's was.
        let em = f64::from(face.ascender()) - f64::from(face.descender());
        let units: f64 = text
            .chars()
            .map(|c| {
                face.glyph_index(c)
                    .and_then(|g| face.glyph_hor_advance(g))
                    .map_or(em * 0.6, f64::from)
            })
            .sum();
        units / em * size
    }
}

/// Words in one look, for breaking into lines.
struct Run<'a> {
    text: &'a str,
    bold: bool,
    /// ASS commands that start the run.
    look: String,
}

/// Breaks `runs` into lines no wider than `width` at `size`. Returns each
/// line as ASS text and how wide it is.
fn break_lines(runs: &[Run], size: f64, width: f64) -> Vec<(String, f64)> {
    let mut lines: Vec<(String, f64)> = Vec::new();
    let (mut line, mut line_w) = (String::new(), 0.0);
    let mut current_look: Option<&str> = None;
    for run in runs {
        let space = measure::width(" ", size, run.bold);
        for word in run.text.split_whitespace() {
            let word_w = measure::width(word, size, run.bold);
            let needs_space = line_w > 0.0;
            if needs_space && line_w + space + word_w > width {
                lines.push((std::mem::take(&mut line), line_w));
                line_w = 0.0;
                current_look = None;
            }
            if line_w > 0.0 {
                line.push(' ');
                line_w += space;
            }
            if current_look != Some(run.look.as_str()) {
                let _ = write!(line, "{{{}}}", run.look);
                current_look = Some(run.look.as_str());
            }
            line.push_str(&escape(word));
            line_w += word_w;
        }
    }
    if line_w > 0.0 {
        lines.push((line, line_w));
    }
    lines
}

/// Lines said at the same time for longer than this are stacked; lines that
/// only touch take each other's place.
const TOGETHER: f64 = 0.3;

/// Each line written on the picture while it is said, as `options` asks.
/// `players` gives who recorded each line, by line id. Lines said together
/// stack; a line that follows another takes its place.
pub fn subtitles_ass(
    manifest: &Manifest,
    players: &std::collections::HashMap<String, String>,
    options: &CaptionOptions,
    length: f64,
    w: f64,
    h: f64,
) -> String {
    let u = h.min(w * 0.5625) / 100.0;
    let size = (4.4 * u * options.size.clamp(0.6, 1.6)).round();
    let boxed = options.look == CaptionLook::Box;
    let (pad_x, pad_y) = if boxed { ((0.7 * size).round(), (0.42 * size).round()) } else { (0.0, 0.0) };
    let bar = if boxed { (0.2 * size).max(2.0).round() } else { 0.0 };
    let radius = (0.33 * size).round();
    let outline = (0.08 * size).max(1.5);
    let margin = (4.2 * u).round();
    let gap = (0.3 * size).round();
    let fade = if options.motion == CaptionMotion::None { 0.0 } else { 0.22 };
    let rise = if options.motion == CaptionMotion::Rise { (0.55 * size).round() } else { 0.0 };
    let lead = if options.motion == CaptionMotion::None { 0.0 } else { 0.1 };
    let room = w * 0.86 - 2.0 * pad_x - bar;

    let mut lines: Vec<&Line> = manifest
        .lines
        .iter()
        .filter(|l| !l.text.trim().is_empty() && (!options.only_dubbed || players.contains_key(&l.id)))
        .collect();
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));

    // Each caption: its line, its text, its box, when it shows, and where.
    struct Caption {
        start: f64,
        end: f64,
        /// When it must be gone, for the line that takes its place.
        gone: f64,
        text: String,
        color: String,
        box_w: f64,
        box_h: f64,
        /// From the edge of the screen it sits at.
        offset: f64,
    }
    let mut captions: Vec<Caption> = Vec::new();
    for line in lines {
        let character = manifest.characters.iter().find(|c| c.id == line.character);
        let character_name = character.map_or("", |c| c.name.as_str());
        let player = players.get(&line.id).map(String::as_str);
        let label = match (options.names, player) {
            (CaptionNames::None, _) => String::new(),
            (CaptionNames::Character, _) | (CaptionNames::Player | CaptionNames::Both, None) => character_name.to_string(),
            (CaptionNames::Player, Some(p)) => p.to_string(),
            (CaptionNames::Both, Some(p)) if character_name.is_empty() => p.to_string(),
            (CaptionNames::Both, Some(p)) => format!("{character_name} ({p})"),
        };
        let color = character.map_or_else(|| "FFFFFF".into(), |c| bgr(&c.color));
        let name_color = if options.colour_names { color.clone() } else { "FFFFFF".into() };
        let label = if label.trim().is_empty() { String::new() } else { format!("{}:", label.trim()) };
        let runs = [
            Run { text: &label, bold: true, look: format!("\\b1\\1c&H{name_color}&") },
            Run { text: &line.text, bold: false, look: "\\b0\\1c&HFFFFFF&".into() },
        ];
        let broken = break_lines(&runs, size, room);
        let text_w = broken.iter().map(|(_, w)| *w).fold(0.0, f64::max);
        let text = broken.into_iter().map(|(t, _)| t).collect::<Vec<_>>().join("\\N");
        let rows = text.matches("\\N").count() as f64 + 1.0;
        let box_w = (text_w + 2.0 * pad_x + bar).ceil();
        let box_h = (rows * size * LINE + 2.0 * pad_y).round();

        let start = (line.start - lead).max(0.0);
        let end = line.end.max(start + fade + 0.1).min(length);
        // Lines said together stack, lowest first; any other caption still
        // showing goes, so this one takes its place.
        let together = |c: &Caption| c.end.min(end) - c.start.max(start) > TOGETHER;
        let mut offset = 0.0;
        let mut tries: Vec<f64> =
            std::iter::once(0.0).chain(captions.iter().filter(|c| together(c)).map(|c| c.offset + c.box_h + gap)).collect();
        tries.sort_by(f64::total_cmp);
        for t in tries {
            if captions.iter().filter(|c| together(c)).all(|c| t + box_h + gap <= c.offset || t >= c.offset + c.box_h + gap) {
                offset = t;
                break;
            }
        }
        for c in captions.iter_mut().filter(|c| !together(c) && c.gone > start) {
            c.gone = start;
        }
        captions.push(Caption { start, end, gone: (end + fade).min(length), text, color, box_w, box_h, offset });
    }

    let style = format!(
        "Style: Line,Inter,{size:.0},&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,7,0,0,0,1"
    );
    let mut out = header(w, h, &[style]);
    for c in &captions {
        let x = ((w - c.box_w) / 2.0).round();
        let y = match options.position {
            CaptionPosition::Bottom => h - margin - c.offset - c.box_h,
            CaptionPosition::Top => margin + c.offset,
        }
        .round();
        // Shown in full until it ends, or until the next caption needs its
        // place (then it goes quickly).
        let leave = if c.gone < c.end + 0.05 { (c.gone - c.start).clamp(0.0, 0.12) } else { c.gone - c.end };
        let held = c.gone - leave;
        let pieces: Vec<(f64, String)> = if boxed {
            let body = "\\p1\\bord0\\shad0\\1c&H0E080A&\\1a&H33&";
            let stripe = format!("\\p1\\bord0\\shad0\\1c&H{}&\\clip({x},0,{},{h})", c.color, x + bar);
            vec![
                (0.0, format!("{{{body}}}{}{{\\p0}}", rounded(c.box_w, c.box_h, radius))),
                (0.0, format!("{{{stripe}}}{}{{\\p0}}", rounded(radius * 2.0 + bar, c.box_h, radius))),
                (bar + pad_x, format!("{{\\q2\\bord0\\shad0}}{}", c.text)),
            ]
        } else {
            vec![(w / 2.0 - x, format!("{{\\an8\\q2\\bord{outline:.1}\\3c&H000000&\\shad0}}{}", c.text))]
        };
        for (dx, body) in pieces {
            let px = (x + dx).round();
            let ty = if dx > 0.0 && boxed { y + pad_y } else { y };
            let (enter, exit) = match options.motion {
                CaptionMotion::Rise => (
                    format!("\\move({px},{},{px},{ty},0,{})\\fad({},0)", ty + rise, ms(fade.min(held - c.start)), ms(fade)),
                    format!("\\move({px},{ty},{px},{})\\fad(0,{})", ty + rise, ms(leave)),
                ),
                CaptionMotion::Fade => (
                    format!("\\pos({px},{ty})\\fad({},0)", ms(fade.min(held - c.start))),
                    format!("\\pos({px},{ty})\\fad(0,{})", ms(leave)),
                ),
                CaptionMotion::None => (format!("\\pos({px},{ty})"), format!("\\pos({px},{ty})")),
            };
            // An ASS line takes the first \an it is given: put the alignment first.
            let (align, rest) = match body.strip_prefix("{\\an8") {
                Some(rest) => ("\\an8", format!("{{{}", rest)),
                None => ("\\an7", body.clone()),
            };
            if held > c.start {
                event(&mut out, "Line", c.start, held, &format!("{{{align}{enter}}}{rest}"));
            }
            if leave > 0.01 {
                event(&mut out, "Line", held, c.gone, &format!("{{{align}{exit}}}{rest}"));
            }
        }
    }
    out
}

fn ms(seconds: f64) -> u32 {
    (seconds.max(0.0) * 1000.0).round() as u32
}

// The opening card.

/// The opening card: its drawing, how long it lasts, the characters'
/// pictures to lay over it, and when everything on it is in place.
struct Card {
    ass: String,
    length: f64,
    /// Seconds of dissolve into the clip; 0 when the card stands alone.
    crossfade: f64,
    photos: Vec<Photo>,
    settled: f64,
}

/// A character's picture on the card: a circle `size` across at `x`, `y`,
/// rising `rise` pixels into place from `at` seconds.
struct Photo {
    file: PathBuf,
    x: f64,
    y: f64,
    size: f64,
    rise: f64,
    at: f64,
}

/// An ASS drawing of a rectangle with round corners, from (0, 0).
fn rounded(w: f64, h: f64, r: f64) -> String {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = r * 0.4477; // a quarter circle, as a curve
    format!(
        "m {r:.1} 0 l {a:.1} 0 b {b:.1} 0 {w:.1} {k:.1} {w:.1} {r:.1} l {w:.1} {c:.1} b {w:.1} {d:.1} {b:.1} {h:.1} {a:.1} {h:.1} \
         l {r:.1} {h:.1} b {k:.1} {h:.1} 0 {d:.1} 0 {c:.1} l 0 {r:.1} b 0 {k:.1} {k:.1} 0 {r:.1} 0",
        a = w - r,
        b = w - k,
        c = h - r,
        d = h - k,
    )
}

/// Where the project lives, for the site credit.
const REPO_URL: &str = "https://github.com/DaFrancc/OpenDubOnline";
const REPO_TEXT: &str = "github.com/DaFrancc/OpenDubOnline";

/// A QR code for the project's page as two ASS drawings, both from (0, 0):
/// a light rounded square with a quiet margin, and the dark squares on it.
/// Modules are whole pixels so the edges stay sharp. Also returns the size.
fn qr(module: f64) -> (String, String, f64) {
    let code = qrcode::QrCode::new(REPO_URL).expect("the link fits in a QR code");
    let colors = code.to_colors();
    let n = (colors.len() as f64).sqrt() as usize;
    let quiet = 2.0;
    let size = (n as f64 + 2.0 * quiet) * module;
    let mut dark = String::new();
    for row in 0..n {
        let mut col = 0;
        while col < n {
            if colors[row * n + col] == qrcode::Color::Dark {
                let start = col;
                while col < n && colors[row * n + col] == qrcode::Color::Dark {
                    col += 1;
                }
                let (x0, x1) = ((start as f64 + quiet) * module, (col as f64 + quiet) * module);
                let (y0, y1) = ((row as f64 + quiet) * module, (row as f64 + 1.0 + quiet) * module);
                let _ = write!(dark, "m {x0:.0} {y0:.0} l {x1:.0} {y0:.0} l {x1:.0} {y1:.0} l {x0:.0} {y1:.0} ");
            } else {
                col += 1;
            }
        }
    }
    (rounded(size, size, module * 1.5), dark.trim_end().to_string(), size)
}

/// The card, made to look like the site's panels: a dark rounded panel with
/// the title, then a row per character with its picture in a ring of its
/// colour, "PLAYER" over "as CHARACTER". It eases in a piece at a time.
fn intro(title: &str, voices: &[Voice], options: &ExportOptions, w: f64, h: f64) -> Card {
    let u = h.min(w * 0.5625) / 100.0;
    let cast: Vec<&Voice> = voices.iter().filter(|v| !v.names.is_empty()).collect();
    let n = cast.len();
    let columns = n.div_ceil(5).clamp(1, 3);
    let per_column = n.div_ceil(columns).max(1);
    let k = (6.0 / per_column as f64).min(1.0);
    let avatar = (6.6 * u * k).round();
    let pitch = avatar + 2.2 * u * k;
    let (name_size, as_size) = ((3.3 * u * k).round(), (2.6 * u * k).round());
    let pad = (4.5 * u).round();
    let widest = ([92.0, 150.0, 190.0][columns - 1] * u).min(w * 0.88);

    let title = title.trim();
    let tagline = options.intro_tagline.trim();
    let letters = |text: &str| text.chars().count().max(1) as f64;
    let title_size =
        (5.4 * u).min((widest - 2.0 * pad) / (letters(title) * 0.58)).max(3.2 * u).round();
    // As wide as what is on it needs, from a little card up to `widest`.
    let row_w = cast
        .iter()
        .map(|v| {
            let name = letters(&v.names.join(" & ")) * 0.6 * name_size;
            let role = letters(&format!("as {}", v.character)) * LETTER * as_size;
            avatar + 3.0 * u * k + name.max(role)
        })
        .fold(0.0, f64::max);
    let content = (letters(title) * 0.58 * title_size)
        .max(if tagline.is_empty() { 0.0 } else { letters(tagline) * LETTER * 2.7 * u })
        .max(columns as f64 * row_w + (columns - 1) as f64 * 3.0 * u);
    let card_w = (content + 2.0 * pad).clamp((56.0 * u).min(widest), widest).round();
    let inner = card_w - 2.0 * pad;
    let title_h = rows(title, title_size, inner) * title_size * 1.15;
    let tag_size = (2.7 * u).round();
    let tag_h = if tagline.is_empty() { 0.0 } else { 0.6 * u + rows(tagline, tag_size, inner) * tag_size * 1.2 };
    let rule_gap = 3.0 * u;
    let cast_h = if n == 0 { 0.0 } else { 2.0 * rule_gap + per_column as f64 * pitch - 2.2 * u * k };
    let card_h = (pad * 2.0 + title_h + tag_h + cast_h).round();
    // "Made with OpenDubOnline", the link and a QR code for it under the
    // card, if wanted.
    let credit_size = (2.4 * u).round();
    let link_size = (2.0 * u).round();
    let module = (9.0 * u / 33.0).round().max(2.0);
    let (qr_back, qr_dark, qr_size) = qr(module);
    let credit_h = if options.intro_site_credit { 2.6 * u + qr_size } else { 0.0 };
    let (x0, y0) = (((w - card_w) / 2.0).round(), ((h - card_h - credit_h) / 2.0).round());
    let rise = (2.6 * u).round();

    // When each piece comes in.
    let stagger = if n == 0 { 0.0 } else { (1.4 / n as f64).min(0.16) };
    let first_row = 0.75;
    let last = if n == 0 { 0.5 } else { first_row + (n - 1) as f64 * stagger } + 0.6;
    let crossfade = match options.intro_transition {
        IntroTransition::Crossfade => {
            if options.intro_crossfade > 0.0 { options.intro_crossfade.clamp(0.5, 3.0) } else { 1.0 }
        }
        IntroTransition::Separate => 0.0,
    };
    let wanted = if options.intro_seconds > 0.0 { options.intro_seconds.clamp(3.0, 12.0) } else { 5.0 };
    // Room to read it all before it goes: past the fade to black, or the dissolve.
    let length = wanted.max(last + if crossfade > 0.0 { 0.8 + crossfade } else { 1.6 });

    let style = format!(
        "Style: Card,Inter,{:.0},&H00{t},&H00{t},&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,7,{m:.0},{m:.0},0,1",
        name_size,
        t = site::TEXT,
        m = x0 + pad
    );
    let mut out = header(w, h, &[style]);
    if options.intro_background == IntroBackground::Plain {
        // The soft glow at the top of the site's pages.
        let (gw, gh) = (w * 1.3, h * 0.55);
        let _ = writeln!(
            out,
            "Dialogue: 0,{},{},Card,,0,0,0,,{{\\an7\\pos({:.0},{:.0})\\p1\\bord0\\shad0\\blur{:.0}\\1c&H{}&\\1a&HE0&}}{}{{\\p0}}",
            ass_time(0.0),
            ass_time(length),
            (w - gw) / 2.0,
            -gh * 0.55,
            8.0 * u,
            site::ACCENT,
            rounded(gw, gh, gh / 2.0)
        );
    }

    // Each piece: from `at` to the end, rising into place as it fades in.
    let mut put = |at: f64, x: f64, y: f64, look: &str, body: &str| {
        let align = if look.starts_with("\\an") { "" } else { "\\an7" };
        let text = format!(
            "{{{align}{look}\\move({x:.0},{:.0},{x:.0},{y:.0},0,600)\\fad(450,0)}}{body}",
            y + rise
        );
        event(&mut out, "Card", at, length, &text);
    };

    // The panel, with a soft shadow under it.
    let panel = rounded(card_w, card_h, (1.3 * u).round());
    put(
        0.15,
        x0,
        y0 + 1.2 * u,
        &format!("\\p1\\bord0\\shad0\\blur{:.0}\\1c&H000000&\\1a&H70&", 2.5 * u),
        &format!("{panel}{{\\p0}}"),
    );
    put(
        0.15,
        x0,
        y0,
        &format!("\\p1\\shad0\\bord{:.1}\\1c&H{}&\\3c&H{}&", (0.12 * u).max(1.0), site::PANEL, site::LINE),
        &format!("{panel}{{\\p0}}"),
    );

    let x = x0 + pad;
    let mut y = y0 + pad;
    put(0.35, x, y, &format!("\\b1\\fs{title_size:.0}\\q0"), &escape(title));
    y += title_h;
    if !tagline.is_empty() {
        put(0.45, x, y + 0.6 * u, &format!("\\b0\\fs{tag_size:.0}\\1c&H{}&\\q0", site::MUTED), &escape(tagline));
        y += tag_h;
    }

    let mut photos = Vec::new();
    if n > 0 {
        y += rule_gap;
        let rule = rounded(inner, (0.12 * u).max(1.0), 0.0);
        put(0.55, x, y, &format!("\\p1\\bord0\\shad0\\1c&H{}&", site::LINE), &format!("{rule}{{\\p0}}"));
        y += rule_gap;
        let column_w = inner / columns as f64;
        for (i, voice) in cast.iter().enumerate() {
            let at = first_row + i as f64 * stagger;
            let (column, row) = (i / per_column, i % per_column);
            let (ax, ay) = ((x + column as f64 * column_w).round(), (y + row as f64 * pitch).round());
            let color = bgr(&voice.color);
            let ring = (avatar * 0.06).max(2.0).round();
            let circle = |d: f64| format!("{}{{\\p0}}", rounded(d, d, d / 2.0));
            // The ring, or the whole avatar when there is no picture.
            put(
                at,
                ax - ring,
                ay - ring,
                &format!("\\p1\\bord0\\shad0\\1c&H{color}&"),
                &circle(avatar + 2.0 * ring),
            );
            match &voice.still {
                Some(file) => photos.push(Photo { file: file.clone(), x: ax, y: ay, size: avatar, rise, at }),
                None => {
                    let letter = voice.character.trim().chars().next().map_or("?".into(), |c| c.to_uppercase().to_string());
                    let size = (avatar * 0.45).round();
                    put(
                        at,
                        ax + avatar / 2.0,
                        ay + (avatar - size * LINE) / 2.0,
                        &format!("\\an8\\b1\\fs{size:.0}\\1c&H{}&", site::INK),
                        &escape(&letter),
                    );
                }
            }
            // "PLAYER" over "as CHARACTER", shrunk to fit the column.
            let tx = ax + avatar + 2.0 * u * k;
            let room = column_w - avatar - 3.5 * u * k;
            let names = voice.names.join(" & ");
            let fit = |size: f64, text: &str| size.min(room / (text.chars().count().max(1) as f64 * LETTER)).round();
            let (ns, cs) = (fit(name_size, &names), fit(as_size, &format!("as {}", voice.character)));
            let top = ay + (avatar - ns * 1.12 - cs) / 2.0;
            put(at, tx, top, &format!("\\b1\\fs{ns:.0}\\q2"), &escape(&names));
            put(
                at,
                tx,
                top + ns * 1.12,
                &format!("\\b0\\fs{cs:.0}\\q2\\1c&H{}&", site::MUTED),
                &format!("as {{\\b1\\1c&H{color}&}}{}", escape(&voice.character)),
            );
        }
    }
    if options.intro_site_credit {
        let made = measure::width("Made with ", credit_size, false)
            + measure::width("OpenDubOnline", credit_size, true);
        let link = measure::width(REPO_TEXT, link_size, false);
        let space = (1.8 * u).round();
        let gx = ((w - (qr_size + space + made.max(link))) / 2.0).round();
        let gy = (y0 + card_h + 2.6 * u).round();
        let at = (last - 0.3).max(0.6);
        put(at, gx, gy, &format!("\\p1\\bord0\\shad0\\1c&H{}&", site::TEXT), &format!("{qr_back}{{\\p0}}"));
        put(at, gx, gy, &format!("\\p1\\bord0\\shad0\\1c&H{}&", site::INK), &format!("{qr_dark}{{\\p0}}"));
        let tx = gx + qr_size + space;
        let ty = (gy + (qr_size - credit_size * LINE - 0.5 * u - link_size * LINE) / 2.0).round();
        put(
            at,
            tx,
            ty,
            &format!("\\fs{credit_size:.0}\\q2\\b0\\1c&H{}&", site::MUTED),
            &format!("Made with {{\\b1\\1c&H{}&}}OpenDub{{\\1c&H{}&}}Online", site::TEXT, site::ACCENT),
        );
        put(
            at,
            tx,
            ty + credit_size * LINE + 0.5 * u,
            &format!("\\fs{link_size:.0}\\q2\\b0\\1c&H{}&", site::MUTED),
            REPO_TEXT,
        );
    }
    Card { ass: out, length, crossfade, photos, settled: (last + 0.3).min(length - 0.05) }
}

// The end credits.

/// One row of the credits.
enum Row {
    /// Centred text: its size, its look (ASS commands) and the words.
    Centre(f64, String, String),
    /// A character on the left of the middle and who voiced it on the right.
    Pair(f64, String, String, bool),
    /// The QR code for the project's page: the module size.
    Code(f64),
    /// Empty space.
    Gap(f64),
}

/// `text` broken into lines that fit `width` at `size`: a guess at letter
/// widths, so libass is told not to break lines itself.
fn wrap(text: &str, size: f64, width: f64) -> Vec<String> {
    let most = ((width / (size * LETTER)).floor() as usize).max(8);
    let mut lines = Vec::new();
    for paragraph in text.trim().lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > most {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        lines.push(line);
    }
    lines
}

/// End credits as films have them: white on black, rolling up. The person's
/// text, the title, then the cast in two columns (character, then who voiced
/// it), then the rest of their text. Returns the file and how long it lasts.
pub fn credits_ass(title: &str, voices: &[Voice], options: &ExportOptions, w: f64, h: f64) -> (String, f64) {
    let u = h.min(w * 0.5625) / 100.0;
    let own = (3.4 * u).round();
    let big = (5.4 * u).round();
    let heading = (3.0 * u).round();
    let body = (3.4 * u).round();
    let small = (2.7 * u).round();
    let width = w * 0.8;
    let white = "\\b0\\1c&HFFFFFF&".to_string();
    let grey = "\\b0\\1c&HC8C8C8&".to_string();

    let mut rows: Vec<Row> = Vec::new();
    let text = |rows: &mut Vec<Row>, text: &str| {
        for line in wrap(text, own, width) {
            rows.push(if line.is_empty() { Row::Gap(own * LINE) } else { Row::Centre(own, white.clone(), escape(&line)) });
        }
    };
    if !options.credits_above.trim().is_empty() {
        text(&mut rows, &options.credits_above);
        rows.push(Row::Gap(9.0 * u));
    }
    for line in wrap(title, big, width) {
        rows.push(Row::Centre(big, "\\b1\\1c&HFFFFFF&".into(), escape(&line)));
    }
    rows.push(Row::Gap(9.0 * u));
    rows.push(Row::Centre(heading, "\\b1\\fsp4\\1c&HFFFFFF&".into(), "CAST".into()));
    rows.push(Row::Gap(3.5 * u));
    let half = w / 2.0 - 2.0 * u - w * 0.06;
    for voice in voices {
        let names: Vec<(String, bool)> = if voice.names.is_empty() {
            vec![("Original voice".into(), false)]
        } else {
            voice.names.iter().map(|n| (n.clone(), true)).collect()
        };
        for (i, (name, played)) in names.into_iter().enumerate() {
            let character = if i == 0 { voice.character.clone() } else { String::new() };
            let longest = character.chars().count().max(name.chars().count()).max(1) as f64;
            let size = body.min((half / (longest * LETTER)).floor()).max(small);
            rows.push(Row::Pair(size, escape(&character), escape(&name), played));
        }
    }
    if options.credits_site_credit {
        rows.push(Row::Gap(9.0 * u));
        rows.push(Row::Centre(small, grey.clone(), "Dubbed with OpenDubOnline".into()));
        rows.push(Row::Gap(2.0 * u));
        rows.push(Row::Code((11.0 * u / 33.0).round().max(2.0)));
        rows.push(Row::Gap(1.5 * u));
        rows.push(Row::Centre(small, grey.clone(), REPO_TEXT.into()));
    }
    if !options.credits_below.trim().is_empty() {
        rows.push(Row::Gap(9.0 * u));
        text(&mut rows, &options.credits_below);
    }

    // Lay the rows out from the top, then roll the lot from below the screen
    // to above it at one speed.
    let mut placed: Vec<(f64, &Row)> = Vec::new();
    let mut tall = 0.0;
    for row in &rows {
        placed.push((tall, row));
        tall += match row {
            Row::Centre(size, ..) => size * 1.3,
            Row::Pair(size, ..) => size * 1.5,
            Row::Code(module) => qr(*module).2,
            Row::Gap(space) => *space,
        };
    }
    let speed = if options.credits_speed > 0.0 { options.credits_speed.clamp(0.25, 4.0) } else { 1.0 };
    let travel = h + tall + u;
    let roll = travel / (h * 0.1 * speed);
    let length = roll + 0.5;
    let ms = (roll * 1000.0).round() as u64;
    let style = format!(
        "Style: Credits,Inter,{body:.0},&H00FFFFFF,&H00FFFFFF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,0,0,8,0,0,0,1"
    );
    let mut out = header(w, h, &[style]);
    let middle = (w / 2.0).round();
    let gap = (2.0 * u).round();
    let mut put = |align: u8, x: f64, top: f64, size: f64, look: &str, words: &str| {
        let (from, to) = (h + top, h + top - travel);
        let text = format!(
            "{{\\an{align}\\q2\\fs{size:.0}{look}\\move({x:.0},{from:.0},{x:.0},{to:.0},0,{ms})}}{words}"
        );
        event(&mut out, "Credits", 0.0, length, &text);
    };
    for (top, row) in placed {
        match row {
            Row::Centre(size, look, words) => put(8, middle, top, *size, look, words),
            Row::Pair(size, character, name, played) => {
                if !character.is_empty() {
                    put(9, middle - gap, top, *size, &grey, character);
                }
                let look = if *played { "\\b1\\1c&HFFFFFF&" } else { "\\b0\\1c&HC8C8C8&" };
                put(7, middle + gap, top, *size, look, name);
            }
            Row::Code(module) => {
                let (back, dark, size) = qr(*module);
                let x = (middle - size / 2.0).round();
                put(7, x, top, size, "\\p1\\1c&HFFFFFF&", &format!("{back}{{\\p0}}"));
                put(7, x, top, size, "\\p1\\1c&H000000&", &format!("{dark}{{\\p0}}"));
            }
            Row::Gap(_) => {}
        }
    }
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

    fn caption_lines(lines: &[(f64, f64)]) -> Vec<(f64, f64, f64)> {
        let manifest = Manifest {
            characters: vec![Character { id: "a".into(), name: "Al".into(), color: "#ff0000".into(), ..Default::default() }],
            lines: lines
                .iter()
                .enumerate()
                .map(|(i, (a, b))| Line { id: i.to_string(), character: "a".into(), start: *a, end: *b, text: "Words".into() })
                .collect(),
            ..Default::default()
        };
        let ass = subtitles_ass(&manifest, &Players::new(), &CaptionOptions::default(), 20.0, 1280.0, 720.0);
        // Each text event: when it starts and ends, and where it settles.
        ass.lines()
            .filter(|l| l.starts_with("Dialogue") && !l.contains("\\p1"))
            .map(|l| {
                let parts: Vec<&str> = l.splitn(10, ',').collect();
                let time = |s: &str| {
                    let v: Vec<f64> = s.split(':').map(|p| p.parse().unwrap()).collect();
                    v[0] * 3600.0 + v[1] * 60.0 + v[2]
                };
                let at = l.split("\\move(").nth(1).unwrap();
                let args: Vec<f64> = at.split(')').next().unwrap().split(',').map(|v| v.parse().unwrap()).collect();
                // Coming in, it settles at the end of its move; going, it starts there.
                let settled = if args.len() == 6 { args[3] } else { args[1] };
                (time(parts[1]), time(parts[2]), settled)
            })
            .collect()
    }

    #[test]
    fn lines_said_together_stack() {
        let shown = caption_lines(&[(1.0, 3.0), (2.0, 4.0)]);
        // Each: in, then out; the second line sits above the first.
        assert_eq!(shown.len(), 4);
        assert!(shown[2].2 < shown[0].2 - 30.0, "{shown:?}");
    }

    #[test]
    fn a_following_line_takes_the_place() {
        // The second starts just as the first ends: same place, no stacking,
        // and the first is gone by the time the second comes in.
        let shown = caption_lines(&[(1.0, 3.0), (3.05, 5.0)]);
        let first_gone = shown.iter().filter(|s| s.0 < 2.9).map(|s| s.1).fold(0.0, f64::max);
        let second = shown.iter().find(|s| s.0 > 2.9).unwrap();
        assert_eq!(second.2, shown[0].2, "{shown:?}");
        assert!(first_gone <= second.0 + 0.001, "{shown:?}");
    }

    #[test]
    fn captions_have_one_box() {
        let manifest = Manifest {
            characters: vec![Character { id: "a".into(), name: "Al".into(), color: "#ff0000".into(), ..Default::default() }],
            lines: vec![Line { id: "1".into(), character: "a".into(), start: 1.0, end: 3.0, text: "Hi there".into() }],
            ..Default::default()
        };
        let ass = subtitles_ass(&manifest, &Players::new(), &CaptionOptions::default(), 20.0, 1280.0, 720.0);
        // No box drawn around each run of text: one drawn box, one coloured bar.
        assert!(ass.contains(",1,0,0,7,") && !ass.contains(",3,"));
        assert!(ass.contains("\\b1\\1c&H0000FF&}Al:"));
        let names = CaptionOptions { names: CaptionNames::Both, ..Default::default() };
        let players = Players::from([("1".to_string(), "Sam".to_string())]);
        assert!(subtitles_ass(&manifest, &players, &names, 20.0, 1280.0, 720.0).contains("Al (Sam):"));
    }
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
        intro_transition: if crossfade { IntroTransition::Crossfade } else { IntroTransition::Separate },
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
