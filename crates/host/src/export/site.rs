//! The site's look, for the drawn extras: its colours, and the credit
//! "Made with OpenDubOnline" with a link and a QR code to the project.

use std::fmt::Write as _;

use super::ass::rounded;

// The site's colours (web/src/app.css), as ASS writes them: blue, green, red.
pub const BACKGROUND: &str = "1B1315";
pub const PANEL: &str = "291D20";
pub const LINE: &str = "47353A";
pub const TEXT: &str = "F3E9EC";
pub const MUTED: &str = "B39EA4";
pub const ACCENT: &str = "7E5FFF";
/// The dark letters on a coloured avatar.
pub const INK: &str = "170F12";

/// Where the project lives, for the site credit.
pub(super) const REPO_URL: &str = "https://github.com/DaFrancc/OpenDubOnline";
pub(super) const REPO_TEXT: &str = "github.com/DaFrancc/OpenDubOnline";

/// A QR code for the project's page as two ASS drawings, both from (0, 0):
/// a light rounded square with a quiet margin, and the dark squares on it.
/// Modules are whole pixels so the edges stay sharp. Also returns the size.
pub(super) fn qr(module: f64) -> (String, String, f64) {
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
