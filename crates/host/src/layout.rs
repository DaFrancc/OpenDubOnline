//! How the host's files are laid out, so a person can find and change them:
//!
//! ```text
//! (data folder)/
//!   README.txt                      what is where
//!   clips/
//!     the-knock-at-the-door/        a clip, named after its title
//!       manifest.json               title, characters and lines (text)
//!       video.mp4  poster.jpg  ...  the clip's picture and sound
//!       stills/                     pictures of the characters
//!       dubs/
//!         dub-1/                    a dub, named after its name
//!           dub.json                its name
//!           mix.m4a                 everyone's takes mixed with the clip
//!           takes/
//!             03 Alice - Did you hear that [k3j9x2tq7m].flac
//!             03 Alice - Did you hear that [k3j9x2tq7m].json
//!   models/                         downloaded speech and voice models
//!   uploads/                        files on their way in (emptied at start)
//! ```
//!
//! Folder and file names follow the names in the app each time the host
//! program starts. A take's file name ends with its line's id in brackets:
//! that is how the program finds it; the rest is for people.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::protocol::{Line, Manifest};

/// The data folder's main folders, and the paths of things in them.
pub struct Paths {
    pub clips: PathBuf,
    pub models: PathBuf,
    pub uploads: PathBuf,
}

impl Paths {
    pub fn new(data: &Path) -> Result<Self> {
        let paths = Self {
            clips: data.join("clips"),
            models: data.join("models"),
            uploads: data.join("uploads"),
        };
        for dir in [&paths.clips, &paths.models, &paths.uploads] {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        // Uploads left over from a run that stopped part way.
        for entry in std::fs::read_dir(&paths.uploads)?.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
        Ok(paths)
    }

    pub fn clip(&self, id: &str) -> PathBuf {
        self.clips.join(id)
    }

    /// A clip's saved dubs, a folder each.
    pub fn dubs(&self, clip: &str) -> PathBuf {
        self.clip(clip).join("dubs")
    }

    pub fn dub(&self, clip: &str, dub: &str) -> PathBuf {
        self.dubs(clip).join(dub)
    }

    pub fn takes(&self, clip: &str, dub: &str) -> PathBuf {
        self.dub(clip, dub).join("takes")
    }
}

/// A name for a folder: lower case letters, digits and dashes.
pub fn slug(text: &str, fallback: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 36 {
            break;
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() { fallback.to_string() } else { out }
}

/// `slug` itself, or with -2, -3... added, whichever `taken` says is free.
pub fn unique(slug: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(slug) {
        return slug.to_string();
    }
    (2..).map(|n| format!("{slug}-{n}")).find(|s| !taken(s)).expect("a free name")
}

/// The line a take's file belongs to: "03 Alice - Hi [k3j9x2].flac" and the
/// older "k3j9x2.flac" both belong to line k3j9x2.
pub fn take_line(file: &Path) -> Option<String> {
    let stem = file.file_stem()?.to_string_lossy();
    let id = match (stem.rfind('['), stem.ends_with(']')) {
        (Some(open), true) => &stem[open + 1..stem.len() - 1],
        _ => &stem,
    };
    (!id.is_empty()).then(|| id.to_string())
}

/// The name a take's files get, without the extension: its place among the
/// clip's lines, who says it and its first words, then the line's id.
pub fn take_stem(manifest: &Manifest, line: &Line) -> String {
    let mut order: Vec<&Line> = manifest.lines.iter().collect();
    order.sort_by(|a, b| a.start.total_cmp(&b.start));
    let place = order.iter().position(|l| l.id == line.id).map_or(0, |p| p + 1);
    let character = manifest.characters.iter().find(|c| c.id == line.character).map_or("", |c| c.name.as_str());
    let mut words = String::new();
    for word in line.text.split_whitespace() {
        if words.chars().count() + word.chars().count() > 32 {
            break;
        }
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(word);
    }
    let label = format!("{place:02} {} - {}", safe(character), safe(&words));
    let label = label.trim_end_matches([' ', '-', '.']);
    format!("{label} [{}]", line.id)
}

/// Text that every computer allows in a file name.
fn safe(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric() || " -_',!&()".contains(*c))
        .collect::<String>()
        .trim()
        .to_string()
}

/// All of a line's take files in `dir`: its sound and its notes.
pub fn take_files(dir: &Path, line: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "flac" || e == "wav" || e == "json")
                && take_line(p).as_deref() == Some(line)
        })
        .collect()
}

