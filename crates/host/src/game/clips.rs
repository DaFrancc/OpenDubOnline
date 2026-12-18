//! The clip library: importing videos and `.odub` packages, saving edits to
//! a clip's manifest, separating voices, and cutting or joining clips.
//!
//! Slow work runs as a background job: the clip shows as busy in the
//! library ([`ClipStatus`]) until [`Game::finish_job`] marks it ready or
//! failed. The pure manifest helpers at the end ([`part_manifest`],
//! [`join_manifests`]) have no state and are easy to test on their own.

use super::*;

impl Game {
    pub(super) fn save_manifest(&self, clip: &str, mut manifest: Manifest) -> Reply {
        let current = self.read(|g| g.manifests.get(clip).cloned()).ok_or("there is no such clip")?;
        // What the editor cannot change: the media.
        manifest.format = 1;
        manifest.duration = current.duration;
        manifest.has_audio = current.has_audio;
        manifest.separated = current.separated;
        library::validate(&manifest).map_err(|e| e.to_string())?;
        library::write_manifest(&self.paths.clip(clip), &manifest).map_err(|e| e.to_string())?;
        self.update(|g| {
            g.manifests.insert(clip.to_string(), manifest.clone());
            set_summary(g, clip, &manifest, None);
            if let Some(c) = g.state.clips.iter_mut().find(|c| c.id == clip) {
                c.revision += 1;
            }
            // Casting for characters that are gone.
            if g.state.clip.as_deref() == Some(clip) {
                g.state.cast.retain(|c, _| manifest.characters.iter().any(|m| &m.id == c));
            }
        });
        Ok(())
    }

    pub fn delete_clip(&self, clip: &str) -> Reply {
        self.update(|g| {
            if g.state.clip.as_deref() == Some(clip) && g.state.phase != Phase::Lobby {
                return Err("this clip is being played".to_string());
            }
            if g.state.clips.iter().any(|c| c.id == clip && matches!(c.status, ClipStatus::Working { .. })) {
                return Err("this clip is still being worked on".into());
            }
            g.manifests.remove(clip);
            g.state.clips.retain(|c| c.id != clip);
            if g.state.clip.as_deref() == Some(clip) {
                g.state.clip = None;
                g.state.dub = None;
                g.state.dubs.clear();
                g.state.cast.clear();
                g.takes.clear();
            }
            Ok(())
        })?;
        let _ = std::fs::remove_dir_all(self.paths.clip(clip));
        Ok(())
    }

    pub(super) fn set_status(&self, clip: &str, status: ClipStatus) {
        self.update(|g| {
            if let Some(c) = g.state.clips.iter_mut().find(|c| c.id == clip) {
                c.status = status;
            }
        });
    }

    pub fn manifest(&self, clip: &str) -> Option<Manifest> {
        self.read(|g| g.manifests.get(clip).cloned())
    }

    /// A free folder name for a new clip, after its title.
    pub(super) fn new_clip_id(&self, title: &str) -> String {
        let taken: Vec<String> = self.read(|g| g.state.clips.iter().map(|c| c.id.clone()).collect());
        crate::layout::unique(&crate::layout::slug(title, "clip"), |s| {
            taken.iter().any(|t| t == s) || self.paths.clip(s).exists()
        })
    }

    pub fn current_clip(&self) -> Option<(String, Manifest)> {
        self.read(|g| g.state.clip.clone().and_then(|c| g.manifests.get(&c).cloned().map(|m| (c, m))))
    }

    /// Adds a clip from an uploaded video and converts it in the background.
    pub fn import_video(self: &Arc<Self>, upload: PathBuf, file_name: &str) -> String {
        let title = Path::new(file_name).file_stem().map_or("Clip".into(), |s| s.to_string_lossy().into_owned());
        let id = self.new_clip_id(&title);
        let manifest = Manifest { format: 1, title, ..Default::default() };
        self.update(|g| {
            let status = ClipStatus::Working { task: "Converting video".into(), progress: 0.0 };
            g.state.clips.push(summary(&id, &manifest, status, 0));
        });
        let game = self.clone();
        let clip = id.clone();
        tokio::spawn(async move {
            let result = game.convert(&clip, &upload, manifest).await;
            let _ = std::fs::remove_file(&upload);
            game.finish_job(&clip, result);
        });
        id
    }

