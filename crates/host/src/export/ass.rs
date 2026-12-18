//! Writing ASS subtitle files, the format libass draws: times, colours,
//! escaping, the file header, events, rounded shapes, and measuring text in
//! the bundled Inter fonts so boxes fit their words.
//!
//! Sizes: libass sizes a font by its full height (ascender to descender), not
//! its em as browsers do, so [`LINE`] is 1.0 and [`measure`] divides by that
//! height too.

use std::fmt::Write as _;

/// The bundled fonts (SIL Open Font License), written beside each export for
/// libass and read here to measure text.
pub(super) const SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.otf");
pub(super) const BOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-Bold.otf");
pub(super) const LICENSE: &[u8] = include_bytes!("../../assets/fonts/OFL.txt");

/// A line's height, in font sizes: libass sizes a font by its height from
/// top to bottom, not by its em as browsers do.
pub(super) const LINE: f64 = 1.0;
/// Inter's average letter width, in font sizes (a little generous).
pub(super) const LETTER: f64 = 0.56;

pub(super) fn ass_time(t: f64) -> String {
    let cs = (t.max(0.0) * 100.0).round() as u64;
    format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100)
}

/// A CSS colour as ASS writes it (blue, green, red), or white.
pub(super) fn bgr(css: &str) -> String {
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
pub(super) fn escape(text: &str) -> String {
    text.trim()
        .replace('\\', "/")
        .replace('{', "(")
        .replace('}', ")")
        .replace("\r\n", "\n")
        .replace('\n', "\\N")
}

/// How many rows `text` wraps to at `size` in `width` pixels: a guess.
pub(super) fn rows(text: &str, size: f64, width: f64) -> f64 {
    let letters = text.chars().count().max(1) as f64;
    (letters * LETTER * size / width.max(1.0)).ceil().max(1.0)
}

pub(super) fn header(w: f64, h: f64, styles: &[String]) -> String {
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

pub(super) fn event(out: &mut String, style: &str, start: f64, end: f64, text: &str) {
    let _ = writeln!(out, "Dialogue: 0,{},{},{style},,0,0,0,,{text}", ass_time(start), ass_time(end));
}

/// Widths of text in the bundled fonts, so boxes fit their words and lines
/// break where they should (libass is told not to break them itself).
pub(super) mod measure {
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

/// An ASS drawing of a rectangle with round corners, from (0, 0).
pub(super) fn rounded(w: f64, h: f64, r: f64) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_and_times() {
        assert_eq!(bgr("#e0569b"), "9B56E0");
        assert_eq!(bgr("#abc"), "CCBBAA");
        assert_eq!(bgr("red"), "FFFFFF");
        assert_eq!(ass_time(3723.456), "1:02:03.46");
        assert_eq!(escape("a {b}\\c\nd"), "a (b)/c\\Nd");
    }
}