/// A line's take sound in `dir`, if it has one.
pub fn take_sound(dir: &Path, line: &str) -> Option<PathBuf> {
    let files = take_files(dir, line);
    let of = |ext: &str| files.iter().find(|p| p.extension().is_some_and(|e| e == ext)).cloned();
    of("flac").or_else(|| of("wav"))
}

const README: &str = "OpenDubOnline keeps everything here. You can look around and change things,
best while the host program is not running.

clips/
  One folder for each clip, named after its title.
  manifest.json   The clip's title, characters and lines, as text. Times are
                  in seconds from the start of the clip.
  video.mp4       The picture (with the original sound).
  audio.m4a       The original sound, for browsers.
  original.flac   The original sound, for the host program.
  voices.flac     The voices alone, and background.flac everything else, once
  background.flac they have been separated (with .m4a copies for browsers).
  poster.jpg      A picture for the clip list.
  stills/         Pictures of the characters.
  dubs/           One folder for each saved dub, named after it:
    dub.json      The dub's name.
    mix.m4a       Everyone's takes mixed with the clip.
    dub.mp4,      The last videos downloaded. Removed at the next start:
    export-*.mp4  they are made again when needed.
    takes/        One recording per line. The number is the line's place in
                  the clip; the part in [brackets] is how the program finds
                  the line, so keep it. The .json beside each recording says
                  who recorded it and where it starts. To use a recording
                  of your own, save it over the .flac (a .wav works too),
                  starting at the same moment and no longer.
models/           Downloaded speech and voice models.
uploads/          Files on their way in. Emptied at each start.

Folder and file names follow the names in the app each time the host program
starts. Sound is kept as FLAC: lossless, half the size of WAV.
";

/// Puts older layouts right and names folders and files after what they
/// hold. Blocks; for the start, before anything is loaded.
pub fn tidy(data: &Path) {
    let clips = data.join("clips");
    let _ = std::fs::write(data.join("README.txt"), README);

    // Dubs used to be kept apart, in session/CLIP/.
    let session = data.join("session");
    if session.is_dir() {
        for entry in std::fs::read_dir(&session).into_iter().flatten().flatten() {
            let (from, clip) = (entry.path(), clips.join(entry.file_name()));
            if !clip.is_dir() {
                continue;
            }
            for name in ["dubs", "takes"] {
                let (old, new) = (from.join(name), clip.join(name));
                if old.is_dir() && !new.exists() {
                    let _ = std::fs::rename(&old, &new);
                } else if old.is_dir() {
                    for dub in std::fs::read_dir(&old).into_iter().flatten().flatten() {
                        let _ = std::fs::rename(dub.path(), new.join(dub.file_name()));
                    }
                }
            }
            for file in ["mix.m4a", "dub.mp4"] {
                let _ = std::fs::rename(from.join(file), clip.join(file));
            }
            let _ = std::fs::remove_dir(&from);
        }
        let _ = std::fs::remove_dir(&session);
    }

    // Clip folders after their titles.
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&clips).into_iter().flatten().flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let Ok(manifest) = crate::library::read_manifest(&dir) else { continue };
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let wanted = slug(&manifest.title, "clip");
        let dir = if matches(&name, &wanted) {
            dir
        } else {
            let new = unique(&wanted, |s| clips.join(s).exists());
            match std::fs::rename(&dir, clips.join(&new)) {
                Ok(()) => clips.join(new),
                Err(_) => dir,
            }
        };
        tidy_dubs(&dir, &manifest);
    }
}

/// Whether folder `name` already goes by `wanted` (or `wanted` with a number).
fn matches(name: &str, wanted: &str) -> bool {
    name == wanted
        || name.strip_prefix(wanted).and_then(|r| r.strip_prefix('-')).is_some_and(|n| n.parse::<u32>().is_ok())
}

