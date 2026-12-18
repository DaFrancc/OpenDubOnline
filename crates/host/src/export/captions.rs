//! Subtitles drawn on the picture: one rounded box per line with a stripe
//! in the character's colour (or outlined text), the speaker's name before
//! the words, coming in and going with a rise, a fade or a cut.
//!
//! Lines said at the same time stack; a line still showing when the next
//! starts leaves at once so captions stay low on the screen ([`TOGETHER`]).

use std::fmt::Write as _;

use super::ass::*;
use super::Players;
use crate::protocol::{CaptionLook, CaptionMotion, CaptionNames, CaptionOptions, CaptionPosition, Line, Manifest};

/// Words in one look, for breaking into lines.
pub(super) struct Run<'a> {
    text: &'a str,
    bold: bool,
    /// ASS commands that start the run.
    look: String,
}

/// Breaks `runs` into lines no wider than `width` at `size`. Returns each
/// line as ASS text and how wide it is.
pub(super) fn break_lines(runs: &[Run], size: f64, width: f64) -> Vec<(String, f64)> {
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
pub(super) const TOGETHER: f64 = 0.3;

/// Each line written on the picture while it is said, as `options` asks.
/// `players` gives who recorded each line, by line id. Lines said together
/// stack; a line that follows another takes its place.
pub fn subtitles_ass(
    manifest: &Manifest,
    players: &Players,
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

pub(super) fn ms(seconds: f64) -> u32 {
    (seconds.max(0.0) * 1000.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Character;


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
