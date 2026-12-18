//! Making the downloadable video of a dub: gathers who played what, applies
//! the person's title and name overrides, and hands the work to
//! [`crate::export`]. Videos with extras are kept by a hash of their options,
//! so asking for the same one again is instant.

use super::*;

impl Game {
    /// Makes (or reuses) the finished dub as a video, with the extras in
    /// `options`. Returns its path and a file name for it.
    pub async fn export(&self, options: &ExportOptions) -> Result<(PathBuf, String)> {
        let _turn = self.exporting.lock().await;
        let (clip, manifest) = self.current_clip().ok_or_else(|| anyhow!("no clip is chosen"))?;
        let dub = self.read(|g| g.state.dub.clone()).ok_or_else(|| anyhow!("no dub is chosen"))?;
        let session = self.paths.dub(&clip, &dub);
        let mix = session.join("mix.m4a");
        if !mix.exists() {
            bail!("there is no mix yet");
        }
        let out = session.join(export_file(options));
        let changed = modified(&mix).max(modified(&self.paths.clip(&clip).join("manifest.json")));
        if modified(&out) < changed {
            // Only the latest video with extras is kept: each is a whole copy.
            if let Ok(entries) = std::fs::read_dir(&session) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with("export-") && name.ends_with(".mp4") {
                        let _ = std::fs::remove_file(entry.path());
                    }
                }
            }
            let (named, voices, players) = self.named(&clip, &manifest, options);
            let part = out.with_extension("part.mp4");
            *self.export_progress.lock().unwrap() = Some(0.0);
            let made = crate::export::export(
                &self.paths.clip(&clip),
                &mix,
                &named,
                &voices,
                &players,
                options,
                &part,
                |p| *self.export_progress.lock().unwrap() = Some(p),
            )
            .await;
            *self.export_progress.lock().unwrap() = None;
            if let Err(e) = made {
                let _ = std::fs::remove_file(&part);
                return Err(e);
            }
            std::fs::rename(&part, &out)?;
        }
        let dub_name = read_dub_meta(&session).map_or_else(|| "dub".to_string(), |m| m.name);
        let name = if options.title.trim().is_empty() {
            format!("{} ({dub_name})", manifest.title)
        } else {
            options.title.trim().to_string()
        };
        let name: String = name
            .chars()
            .map(|c| if c.is_alphanumeric() || " -()".contains(c) { c } else { '_' })
            .collect();
        Ok((out, format!("{}.mp4", name.trim())))
    }

    /// A picture of the opening card with `options`, as a JPEG.
    pub async fn preview_intro(&self, options: &ExportOptions) -> Result<Vec<u8>> {
        let (clip, manifest) = self.current_clip().ok_or_else(|| anyhow!("no clip is chosen"))?;
        let (named, voices, _) = self.named(&clip, &manifest, options);
        let out = self.paths.uploads.join(format!("preview-{}.jpg", new_id()));
        let made = crate::export::preview_intro(&self.paths.clip(&clip), &named, &voices, options, &out).await;
        let bytes = made.and_then(|_| Ok(std::fs::read(&out)?));
        let _ = std::fs::remove_file(&out);
        bytes
    }

    /// How far the export being made has got, if one is.
    pub fn export_progress(&self) -> Option<f32> {
        *self.export_progress.lock().unwrap()
    }

    /// An export made earlier for this dub, by file name.
    pub fn exported(&self, file: &str) -> Option<PathBuf> {
        let ok = file.starts_with("export-")
            && file.ends_with(".mp4")
            && file.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
        let (clip, _) = self.current_clip()?;
        let dub = self.read(|g| g.state.dub.clone())?;
        let path = self.paths.dub(&clip, &dub).join(file);
        (ok && path.exists()).then_some(path)
    }

    /// The clip and its cast as the video should name them: the dub's
    /// players, with any names in `options` put in their place.
    pub(super) fn named(
        &self,
        clip: &str,
        manifest: &Manifest,
        options: &ExportOptions,
    ) -> (Manifest, Vec<crate::export::Voice>, crate::export::Players) {
        let mut voices = self.voices(clip, manifest);
        let mut players: crate::export::Players = self.read(|g| {
            g.takes
                .iter()
                .map(|(line, take)| {
                    let name = if take.name.is_empty() {
                        g.state.players.iter().find(|p| p.id == take.player).map_or("Someone", |p| &p.name).to_string()
                    } else {
                        take.name.clone()
                    };
                    (line.clone(), name)
                })
                .collect()
        });
        let named = crate::export::rename(manifest, &mut voices, &mut players, options);
        (named, voices, players)
    }

    /// Who voiced each character with lines in the chosen dub, most lines
    /// first; nobody for a character left with its original voice.
    pub(super) fn voices(&self, clip: &str, manifest: &Manifest) -> Vec<crate::export::Voice> {
        let stills = self.paths.clip(clip).join("stills");
        self.read(|g| {
            manifest
                .characters
                .iter()
                .filter(|c| manifest.lines.iter().any(|l| l.character == c.id))
                .map(|c| {
                    let mut counts: Vec<(String, u32)> = Vec::new();
                    for line in manifest.lines.iter().filter(|l| l.character == c.id) {
                        let Some(take) = g.takes.get(&line.id) else { continue };
                        let name = if take.name.is_empty() {
                            g.state.players.iter().find(|p| p.id == take.player).map_or("Someone", |p| &p.name).to_string()
                        } else {
                            take.name.clone()
                        };
                        match counts.iter_mut().find(|(n, _)| *n == name) {
                            Some((_, count)) => *count += 1,
                            None => counts.push((name, 1)),
                        }
                    }
                    counts.sort_by_key(|c| std::cmp::Reverse(c.1));
                    crate::export::Voice {
                        id: c.id.clone(),
                        character: c.name.clone(),
                        color: c.color.clone(),
                        names: counts.into_iter().map(|(n, _)| n).collect(),
                        still: c.still.as_ref().map(|s| stills.join(s)).filter(|p| p.is_file()),
                    }
                })
                .collect()
        })
    }
}

/// The file an export with `options` is kept in: one name for each choice of
/// extras, so the same choice is not made twice.
pub(super) fn export_file(options: &ExportOptions) -> String {
    use std::hash::{Hash, Hasher};
    if options.plain() {
        return "dub.mp4".into();
    }
    let key = serde_json::to_string(options).unwrap_or_default();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    format!("export-{:016x}.mp4", hasher.finish())
}