    pub(super) async fn convert(&self, clip: &str, upload: &Path, mut manifest: Manifest) -> Result<()> {
        let dir = self.paths.clip(clip);
        std::fs::create_dir_all(&dir)?;
        let result = async {
            let probe = media::probe(upload).await?;
            if !probe.has_video {
                bail!("this file has no video in it");
            }
            let mut last = 0.0;
            media::convert(upload, &dir, &probe, |p| {
                if p - last >= 0.01 {
                    last = p;
                    self.set_status(clip, ClipStatus::Working { task: "Converting video".into(), progress: p });
                }
            })
            .await?;
            manifest.duration = media::probe(&dir.join("video.mp4")).await.map_or(probe.duration, |p| p.duration);
            manifest.has_audio = probe.has_audio;
            library::write_manifest(&dir, &manifest)?;
            self.update(|g| {
                g.manifests.insert(clip.to_string(), manifest.clone());
                set_summary(g, clip, &manifest, Some(ClipStatus::Ready));
            });
            Ok(())
        }
        .await;
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        result
    }

    /// Adds a clip from an uploaded .odub package.
    pub fn import_package(self: &Arc<Self>, upload: PathBuf) -> String {
        let id = self.new_clip_id("package");
        let placeholder = Manifest { format: 1, title: "Opening package".into(), ..Default::default() };
        self.update(|g| {
            let status = ClipStatus::Working { task: "Opening package".into(), progress: 0.0 };
            g.state.clips.push(summary(&id, &placeholder, status, 0));
        });
        let game = self.clone();
        let clip = id.clone();
        tokio::spawn(async move {
            let dir = game.paths.clip(&clip);
            let result = library::unpack(&upload, &dir).await;
            let _ = std::fs::remove_file(&upload);
            let result = result.map(|manifest| {
                game.update(|g| {
                    g.manifests.insert(clip.clone(), manifest.clone());
                    set_summary(g, &clip, &manifest, Some(ClipStatus::Ready));
                });
            });
            if result.is_err() {
                let _ = std::fs::remove_dir_all(&dir);
            }
            game.finish_job(&clip, result);
        });
        id
    }

    /// Marks a clip ready, or failed with the job's error.
    pub(super) fn finish_job(&self, clip: &str, result: Result<()>) {
        match result {
            Ok(()) => self.set_status(clip, ClipStatus::Ready),
            Err(e) => {
                tracing::warn!("clip {clip}: {e:#}");
                self.set_status(clip, ClipStatus::Failed { message: format!("{e:#}") });
            }
        }
    }

    pub(super) fn start_separation(self: &Arc<Self>, clip: String) -> Reply {
        let manifest = self.manifest(&clip).ok_or("there is no such clip")?;
        if !manifest.has_audio {
            return Err("this clip has no sound to separate".into());
        }
        let busy = self.read(|g| {
            g.state.clips.iter().any(|c| c.id == clip && matches!(c.status, ClipStatus::Working { .. }))
                || (g.state.clip.as_deref() == Some(clip.as_str()) && g.state.phase != Phase::Lobby)
        });
        if busy {
            return Err("this clip is busy".into());
        }
        self.set_status(&clip, ClipStatus::Working { task: "Waiting to separate voices".into(), progress: 0.0 });
        let game = self.clone();
        tokio::spawn(async move {
            let _turn = game.heavy.lock().await;
            let result = game.separate(&clip).await;
            game.finish_job(&clip, result);
        });
        Ok(())
    }

