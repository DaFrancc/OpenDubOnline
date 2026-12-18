//! Dubs and takes.
//!
//! A dub is one set of takes for a clip, in its own folder
//! (`clips/<clip>/dubs/<dub>/`, see [`crate::layout`]). The selected dub's
//! takes are kept in memory ([`Inner::takes`], line id to [`TakeMeta`]) and
//! mirrored to the browsers as [`TakeInfo`]s. This file makes, picks,
//! renames and deletes dubs, and stores, scores and removes takes.

use super::*;

/// What is kept about a dub, in its folder's dub.json.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DubMeta {
    pub name: String,
    pub created: f64,
}

/// What is kept beside each take's sound file, in a .json of the same name.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TakeMeta {
    pub player: String,
    /// The player's name when they recorded it.
    #[serde(default)]
    pub name: String,
    /// Clip time of the take's first sample.
    pub start: f64,
    pub length: f64,
    pub gain: f32,
    pub score: Option<u32>,
    pub revision: u32,
    /// The character and the words, for people looking through the files.
    #[serde(default)]
    pub character: String,
    #[serde(default)]
    pub text: String,
}


impl Game {
    /// Takes from before dubs were kept apart become the clip's first dub.
    pub(super) fn migrate_takes(&self, clip: &str) {
        let old = self.paths.clip(clip).join("takes");
        if !old.is_dir() {
            return;
        }
        let dubs = self.paths.dubs(clip);
        let id = crate::layout::unique("dub-1", |s| dubs.join(s).exists());
        let dir = self.paths.dub(clip, &id);
        let created = std::fs::metadata(&old)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or_else(now_ms, |d| d.as_secs_f64() * 1000.0);
        let moved = std::fs::create_dir_all(&dir).and_then(|_| std::fs::rename(&old, dir.join("takes")));
        if let Err(e) = moved {
            tracing::warn!("could not move old takes into a dub: {e}");
            return;
        }
        let _ = std::fs::rename(self.paths.clip(clip).join("mix.m4a"), dir.join("mix.m4a"));
        let _ = write_dub_meta(&dir, &DubMeta { name: "Dub 1".into(), created });
    }

    /// The chosen clip's dubs, read from disk, into the state.
    pub(super) fn refresh_dubs(&self) {
        let Some((clip, manifest)) = self.current_clip() else {
            self.update(|g| g.state.dubs.clear());
            return;
        };
        let mut dubs = Vec::new();
        for entry in std::fs::read_dir(self.paths.dubs(&clip)).into_iter().flatten().flatten() {
            let dir = entry.path();
            let Some(id) = dir.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let Some(meta) = read_dub_meta(&dir) else { continue };
            let takes = load_takes(&dir.join("takes"));
            let voices = manifest
                .characters
                .iter()
                .filter_map(|c| {
                    let mut names: Vec<String> = Vec::new();
                    let mut lines = 0;
                    for line in manifest.lines.iter().filter(|l| l.character == c.id) {
                        if let Some(t) = takes.get(&line.id) {
                            lines += 1;
                            let name = if t.name.is_empty() { "Someone".to_string() } else { t.name.clone() };
                            if !names.contains(&name) {
                                names.push(name);
                            }
                        }
                    }
                    (lines > 0).then(|| DubVoice { character: c.id.clone(), names: names.join(", "), lines })
                })
                .collect();
            dubs.push(DubSummary {
                id,
                name: meta.name,
                created: meta.created,
                takes: takes.keys().filter(|l| manifest.lines.iter().any(|m| &&m.id == l)).count() as u32,
                mixed: dir.join("mix.m4a").exists(),
                voices,
            });
        }
        dubs.sort_by(|a, b| a.created.total_cmp(&b.created));
        self.update(|g| {
            if g.state.clip.as_deref() == Some(clip.as_str()) {
                g.state.dubs = dubs;
            }
        });
    }

    /// Leaving a dub nobody recorded anything in: it is not worth keeping.
    pub(super) fn drop_if_empty(&self) {
        let Some((clip, dub)) = self.read(|g| g.state.clip.clone().zip(g.state.dub.clone())) else { return };
        if load_takes(&self.paths.takes(&clip, &dub)).is_empty() {
            let _ = std::fs::remove_dir_all(self.paths.dub(&clip, &dub));
        }
    }

