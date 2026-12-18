//! End credits as films have them: white on black, rolling up. The person's
//! text, the title, "CAST" with each character right of centre's left and
//! who played it on the right, then the site credit and the person's closing
//! text. Every row moves at the same speed, so the whole roll stays rigid.

use super::ass::*;
use super::site::{REPO_TEXT, qr};
use super::Voice;
use crate::protocol::ExportOptions;

/// One row of the credits.
pub(super) enum Row {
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
pub(super) fn wrap(text: &str, size: f64, width: f64) -> Vec<String> {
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