    pub(super) async fn separate(self: &Arc<Self>, clip: &str) -> Result<()> {
        let dir = self.paths.clip(clip);
        let model = self.paths.models.join(crate::separate::MODEL_FILE);
        let game = self.clone();
        let id = clip.to_string();
        let model_path = model.clone();
        tokio::task::spawn_blocking(move || {
            library::ensure_model(&model_path, |p| {
                game.set_status(&id, ClipStatus::Working { task: "Downloading the voice model".into(), progress: p });
            })
        })
        .await??;

        let game = self.clone();
        let id = clip.to_string();
        let input = crate::sound::find(&dir, "original");
        let (voices, background) = (dir.join("voices.flac"), dir.join("background.flac"));
        let (v, b) = (voices.clone(), background.clone());
        tokio::task::spawn_blocking(move || -> Result<()> {
            game.set_status(&id, ClipStatus::Working { task: "Separating voices".into(), progress: 0.0 });
            let mix = crate::separate::read_stereo(&input)?;
            let mut separator = crate::separate::Separator::load(&model)?;
            let (voices, rest) = separator.separate(&mix, |p| {
                game.set_status(&id, ClipStatus::Working { task: "Separating voices".into(), progress: p * 0.95 });
            })?;
            // Written as WAV, then squeezed into FLAC.
            for (path, sound) in [(&v, &voices), (&b, &rest)] {
                let wav = path.with_extension("part.wav");
                crate::separate::write_stereo(&wav, sound)?;
                let made = crate::sound::compress(&wav, path);
                let _ = std::fs::remove_file(&wav);
                made?;
                let _ = std::fs::remove_file(path.with_extension("wav"));
            }
            Ok(())
        })
        .await??;
        media::encode_m4a(&voices, &dir.join("voices.m4a")).await?;
        media::encode_m4a(&background, &dir.join("background.m4a")).await?;

        let mut manifest = self.manifest(clip).ok_or_else(|| anyhow!("the clip was deleted"))?;
        manifest.separated = true;
        library::write_manifest(&dir, &manifest)?;
        self.update(|g| {
            g.manifests.insert(clip.to_string(), manifest.clone());
            set_summary(g, clip, &manifest, None);
            if let Some(c) = g.state.clips.iter_mut().find(|c| c.id == clip) {
                c.revision += 1;
            }
            if g.reference.as_ref().is_some_and(|(c, _, _)| c == clip) {
                g.reference = None;
            }
        });
        Ok(())
    }

    /// Makes a new clip from each part of a clip, with its lines, cuts and
    /// characters. Returns the new clips' ids; the work goes on in the
    /// background.
    pub fn cut_clip(self: &Arc<Self>, clip: &str, request: CutRequest) -> Result<Vec<String>> {
        let current = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if self.busy(clip) {
            bail!("this clip is busy");
        }
        let mut manifest = request.manifest;
        manifest.duration = current.duration;
        manifest.has_audio = current.has_audio;
        manifest.separated = current.separated;
        library::validate(&manifest)?;
        if request.parts.is_empty() || request.parts.len() > 20 {
            bail!("choose 1 to 20 parts");
        }
        let mut parts: Vec<(String, f64, f64, Manifest)> = Vec::new();
        for part in request.parts {
            let (start, end) = (part.start.max(0.0), part.end.min(current.duration));
            if !(start.is_finite() && end.is_finite() && end - start >= 0.5) {
                bail!("each part must be at least half a second long");
            }
            let mut m = part_manifest(&manifest, start, end);
            m.title = part.title.trim().chars().take(100).collect();
            if m.title.is_empty() {
                m.title = manifest.title.clone();
            }
            let id = self.new_clip_id(&m.title);
            let id = crate::layout::unique(&id, |s| parts.iter().any(|(p, ..)| p == s));
            parts.push((id, start, end, m));
        }
        let ids: Vec<String> = parts.iter().map(|(id, ..)| id.clone()).collect();
        self.update(|g| {
            for (id, _, _, m) in &parts {
                let status = ClipStatus::Working { task: "Waiting to cut".into(), progress: 0.0 };
                g.state.clips.push(summary(id, m, status, 0));
            }
        });
        let (game, source) = (self.clone(), clip.to_string());
        tokio::spawn(async move {
            let mut all_done = true;
            for (id, start, end, m) in parts {
                let result = game.cut_part(&source, &id, start, end, m).await;
                all_done &= result.is_ok();
                if result.is_err() {
                    let _ = std::fs::remove_dir_all(game.paths.clip(&id));
                }
                game.finish_job(&id, result);
            }
            if request.replace
                && all_done
                && let Err(e) = game.delete_clip(&source)
            {
                tracing::warn!("could not remove {source} after cutting it: {e}");
            }
        });
        Ok(ids)
    }

