//! The opening cast card, in the site's style: a dark rounded panel with the
//! title, an optional tagline, and a row per character ("PLAYER, as
//! CHARACTER") with its picture in a ring of its colour. Pieces ease in one
//! at a time. The pictures are laid over by ffmpeg ([`super::run`]); this
//! file draws the rest and says where the pictures go.

use std::fmt::Write as _;
use std::path::PathBuf;

use super::ass::*;
use super::site::{self, REPO_TEXT, qr};
use super::Voice;
use crate::protocol::{ExportOptions, IntroBackground, IntroTransition};

/// The opening card: its drawing, how long it lasts, the characters'
/// pictures to lay over it, and when everything on it is in place.
pub(super) struct Card {
    pub(super) ass: String,
    pub(super) length: f64,
    /// Seconds of dissolve into the clip; 0 when the card stands alone.
    pub(super) crossfade: f64,
    pub(super) photos: Vec<Photo>,
    pub(super) settled: f64,
}

/// A character's picture on the card: a circle `size` across at `x`, `y`,
/// rising `rise` pixels into place from `at` seconds.
pub(super) struct Photo {
    pub(super) file: PathBuf,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) size: f64,
    pub(super) rise: f64,
    pub(super) at: f64,
}

/// The card, made to look like the site's panels: a dark rounded panel with
/// the title, then a row per character with its picture in a ring of its
/// colour, "PLAYER" over "as CHARACTER". It eases in a piece at a time.
pub(super) fn intro(title: &str, voices: &[Voice], options: &ExportOptions, w: f64, h: f64) -> Card {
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