    pub(super) fn select_dub(&self, dub: Option<String>) -> Reply {
        let Some(clip) = self.read(|g| g.state.clip.clone()) else { return Err("choose a clip first".into()) };
        if self.read(|g| g.state.phase != Phase::Lobby && g.state.phase != Phase::Watching) {
            return Err("change dubs from the lobby".into());
        }
        if let Some(id) = &dub
            && read_dub_meta(&self.paths.dub(&clip, id)).is_none()
        {
            return Err("there is no such dub".into());
        }
        if self.read(|g| g.state.dub == dub) {
            return Ok(());
        }
        self.drop_if_empty();
        let takes = dub.as_ref().map(|id| load_takes(&self.paths.takes(&clip, id))).unwrap_or_default();
        self.update(|g| {
            g.state.dub = dub;
            g.takes = takes;
            g.state.phase = Phase::Lobby;
            g.state.playback.playing = false;
        });
        self.refresh_dubs();
        Ok(())
    }

    /// Makes a dub, with `from`'s takes for the characters in `keep`, and
    /// chooses it.
    pub(super) fn make_dub(&self, from: Option<&str>, keep: &[String]) -> Reply {
        let (clip, manifest) = self.current_clip().ok_or("choose a clip first")?;
        let names: Vec<String> = self.read(|g| g.state.dubs.iter().map(|d| d.name.clone()).collect());
        let name = (1..).map(|n| format!("Dub {n}")).find(|n| !names.contains(n)).expect("a free name");
        let dubs = self.paths.dubs(&clip);
        let id = crate::layout::unique(&crate::layout::slug(&name, "dub"), |s| dubs.join(s).exists());
        let dir = self.paths.dub(&clip, &id);
        let takes = dir.join("takes");
        let made = (|| -> Result<()> {
            std::fs::create_dir_all(&takes)?;
            write_dub_meta(&dir, &DubMeta { name, created: now_ms() })?;
            if let Some(from) = from {
                let source = self.paths.takes(&clip, from);
                for line in manifest.lines.iter().filter(|l| keep.contains(&l.character)) {
                    for file in crate::layout::take_files(&source, &line.id) {
                        if let Some(name) = file.file_name() {
                            std::fs::copy(&file, takes.join(name))?;
                        }
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = made {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(format!("could not make the dub: {e:#}"));
        }
        self.drop_if_empty();
        let loaded = load_takes(&takes);
        self.update(|g| {
            g.state.dub = Some(id);
            g.takes = loaded;
        });
        self.refresh_dubs();
        Ok(())
    }

    pub(super) fn new_dub(&self, from: &str, keep: &[String]) -> Reply {
        let clip = self.read(|g| g.state.clip.clone()).ok_or("choose a clip first")?;
        if self.read(|g| g.state.phase != Phase::Lobby) {
            return Err("make dubs from the lobby".into());
        }
        if read_dub_meta(&self.paths.dub(&clip, from)).is_none() {
            return Err("there is no such dub".into());
        }
        self.make_dub(Some(from), keep)
    }

    pub(super) fn rename_dub(&self, dub: &str, name: &str) -> Reply {
        let clip = self.read(|g| g.state.clip.clone()).ok_or("choose a clip first")?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            return Err("give the dub a name of up to 60 letters".into());
        }
        let dir = self.paths.dub(&clip, dub);
        let mut meta = read_dub_meta(&dir).ok_or("there is no such dub")?;
        meta.name = name.to_string();
        write_dub_meta(&dir, &meta).map_err(|e| e.to_string())?;
        self.refresh_dubs();
        Ok(())
    }

    pub(super) fn delete_dub(&self, dub: &str) -> Reply {
        let clip = self.read(|g| g.state.clip.clone()).ok_or("choose a clip first")?;
        let current = self.read(|g| g.state.dub.as_deref() == Some(dub));
        if current && self.read(|g| g.state.phase != Phase::Lobby) {
            return Err("go back to the lobby to delete this dub".into());
        }
        let dir = self.paths.dub(&clip, dub);
        if !dir.is_dir() {
            return Err("there is no such dub".into());
        }
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        if current {
            self.update(|g| {
                g.state.dub = None;
                g.takes.clear();
            });
        }
        self.refresh_dubs();
        Ok(())
    }

    pub(super) fn delete_take(&self, player: &str, host: bool, line_id: &str) -> Reply {
        let (clip, manifest) = self.current_clip().ok_or("no clip is chosen")?;
        let (dub, phase, take, caster) = self.read(|g| {
            let line = manifest.lines.iter().find(|l| l.id == line_id);
            (
                g.state.dub.clone(),
                g.state.phase,
                g.takes.get(line_id).cloned(),
                line.and_then(|l| g.state.cast.get(&l.character).cloned()),
            )
        });
        let dub = dub.ok_or("no dub is chosen")?;
        if phase != Phase::Recording {
            return Err("takes are removed while recording".into());
        }
        let take = take.ok_or("that line has no take")?;
        if !host && take.player != player && caster.as_deref() != Some(player) {
            return Err("that take is not yours".into());
        }
        for file in crate::layout::take_files(&self.paths.takes(&clip, &dub), line_id) {
            let _ = std::fs::remove_file(file);
        }
        self.update(|g| {
            g.takes.remove(line_id);
        });
        self.refresh_dubs();
        Ok(())
    }

    /// The audio takes are compared with and levelled against: the separated
    /// voices, or the original sound.
    pub(super) fn reference(&self, clip: &str) -> Result<Option<Arc<Audio>>> {
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            return Ok(None);
        }
        let revision = self.read(|g| g.state.clips.iter().find(|c| c.id == clip).map_or(0, |c| c.revision));
        if let Some(audio) = self
            .read(|g| g.reference.as_ref().filter(|(c, r, _)| c == clip && *r == revision).map(|(_, _, a)| a.clone()))
        {
            return Ok(Some(audio));
        }
        let dir = self.paths.clip(clip);
        let file = crate::sound::find(&dir, if manifest.separated { "voices" } else { "original" });
        let audio = Arc::new(Audio::read(&file)?);
        self.update(|g| g.reference = Some((clip.to_string(), revision, audio.clone())));
        Ok(Some(audio))
    }

    /// Stores a take a player uploaded. `start` is the clip time of its first
    /// sample. Returns the score.
    pub fn add_take(&self, player: &str, host: bool, line_id: &str, start: f64, wav: &[u8]) -> Result<Option<u32>> {
        let (clip, manifest) = self.current_clip().ok_or_else(|| anyhow!("no clip is chosen"))?;
        let (phase, caster, dub, name) = self.read(|g| {
            let name = g.state.players.iter().find(|p| p.id == player).map(|p| p.name.clone());
            (g.state.phase, g.state.cast.clone(), g.state.dub.clone(), name)
        });
        if phase != Phase::Recording {
            bail!("recording has not started");
        }
        let dub = dub.ok_or_else(|| anyhow!("no dub is chosen"))?;
        let line = manifest.lines.iter().find(|l| l.id == line_id).ok_or_else(|| anyhow!("there is no such line"))?;
        if !host && caster.get(&line.character).map(String::as_str) != Some(player) {
            bail!("that line is not yours");
        }
        if !start.is_finite() {
            bail!("the take has no start time");
        }

        let dir = self.paths.takes(&clip, &dub);
        std::fs::create_dir_all(&dir)?;
        let part = dir.join(format!("{line_id}.part"));
        std::fs::write(&part, wav)?;
        let audio = match Audio::read(&part) {
            Ok(a) => a,
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                return Err(e.context("the take is not a WAV file"));
            }
        };
        let length = audio.length();

        // Level the take to the original voice, or to a usual speaking level.
        let (from, to) = (line.start - media::TAKE_LEAD - start, line.end + media::TAKE_TAIL - start);
        let take_level = audio.speech_level(from.max(0.0), to.max(0.0));
        let reference = self.reference(&clip)?;
        let target = reference.as_ref().map_or(0.1, |r| r.speech_level(line.start, line.end)).max(0.02);
        let gain = if take_level > 1e-4 { (target / take_level).clamp(0.25, 8.0) } else { 1.0 };

        let score = reference.as_ref().map(|r| {
            let (a, b) = score::compare_window(line.start, line.end);
            score::score(&r.envelope(a, b - a), &audio.envelope(a - start, b - a))
        });

        let revision = self.read(|g| g.takes.get(line_id).map_or(0, |t| t.revision)) + 1;
        let meta = TakeMeta {
            player: player.to_string(),
            name: name.unwrap_or_default(),
            start,
            length,
            gain,
            score,
            revision,
            character: manifest.characters.iter().find(|c| c.id == line.character).map(|c| c.name.clone()).unwrap_or_default(),
            text: line.text.clone(),
        };
        // Kept as FLAC (half the size of the WAV the browser sent), under a
        // name that says which line it is.
        let stem = crate::layout::take_stem(&manifest, line);
        let sound = dir.join(format!("{stem}.flac"));
        let squeezed = crate::sound::compress(&part, &sound);
        let _ = std::fs::remove_file(&part);
        squeezed?;
        for old in crate::layout::take_files(&dir, line_id) {
            if old != sound {
                let _ = std::fs::remove_file(old);
            }
        }
        std::fs::write(dir.join(format!("{stem}.json")), serde_json::to_vec_pretty(&meta)?)?;
        self.update(|g| {
            if g.state.clip.as_deref() == Some(clip.as_str()) && g.state.dub.as_deref() == Some(dub.as_str()) {
                g.takes.insert(line_id.to_string(), meta);
            }
        });
        self.refresh_dubs();
        Ok(score)
    }

    pub fn compare(&self, line_id: &str) -> Result<Comparison> {
        let (clip, manifest) = self.current_clip().ok_or_else(|| anyhow!("no clip is chosen"))?;
        let line = manifest.lines.iter().find(|l| l.id == line_id).ok_or_else(|| anyhow!("there is no such line"))?;
        let (a, b) = score::compare_window(line.start, line.end);
        let reference = self.reference(&clip)?.map(|r| r.envelope(a, b - a)).unwrap_or_default();
        let (meta, dub) = self.read(|g| (g.takes.get(line_id).cloned(), g.state.dub.clone()));
        let (take, score) = match meta.zip(dub) {
            Some((meta, dub)) => {
                let audio = Audio::read(
                    &crate::layout::take_sound(&self.paths.takes(&clip, &dub), line_id)
                        .ok_or_else(|| anyhow!("the take's sound is missing"))?,
                )?;
                (audio.envelope(a - meta.start, b - a), meta.score)
            }
            None => (Vec::new(), None),
        };
        Ok(Comparison { start: a, reference, take, score })
    }

    /// The chosen dub's take of `line`, if it has one.
    pub fn take_sound(&self, line: &str) -> Option<PathBuf> {
        let (clip, _) = self.current_clip()?;
        let dub = self.read(|g| g.state.dub.clone())?;
        crate::layout::take_sound(&self.paths.takes(&clip, &dub), line)
    }
}

pub(super) fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

pub(super) fn read_dub_meta(dir: &Path) -> Option<DubMeta> {
    serde_json::from_slice(&std::fs::read(dir.join("dub.json")).ok()?).ok()
}

pub(super) fn write_dub_meta(dir: &Path, meta: &DubMeta) -> Result<()> {
    std::fs::write(dir.join("dub.json"), serde_json::to_vec_pretty(meta)?)?;
    Ok(())
}

pub(super) fn load_takes(dir: &Path) -> HashMap<String, TakeMeta> {
    let mut takes = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return takes };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "json")
            && let Some(line) = crate::layout::take_line(&path)
            && crate::layout::take_sound(dir, &line).is_some()
            && let Ok(meta) =
                std::fs::read(&path).map_err(anyhow::Error::from).and_then(|b| Ok(serde_json::from_slice(&b)?))
        {
            takes.insert(line, meta);
        }
    }
    takes
}