    pub(super) async fn cut_part(&self, source: &str, id: &str, start: f64, end: f64, mut m: Manifest) -> Result<()> {
        let (from, to) = (self.paths.clip(source), self.paths.clip(id));
        std::fs::create_dir_all(&to)?;
        let mut last = 0.0;
        media::cut(&from, &to, start, end, m.has_audio, m.separated, |p| {
            if p - last >= 0.01 {
                last = p;
                self.set_status(id, ClipStatus::Working { task: "Cutting".into(), progress: p });
            }
        })
        .await?;
        if from.join("stills").is_dir() {
            std::fs::create_dir_all(to.join("stills"))?;
            for c in &m.characters {
                if let Some(still) = &c.still {
                    let _ = std::fs::copy(from.join("stills").join(still), to.join("stills").join(still));
                }
            }
        }
        if let Ok(probe) = media::probe(&to.join("video.mp4")).await {
            m.duration = probe.duration;
        }
        library::write_manifest(&to, &m)?;
        self.update(|g| {
            g.manifests.insert(id.to_string(), m.clone());
            set_summary(g, id, &m, Some(ClipStatus::Ready));
        });
        Ok(())
    }

    /// Makes a new clip of several clips played one after another, with all
    /// their lines, cuts and characters (characters of the same name become
    /// one). Returns its id; the work goes on in the background.
    pub fn join_clips(self: &Arc<Self>, request: JoinRequest) -> Result<String> {
        if request.clips.len() < 2 || request.clips.len() > 20 {
            bail!("choose 2 to 20 clips to join");
        }
        let mut sources = Vec::new();
        for clip in &request.clips {
            let m = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
            if self.busy(clip) {
                bail!("{} is busy", m.title);
            }
            sources.push((clip.clone(), m));
        }
        let mut manifest = join_manifests(&sources.iter().map(|(_, m)| m).collect::<Vec<_>>());
        let title = request.title.trim();
        manifest.title = if title.is_empty() {
            sources.iter().map(|(_, m)| m.title.as_str()).collect::<Vec<_>>().join(" + ")
        } else {
            title.to_string()
        }
        .chars()
        .take(100)
        .collect();
        let id = self.new_clip_id(&manifest.title);
        self.update(|g| {
            let status = ClipStatus::Working { task: "Waiting to join".into(), progress: 0.0 };
            g.state.clips.push(summary(&id, &manifest, status, 0));
        });
        let (game, clip) = (self.clone(), id.clone());
        tokio::spawn(async move {
            let result = game.join_job(&clip, &sources, manifest).await;
            if result.is_err() {
                let _ = std::fs::remove_dir_all(game.paths.clip(&clip));
            }
            game.finish_job(&clip, result);
        });
        Ok(id)
    }

    pub(super) async fn join_job(&self, id: &str, sources: &[(String, Manifest)], mut m: Manifest) -> Result<()> {
        let to = self.paths.clip(id);
        std::fs::create_dir_all(to.join("stills"))?;
        let parts: Vec<media::JoinPart> = sources
            .iter()
            .map(|(clip, s)| media::JoinPart {
                dir: self.paths.clip(clip),
                duration: s.duration,
                has_audio: s.has_audio,
            })
            .collect();
        let mut last = 0.0;
        media::join(&parts, &to, m.separated, |p| {
            if p - last >= 0.01 {
                last = p;
                self.set_status(id, ClipStatus::Working { task: "Joining clips".into(), progress: p });
            }
        })
        .await?;
        for part in &parts {
            if let Ok(entries) = std::fs::read_dir(part.dir.join("stills")) {
                for entry in entries.flatten() {
                    let _ = std::fs::copy(entry.path(), to.join("stills").join(entry.file_name()));
                }
            }
        }
        if let Ok(probe) = media::probe(&to.join("video.mp4")).await {
            m.duration = probe.duration;
        }
        library::write_manifest(&to, &m)?;
        self.update(|g| {
            g.manifests.insert(id.to_string(), m.clone());
            set_summary(g, id, &m, Some(ClipStatus::Ready));
        });
        Ok(())
    }
}