fn tidy_dubs(clip: &Path, manifest: &Manifest) {
    let dubs = clip.join("dubs");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&dubs).into_iter().flatten().flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let Some(meta) = std::fs::read(dir.join("dub.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        else {
            continue;
        };
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let wanted = slug(meta["name"].as_str().unwrap_or(""), "dub");
        let dir = if matches(&name, &wanted) {
            dir
        } else {
            let new = unique(&wanted, |s| dubs.join(s).exists());
            match std::fs::rename(&dir, dubs.join(&new)) {
                Ok(()) => dubs.join(new),
                Err(_) => dir,
            }
        };
        tidy_takes(&dir.join("takes"), manifest);
    }
}

/// Take files named after their lines.
fn tidy_takes(dir: &Path, manifest: &Manifest) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(id) = take_line(&path) else { continue };
        let Some(line) = manifest.lines.iter().find(|l| l.id == id) else { continue };
        let Some(ext) = path.extension().map(|e| e.to_string_lossy().into_owned()) else { continue };
        let wanted = dir.join(format!("{}.{ext}", take_stem(manifest, line)));
        if wanted != path && !wanted.exists() {
            let _ = std::fs::rename(&path, &wanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Character;

    #[test]
    fn names() {
        assert_eq!(slug("The Knock at the Door!", "clip"), "the-knock-at-the-door");
        assert_eq!(slug("???", "clip"), "clip");
        assert_eq!(slug("Dub 1", "dub"), "dub-1");
        assert_eq!(unique("dub-1", |s| s == "dub-1" || s == "dub-1-2"), "dub-1-3");
        assert!(matches("dub-1-2", "dub-1") && matches("dub-1", "dub-1") && !matches("dub-12", "dub-1"));
        let manifest = Manifest {
            characters: vec![Character { id: "a".into(), name: "Omni-Man".into(), ..Default::default() }],
            lines: vec![
                Line { id: "x1".into(), character: "a".into(), start: 5.0, end: 6.0, text: "Later.".into() },
                Line { id: "k3".into(), character: "a".into(), start: 1.0, end: 2.0, text: "Listen to me, Mark: why?".into() },
            ],
            ..Default::default()
        };
        let stem = take_stem(&manifest, &manifest.lines[1]);
        assert_eq!(stem, "01 Omni-Man - Listen to me, Mark why [k3]");
        assert_eq!(take_line(Path::new(&format!("{stem}.flac"))).as_deref(), Some("k3"));
        assert_eq!(take_line(Path::new("k3.wav")).as_deref(), Some("k3"));
    }
}

#[cfg(test)]
mod tidy_tests {
    use super::*;
    use crate::protocol::Character;

    /// A library in the older layout is moved and renamed.
    #[test]
    fn tidies_an_old_library() {
        let data = std::env::temp_dir().join(format!("odub-tidy-{}", crate::game::new_id()));
        let clip = data.join("clips/k2m9x7qa3b");
        std::fs::create_dir_all(&clip).unwrap();
        let manifest = Manifest {
            title: "Omni-Man vs Mark".into(),
            characters: vec![Character { id: "a".into(), name: "Omni-Man".into(), ..Default::default() }],
            lines: vec![Line { id: "l1".into(), character: "a".into(), start: 1.0, end: 2.0, text: "Think, Mark!".into() }],
            ..Default::default()
        };
        crate::library::write_manifest(&clip, &manifest).unwrap();
        let takes = data.join("session/k2m9x7qa3b/dubs/zz81pq/takes");
        std::fs::create_dir_all(&takes).unwrap();
        std::fs::write(takes.parent().unwrap().join("dub.json"), r#"{"name":"Friday Night","created":0}"#).unwrap();
        std::fs::write(takes.join("l1.wav"), b"sound").unwrap();
        std::fs::write(takes.join("l1.json"), b"{}").unwrap();

        tidy(&data);
        let dub = data.join("clips/omni-man-vs-mark/dubs/friday-night");
        assert!(dub.join("dub.json").exists());
        assert!(dub.join("takes/01 Omni-Man - Think, Mark! [l1].wav").exists());
        assert!(dub.join("takes/01 Omni-Man - Think, Mark! [l1].json").exists());
        assert!(!data.join("session").exists() && data.join("README.txt").exists());
        // Tidy again: nothing moves.
        tidy(&data);
        assert!(dub.join("takes/01 Omni-Man - Think, Mark! [l1].wav").exists());
        let _ = std::fs::remove_dir_all(&data);
    }
}