/// The part of a manifest from `start` to `end`, moved to start at 0. Lines
/// that cross an edge are clipped; characters with no lines left are dropped,
/// unless none has any.
pub(super) fn part_manifest(m: &Manifest, start: f64, end: f64) -> Manifest {
    let round = |t: f64| (t * 1000.0).round() / 1000.0;
    let lines: Vec<Line> = m
        .lines
        .iter()
        .filter(|l| l.end - start > 0.1 && end - l.start > 0.1)
        .map(|l| Line { start: round(l.start.max(start) - start), end: round(l.end.min(end) - start), ..l.clone() })
        .collect();
    let mut characters: Vec<Character> =
        m.characters.iter().filter(|c| lines.iter().any(|l| l.character == c.id)).cloned().collect();
    if characters.is_empty() {
        characters = m.characters.clone();
    }
    Manifest {
        duration: round(end - start),
        lines,
        characters,
        cuts: m.cuts.iter().filter(|c| **c > start + 0.05 && **c < end - 0.05).map(|c| round(c - start)).collect(),
        ..m.clone()
    }
}

/// One manifest from several clips played one after another. A cut is
/// marked where each clip starts.
pub(super) fn join_manifests(parts: &[&Manifest]) -> Manifest {
    let mut out = Manifest {
        format: 1,
        has_audio: parts.iter().any(|m| m.has_audio),
        separated: parts.iter().all(|m| m.separated && m.has_audio),
        ..Default::default()
    };
    let mut offset = 0.0;
    let mut line_ids = std::collections::HashSet::new();
    for (i, m) in parts.iter().enumerate() {
        let mut ids = HashMap::new();
        for c in &m.characters {
            let same = out.characters.iter().find(|o| o.name.trim().eq_ignore_ascii_case(c.name.trim()));
            let id = match same {
                Some(o) => o.id.clone(),
                None => {
                    let id = if out.characters.iter().any(|o| o.id == c.id) { new_id() } else { c.id.clone() };
                    out.characters.push(Character { id: id.clone(), ..c.clone() });
                    id
                }
            };
            ids.insert(c.id.clone(), id);
        }
        for l in &m.lines {
            let id = if line_ids.contains(&l.id) { new_id() } else { l.id.clone() };
            line_ids.insert(id.clone());
            out.lines.push(Line {
                id,
                character: ids.get(&l.character).cloned().unwrap_or_else(|| l.character.clone()),
                start: ms(l.start + offset),
                end: ms(l.end + offset),
                text: l.text.clone(),
            });
        }
        if i > 0 {
            out.cuts.push(ms(offset));
        }
        out.cuts.extend(m.cuts.iter().map(|c| ms(c + offset)));
        offset += m.duration;
    }
    out.duration = ms(offset);
    out
}

/// A line for a vocal sound with no words, for players to perform as they like.
pub(super) fn sound_line(start: f64, end: f64) -> TranscriptLine {
    TranscriptLine { line: None, start: ms(start), end: ms(end), text: SOUND.into() }
}

/// The text of a line that is a sound, not words.
pub const SOUND: &str = "(sound)";

pub(super) fn ms(t: f64) -> f64 {
    (t * 1000.0).round() / 1000.0
}

pub(super) fn summary(id: &str, m: &Manifest, status: ClipStatus, revision: u32) -> ClipSummary {
    ClipSummary {
        id: id.to_string(),
        title: m.title.clone(),
        duration: m.duration,
        has_audio: m.has_audio,
        separated: m.separated,
        characters: m.characters.len() as u32,
        lines: m.lines.len() as u32,
        status,
        revision,
    }
}

pub(super) fn set_summary(g: &mut Inner, clip: &str, m: &Manifest, status: Option<ClipStatus>) {
    if let Some(c) = g.state.clips.iter_mut().find(|c| c.id == clip) {
        let status = status.unwrap_or_else(|| c.status.clone());
        *c = summary(clip, m, status, c.revision.max(1));
    }
    g.state.clips.sort_by_key(|c| c.title.to_lowercase());
}
