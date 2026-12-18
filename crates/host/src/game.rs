//! The game: players, the phase, the clip library, casting, takes and mixes.
//!
//! One game per host program. Its state lives behind a mutex; every change
//! publishes a fresh copy of the [`GameState`] that each connection sends to
//! its browser.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::library;
use crate::media;
use crate::protocol::*;
use crate::score::{self, Audio};

/// The notice every browser gets before playback starts or jumps, so that
/// all of them can start at the same moment.
const PLAY_NOTICE_MS: f64 = 500.0;

/// Where things are kept: see [`crate::layout`].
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

struct Inner {
    state: GameState,
    /// Each browser's secret token, to its player id.
    tokens: HashMap<String, String>,
    /// Open connections per player.
    connections: HashMap<String, usize>,
    manifests: HashMap<String, Manifest>,
    /// The selected clip's takes, by line id.
    takes: HashMap<String, TakeMeta>,
    /// The audio takes are compared with: (clip, revision, audio).
    reference: Option<(String, u32, Arc<Audio>)>,
}

pub struct Game {
    pub paths: Paths,
    inner: Mutex<Inner>,
    state_tx: watch::Sender<Arc<GameState>>,
    /// One heavy job at a time (voice separation, transcription): each uses
    /// every core.
    heavy: tokio::sync::Mutex<()>,
    /// The speech model last used, by id: one is kept loaded.
    speech: Mutex<Option<(String, crate::transcribe::Transcriber)>>,
    /// The speaker model, once loaded.
    voiceprints: Mutex<Option<crate::speakers::Voiceprints>>,
    /// One export at a time.
    exporting: tokio::sync::Mutex<()>,
    /// How far the export being made has got, 0 to 1.
    export_progress: Mutex<Option<f32>>,
}

pub fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

pub fn new_id() -> String {
    use rand::Rng;
    const CHARS: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut rng = rand::rng();
    (0..10).map(|_| CHARS[rng.random_range(0..CHARS.len())] as char).collect()
}

type Reply = Result<(), String>;

impl Game {
    pub fn new(paths: Paths) -> Result<Arc<Self>> {
        let mut manifests = HashMap::new();
        let mut clips = Vec::new();
        for (id, manifest) in library::load_all(&paths.clips) {
            clips.push(summary(&id, &manifest, ClipStatus::Ready, 1));
            manifests.insert(id, manifest);
        }
        clips.sort_by(|a, b| a.title.cmp(&b.title));
        let state = GameState {
            phase: Phase::Lobby,
            players: Vec::new(),
            clips,
            clip: None,
            cast: BTreeMap::new(),
            dub: None,
            dubs: Vec::new(),
            takes: BTreeMap::new(),
            mix_revision: 0,
            playback: Playback::default(),
            notice: None,
        };
        let (state_tx, _) = watch::channel(Arc::new(state.clone()));
        Ok(Arc::new(Self {
            paths,
            inner: Mutex::new(Inner {
                state,
                tokens: HashMap::new(),
                connections: HashMap::new(),
                manifests,
                takes: HashMap::new(),
                reference: None,
            }),
            state_tx,
            heavy: tokio::sync::Mutex::new(()),
            speech: Mutex::new(None),
            voiceprints: Mutex::new(None),
            exporting: tokio::sync::Mutex::new(()),
            export_progress: Mutex::new(None),
        }))
    }

    pub fn subscribe(&self) -> watch::Receiver<Arc<GameState>> {
        self.state_tx.subscribe()
    }

    /// Changes the game and sends the new state to everyone.
    fn update<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let mut inner = self.inner.lock().expect("game lock");
        let result = f(&mut inner);
        inner.state.takes = inner
            .takes
            .iter()
            .map(|(line, t)| {
                (
                    line.clone(),
                    TakeInfo {
                        player: t.player.clone(),
                        name: t.name.clone(),
                        score: t.score,
                        revision: t.revision,
                        start: t.start,
                    },
                )
            })
            .collect();
        self.state_tx.send_replace(Arc::new(inner.state.clone()));
        result
    }

    fn read<R>(&self, f: impl FnOnce(&Inner) -> R) -> R {
        f(&self.inner.lock().expect("game lock"))
    }

    // Players.

    /// A browser joined, or came back. Returns its player id.
    pub fn join(&self, token: &str, name: &str, host: bool) -> String {
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(24).collect();
        let name = if name.is_empty() { "Player".to_string() } else { name };
        self.update(|g| {
            let id = g.tokens.entry(token.to_string()).or_insert_with(new_id).clone();
            *g.connections.entry(id.clone()).or_default() += 1;
            match g.state.players.iter_mut().find(|p| p.id == id) {
                Some(p) => {
                    p.name = name;
                    p.connected = true;
                    p.host = host;
                }
                None => {
                    g.state.players.push(PlayerInfo { id: id.clone(), name, host, connected: true, latency_ms: None })
                }
            }
            id
        })
    }

    pub fn leave(&self, player: &str) {
        self.update(|g| {
            let count = g.connections.entry(player.to_string()).or_default();
            *count = count.saturating_sub(1);
            if *count == 0
                && let Some(p) = g.state.players.iter_mut().find(|p| p.id == player)
            {
                p.connected = false;
            }
        });
    }

    pub fn player_for_token(&self, token: &str) -> Option<String> {
        self.read(|g| g.tokens.get(token).cloned())
    }

    // Messages from browsers.

    pub fn handle(self: &Arc<Self>, player: &str, host: bool, message: ClientMessage) -> Reply {
        use ClientMessage::*;
        let host_only = |name: &str| if host { Ok(()) } else { Err(format!("only the host can {name}")) };
        match message {
            Join { .. } | Ping { .. } => Ok(()),
            SetLatency { ms } => {
                if !(0.0..=1000.0).contains(&ms) {
                    return Err("that delay is out of range".into());
                }
                self.update(|g| {
                    if let Some(p) = g.state.players.iter_mut().find(|p| p.id == player) {
                        p.latency_ms = Some(ms);
                    }
                });
                Ok(())
            }
            Cast { character, player: to } => self.cast(player, host, character, to),
            SelectClip { clip } => {
                host_only("choose the clip")?;
                self.select_clip(clip)
            }
            SaveManifest { clip, manifest } => {
                host_only("edit clips")?;
                self.save_manifest(&clip, manifest)
            }
            DeleteClip { clip } => {
                host_only("delete clips")?;
                self.delete_clip(&clip)
            }
            Separate { clip } => {
                host_only("separate voices")?;
                self.start_separation(clip)
            }
            SelectDub { dub } => {
                host_only("choose the dub")?;
                self.select_dub(dub)
            }
            NewDub { from, keep } => {
                host_only("make dubs")?;
                self.new_dub(&from, &keep)
            }
            WatchDub { dub } => {
                host_only("choose the dub")?;
                self.select_dub(Some(dub))?;
                self.start_mix()
            }
            RenameDub { dub, name } => {
                host_only("rename dubs")?;
                self.rename_dub(&dub, &name)
            }
            DeleteDub { dub } => {
                host_only("delete dubs")?;
                self.delete_dub(&dub)
            }
            DeleteTake { line } => self.delete_take(player, host, &line),
            StartRecording => {
                host_only("start recording")?;
                let fresh = self.read(|g| g.state.clip.is_some() && g.state.dub.is_none());
                if fresh {
                    self.make_dub(None, &[])?;
                }
                self.update(|g| {
                    let Some(clip) = &g.state.clip else { return Err("choose a clip first".to_string()) };
                    if g.manifests.get(clip).is_none_or(|m| m.lines.is_empty()) {
                        return Err("this clip has no lines yet: add some in the editor".into());
                    }
                    if !g.state.clips.iter().any(|c| &c.id == clip && matches!(c.status, ClipStatus::Ready)) {
                        return Err("this clip is still being worked on".into());
                    }
                    g.state.phase = Phase::Recording;
                    g.state.notice = None;
                    Ok(())
                })
            }
            FinishRecording => {
                host_only("finish recording")?;
                self.start_mix()
            }
            Playback { playing, position } => {
                host_only("control playback")?;
                self.update(|g| {
                    // Everyone starts together, a moment from now.
                    let notice = if playing { PLAY_NOTICE_MS } else { 0.0 };
                    g.state.playback =
                        crate::protocol::Playback { playing, position: position.max(0.0), at: now_ms() + notice };
                });
                Ok(())
            }
            BackToLobby => {
                host_only("go back to the lobby")?;
                self.update(|g| {
                    g.state.phase = Phase::Lobby;
                    g.state.playback.playing = false;
                });
                // A dub nobody recorded anything in is not kept.
                let empty = self.read(|g| g.state.dub.is_some() && g.takes.is_empty());
                if empty {
                    self.drop_if_empty();
                    self.update(|g| g.state.dub = None);
                    self.refresh_dubs();
                }
                Ok(())
            }
            RemovePlayer { player: who } => {
                host_only("remove players")?;
                self.update(|g| {
                    if g.connections.get(&who).copied().unwrap_or(0) > 0 {
                        return Err("that player is still connected".to_string());
                    }
                    g.state.players.retain(|p| p.id != who);
                    g.tokens.retain(|_, id| *id != who);
                    g.state.cast.retain(|_, id| *id != who);
                    Ok(())
                })
            }
        }
    }

    fn cast(&self, player: &str, host: bool, character: String, to: Option<String>) -> Reply {
        self.update(|g| {
            let Some(clip) = &g.state.clip else { return Err("no clip is chosen".to_string()) };
            if !g.manifests.get(clip).is_some_and(|m| m.characters.iter().any(|c| c.id == character)) {
                return Err("there is no such character".into());
            }
            let current = g.state.cast.get(&character).cloned();
            if !host {
                let allowed = match (&to, &current) {
                    (Some(to), None) => to == player,
                    (None, Some(cur)) => cur == player,
                    (Some(to), Some(cur)) => to == player && cur == player,
                    (None, None) => true,
                };
                if !allowed {
                    return Err("that character is taken".into());
                }
            }
            match to {
                Some(to) => {
                    if !g.state.players.iter().any(|p| p.id == to) {
                        return Err("there is no such player".into());
                    }
                    g.state.cast.insert(character, to);
                }
                None => {
                    g.state.cast.remove(&character);
                }
            }
            Ok(())
        })
    }

    fn select_clip(&self, clip: Option<String>) -> Reply {
        if let Some(id) = &clip {
            if !self.read(|g| g.manifests.contains_key(id)) {
                return Err("there is no such clip".into());
            }
            self.migrate_takes(id);
        }
        if self.read(|g| g.state.phase != Phase::Lobby) {
            return Err("change clips from the lobby".to_string());
        }
        self.drop_if_empty();
        self.update(|g| {
            if g.state.clip != clip {
                g.state.cast.clear();
            }
            g.state.clip = clip;
            g.state.dub = None;
            g.takes.clear();
        });
        self.refresh_dubs();
        Ok(())
    }

    // Dubs.

    /// Takes from before dubs were kept apart become the clip's first dub.
    fn migrate_takes(&self, clip: &str) {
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
    fn refresh_dubs(&self) {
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
    fn drop_if_empty(&self) {
        let Some((clip, dub)) = self.read(|g| g.state.clip.clone().zip(g.state.dub.clone())) else { return };
        if load_takes(&self.paths.takes(&clip, &dub)).is_empty() {
            let _ = std::fs::remove_dir_all(self.paths.dub(&clip, &dub));
        }
    }

    fn select_dub(&self, dub: Option<String>) -> Reply {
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
    fn make_dub(&self, from: Option<&str>, keep: &[String]) -> Reply {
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

    fn new_dub(&self, from: &str, keep: &[String]) -> Reply {
        let clip = self.read(|g| g.state.clip.clone()).ok_or("choose a clip first")?;
        if self.read(|g| g.state.phase != Phase::Lobby) {
            return Err("make dubs from the lobby".into());
        }
        if read_dub_meta(&self.paths.dub(&clip, from)).is_none() {
            return Err("there is no such dub".into());
        }
        self.make_dub(Some(from), keep)
    }

    fn rename_dub(&self, dub: &str, name: &str) -> Reply {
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

    fn delete_dub(&self, dub: &str) -> Reply {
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

    fn delete_take(&self, player: &str, host: bool, line_id: &str) -> Reply {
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

    fn save_manifest(&self, clip: &str, mut manifest: Manifest) -> Reply {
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

    fn set_status(&self, clip: &str, status: ClipStatus) {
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
    fn new_clip_id(&self, title: &str) -> String {
        let taken: Vec<String> = self.read(|g| g.state.clips.iter().map(|c| c.id.clone()).collect());
        crate::layout::unique(&crate::layout::slug(title, "clip"), |s| {
            taken.iter().any(|t| t == s) || self.paths.clip(s).exists()
        })
    }

    pub fn current_clip(&self) -> Option<(String, Manifest)> {
        self.read(|g| g.state.clip.clone().and_then(|c| g.manifests.get(&c).cloned().map(|m| (c, m))))
    }

    // Importing.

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

    async fn convert(&self, clip: &str, upload: &Path, mut manifest: Manifest) -> Result<()> {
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
    fn finish_job(&self, clip: &str, result: Result<()>) {
        match result {
            Ok(()) => self.set_status(clip, ClipStatus::Ready),
            Err(e) => {
                tracing::warn!("clip {clip}: {e:#}");
                self.set_status(clip, ClipStatus::Failed { message: format!("{e:#}") });
            }
        }
    }

    // Voice separation.

    fn start_separation(self: &Arc<Self>, clip: String) -> Reply {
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

    async fn separate(self: &Arc<Self>, clip: &str) -> Result<()> {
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

    // Takes.

    /// The audio takes are compared with and levelled against: the separated
    /// voices, or the original sound.
    fn reference(&self, clip: &str) -> Result<Option<Arc<Audio>>> {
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

    pub fn find_lines(&self, clip: &str) -> Result<Vec<Segment>> {
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            bail!("this clip has no sound");
        }
        let dir = self.paths.clip(clip);
        let file = crate::sound::find(&dir, if manifest.separated { "voices" } else { "original" });
        Ok(score::find_speech(&Audio::read(&file)?))
    }

    /// The clip's speech loudness, 100 values a second from 0 to 1, for
    /// drawing on the editor's timeline.
    pub fn waveform(&self, clip: &str) -> Result<Vec<f32>> {
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            return Ok(Vec::new());
        }
        let dir = self.paths.clip(clip);
        let file = crate::sound::find(&dir, if manifest.separated { "voices" } else { "original" });
        let audio = Audio::read(&file)?;
        Ok(audio.envelope(0.0, audio.length()).into_iter().map(|v| (v * 100.0).round() / 100.0).collect())
    }

    fn busy(&self, clip: &str) -> bool {
        self.read(|g| g.state.clips.iter().any(|c| c.id == clip && matches!(c.status, ClipStatus::Working { .. })))
    }

    // Transcription.

    /// Puts words to the clip's speech. `lines` are the editor's lines: those
    /// without text are transcribed as they are, and speech outside every
    /// line becomes new lines. Lines with text are left alone.
    pub async fn transcribe(
        self: &Arc<Self>,
        clip: &str,
        lines: Vec<Line>,
        model: &str,
    ) -> Result<Vec<TranscriptLine>> {
        let model = crate::transcribe::model(model).ok_or_else(|| anyhow!("there is no such speech model"))?;
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            bail!("this clip has no sound");
        }
        if self.busy(clip) {
            bail!("this clip is busy");
        }
        let task = |t: &str, p: f32| ClipStatus::Working { task: t.into(), progress: p };
        self.set_status(clip, task("Waiting to transcribe", 0.0));
        let _turn = self.heavy.lock().await;
        // Whisper hears far better without the music: separate first.
        let result = async {
            let manifest = if manifest.separated {
                manifest
            } else {
                self.separate(clip).await.context("separate the voices before transcribing")?;
                self.manifest(clip).ok_or_else(|| anyhow!("the clip was deleted"))?
            };
            self.run_transcription(clip, &manifest, lines, model).await
        }
        .await;
        self.set_status(clip, ClipStatus::Ready);
        if let Err(e) = &result {
            tracing::warn!("clip {clip}: transcription failed: {e:#}");
        }
        result
    }

    async fn run_transcription(
        self: &Arc<Self>,
        clip: &str,
        manifest: &Manifest,
        lines: Vec<Line>,
        model: &'static crate::transcribe::SpeechModel,
    ) -> Result<Vec<TranscriptLine>> {
        self.load_speech_model(clip, model).await?;
        let (source, speech) = self.speech_audio(clip, manifest).await?;
        let (game, id, separated) = (self.clone(), clip.to_string(), manifest.separated);
        tokio::task::spawn_blocking(move || -> Result<Vec<TranscriptLine>> {
            game.set_status(&id, ClipStatus::Working { task: "Transcribing".into(), progress: 0.0 });
            let voices = Audio::read(&source)?;
            let found = score::find_speech(&voices);
            // Grunts, gasps and screams Whisper has no words for.
            let sounds: Vec<Segment> = if separated {
                score::find_sounds(&voices)
                    .into_iter()
                    .filter(|s| {
                        !found
                            .iter()
                            .cloned()
                            .chain(lines.iter().map(Line::span))
                            .any(|o| o.start < s.end && o.end > s.start)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let audio = Audio::read(&speech)?;
            let empty: Vec<&Line> = lines.iter().filter(|l| l.text.trim().is_empty() && l.end > l.start).collect();
            let mut windows: Vec<(Option<String>, crate::transcribe::Window)> = empty
                .iter()
                .map(|l| (Some(l.id.clone()), crate::transcribe::Window { start: l.start, end: l.end, split: false }))
                .collect();
            for s in found {
                if !lines.iter().any(|l| l.start < s.end && l.end > s.start) {
                    windows.push((None, crate::transcribe::Window { start: s.start, end: s.end, split: true }));
                }
            }
            windows.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
            let only: Vec<_> = windows.iter().map(|(_, w)| w.clone()).collect();
            let mut loaded = game.speech.lock().unwrap();
            let (_, transcriber) = loaded.as_mut().ok_or_else(|| anyhow!("the speech model is not loaded"))?;
            let heard = crate::transcribe::transcribe_windows(transcriber, &audio.samples, &only, |p| {
                game.set_status(&id, ClipStatus::Working { task: "Transcribing".into(), progress: p });
            })?;
            let mut out: Vec<TranscriptLine> = Vec::new();
            for ((line, window), heard) in windows.into_iter().zip(heard) {
                if heard.is_empty() && line.is_none() && separated {
                    out.push(sound_line(window.start, window.end));
                }
                out.extend(heard.into_iter().map(|h| TranscriptLine {
                    line: line.clone(),
                    start: h.start,
                    end: h.end,
                    text: h.text,
                }));
            }
            out.extend(sounds.iter().map(|s| sound_line(s.start, s.end)));
            out.sort_by(|a, b| a.start.total_cmp(&b.start));
            Ok(out)
        })
        .await?
    }

    /// Downloads a speech model if needed, and loads it unless it is the
    /// one loaded already.
    async fn load_speech_model(
        self: &Arc<Self>,
        clip: &str,
        model: &'static crate::transcribe::SpeechModel,
    ) -> Result<()> {
        let (game, id) = (self.clone(), clip.to_string());
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut loaded = game.speech.lock().unwrap();
            if loaded.as_ref().is_some_and(|(m, _)| m == model.id) {
                return Ok(());
            }
            *loaded = None; // free the old one first
            let models = &game.paths.models;
            if !model.downloaded(models) {
                let task = format!("Downloading the {} speech model", model.name.to_lowercase());
                library::ensure_speech_model(model, models, |p| {
                    game.set_status(&id, ClipStatus::Working { task: task.clone(), progress: p });
                })?;
            }
            game.set_status(&id, ClipStatus::Working { task: "Loading the speech model".into(), progress: 0.0 });
            *loaded = Some((model.id.to_string(), crate::transcribe::Transcriber::load(&model.dir(models))?));
            Ok(())
        })
        .await?
    }

    /// Sorts lines by who speaks them: a voice number for each span.
    pub async fn speakers(self: &Arc<Self>, clip: &str, request: crate::protocol::SpeakersRequest) -> Result<Vec<u32>> {
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            bail!("this clip has no sound");
        }
        if request.spans.len() > 2000 || request.count.is_some_and(|c| c == 0 || c > 50) {
            bail!("too many lines or voices");
        }
        if request.spans.is_empty() {
            return Ok(Vec::new());
        }
        if self.busy(clip) {
            bail!("this clip is busy");
        }
        let _turn = self.heavy.lock().await;
        let (_, speech) = self.speech_audio(clip, &manifest).await?;
        let (game, id) = (self.clone(), clip.to_string());
        let result = tokio::task::spawn_blocking(move || -> Result<Vec<u32>> {
            let mut loaded = game.voiceprints.lock().unwrap();
            if loaded.is_none() {
                let path = game.paths.models.join(crate::speakers::MODEL_FILE);
                if !path.exists() {
                    library::ensure_speaker_model(&path, |p| {
                        game.set_status(
                            &id,
                            ClipStatus::Working { task: "Downloading the speaker model".into(), progress: p },
                        );
                    })?;
                }
                *loaded = Some(crate::speakers::Voiceprints::load(&path)?);
            }
            game.set_status(&id, ClipStatus::Working { task: "Listening for who is talking".into(), progress: 0.5 });
            let audio = Audio::read(&speech)?;
            let spans: Vec<(f64, f64)> = request.spans.iter().map(|s| (s.start, s.end)).collect();
            let voices = loaded.as_mut().unwrap().group(&audio.samples, &spans, request.count.map(|c| c as usize))?;
            Ok(voices.into_iter().map(|v| v as u32).collect())
        })
        .await?;
        self.set_status(clip, ClipStatus::Ready);
        if let Err(e) = &result {
            tracing::warn!("clip {clip}: telling the voices apart failed: {e:#}");
        }
        result
    }

    /// The speech models, and which are downloaded.
    pub fn speech_models(&self) -> Vec<SpeechModelInfo> {
        crate::transcribe::MODELS
            .iter()
            .map(|m| SpeechModelInfo {
                id: m.id.into(),
                name: m.name.into(),
                note: m.note.into(),
                size_mb: m.size_mb,
                downloaded: m.downloaded(&self.paths.models),
                recommended: m.id == crate::transcribe::DEFAULT_MODEL,
            })
            .collect()
    }

    /// The clip's voices (or sound) as 16 kHz mono for the speech model,
    /// made once. Returns the source and the 16 kHz file.
    async fn speech_audio(&self, clip: &str, manifest: &Manifest) -> Result<(PathBuf, PathBuf)> {
        let dir = self.paths.clip(clip);
        let name = if manifest.separated { "voices" } else { "original" };
        let (source, speech) = (crate::sound::find(&dir, name), dir.join(format!("speech-{name}.flac")));
        if !speech.exists() {
            let part = dir.join(format!("speech-{name}.part.flac"));
            media::speech_flac(&source, &part).await?;
            std::fs::rename(&part, &speech)?;
        }
        Ok((source, speech))
    }

    /// When each word of `text` is spoken between `start` and `end` in the
    /// clip, so a line can be split at a word.
    pub async fn word_times(
        self: &Arc<Self>,
        clip: &str,
        start: f64,
        end: f64,
        text: String,
        model: &str,
    ) -> Result<Vec<crate::transcribe::Word>> {
        let model = crate::transcribe::model(model).ok_or_else(|| anyhow!("there is no such speech model"))?;
        let manifest = self.manifest(clip).ok_or_else(|| anyhow!("there is no such clip"))?;
        if !manifest.has_audio {
            bail!("this clip has no sound");
        }
        if !(start.is_finite() && end.is_finite() && end > start) || end - start > 29.0 {
            bail!("lines must be under 29 seconds to time their words");
        }
        if self.busy(clip) {
            bail!("this clip is busy");
        }
        let _turn = self.heavy.lock().await;
        self.load_speech_model(clip, model).await?;
        self.set_status(clip, ClipStatus::Ready);
        let (_, speech) = self.speech_audio(clip, &manifest).await?;
        let game = self.clone();
        tokio::task::spawn_blocking(move || {
            let audio = Audio::read(&speech)?;
            // A little room either side, as a line's edges are rough.
            let from = (start - 0.3).max(0.0);
            let rate = audio.rate as f64;
            let a = ((from * rate) as usize).min(audio.samples.len());
            let b = (((end + 0.3) * rate) as usize).clamp(a, audio.samples.len());
            let mut loaded = game.speech.lock().unwrap();
            let (_, transcriber) = loaded.as_mut().ok_or_else(|| anyhow!("the speech model is not loaded"))?;
            let words = transcriber.word_times(&audio.samples[a..b], &text)?;
            let round = |t: f64| (t * 100.0).round() / 100.0;
            Ok(words
                .into_iter()
                .map(|w| crate::transcribe::Word {
                    start: round((from + w.start).clamp(start - 0.3, end)),
                    end: round((from + w.end).clamp(start - 0.3, end + 0.3)),
                    ..w
                })
                .collect())
        })
        .await?
    }

    // Cutting clips.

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

    async fn cut_part(&self, source: &str, id: &str, start: f64, end: f64, mut m: Manifest) -> Result<()> {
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

    async fn join_job(&self, id: &str, sources: &[(String, Manifest)], mut m: Manifest) -> Result<()> {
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

    // Mixing and export.

    fn start_mix(self: &Arc<Self>) -> Reply {
        self.update(|g| {
            if g.state.dub.is_none() {
                return Err("choose a dub first".to_string());
            }
            if g.state.phase == Phase::Mixing {
                return Err("already mixing".to_string());
            }
            g.state.phase = Phase::Mixing;
            g.state.notice = None;
            Ok(())
        })?;
        let game = self.clone();
        tokio::spawn(async move {
            match game.mix().await {
                Ok(()) => game.update(|g| {
                    g.state.phase = Phase::Watching;
                    g.state.mix_revision += 1;
                    g.state.playback = Playback { playing: false, position: 0.0, at: now_ms() };
                    // The dub list shows it can be watched now.
                    let dub = g.state.dub.clone();
                    if let Some(d) = g.state.dubs.iter_mut().find(|d| Some(&d.id) == dub.as_ref()) {
                        d.mixed = true;
                    }
                }),
                Err(e) => {
                    tracing::warn!("mixing failed: {e:#}");
                    game.update(|g| {
                        g.state.phase = Phase::Recording;
                        g.state.notice = Some(format!("Mixing failed: {e:#}"));
                    })
                }
            }
        });
        Ok(())
    }

    async fn mix(&self) -> Result<()> {
        let (clip, manifest) = self.current_clip().ok_or_else(|| anyhow!("no clip is chosen"))?;
        let (metas, dub) = self.read(|g| (g.takes.clone(), g.state.dub.clone()));
        let dub = dub.ok_or_else(|| anyhow!("no dub is chosen"))?;
        let session = self.paths.dub(&clip, &dub);
        let dir = self.paths.takes(&clip, &dub);
        // Nothing changed since the last mix: watch it as it is.
        let mixed = modified(&session.join("mix.m4a"));
        let newest = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| modified(&e.path()))
            .chain(modified(&self.paths.clip(&clip).join("manifest.json")))
            .max();
        if mixed.is_some() && (newest.is_none() || mixed >= newest) && dir.is_dir() {
            return Ok(());
        }
        let takes: Vec<media::MixTake> = manifest
            .lines
            .iter()
            .filter_map(|line| {
                let meta = metas.get(&line.id)?;
                Some(media::MixTake {
                    line,
                    file: crate::layout::take_sound(&dir, &line.id)?,
                    start: meta.start,
                    length: meta.length,
                    gain: meta.gain,
                })
            })
            .collect();
        std::fs::create_dir_all(&session)?;
        let part = session.join("mix.part.m4a");
        media::mix(&self.paths.clip(&clip), &manifest, &takes, &part).await?;
        std::fs::rename(&part, session.join("mix.m4a"))?;
        Ok(())
    }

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

    /// The chosen dub's take of `line`, if it has one.
    pub fn take_sound(&self, line: &str) -> Option<PathBuf> {
        let (clip, _) = self.current_clip()?;
        let dub = self.read(|g| g.state.dub.clone())?;
        crate::layout::take_sound(&self.paths.takes(&clip, &dub), line)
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
    fn named(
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
    fn voices(&self, clip: &str, manifest: &Manifest) -> Vec<crate::export::Voice> {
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
fn export_file(options: &ExportOptions) -> String {
    use std::hash::{Hash, Hasher};
    if options.plain() {
        return "dub.mp4".into();
    }
    let key = serde_json::to_string(options).unwrap_or_default();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    format!("export-{:016x}.mp4", hasher.finish())
}

/// The part of a manifest from `start` to `end`, moved to start at 0. Lines
/// that cross an edge are clipped; characters with no lines left are dropped,
/// unless none has any.
fn part_manifest(m: &Manifest, start: f64, end: f64) -> Manifest {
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
fn join_manifests(parts: &[&Manifest]) -> Manifest {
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
fn sound_line(start: f64, end: f64) -> TranscriptLine {
    TranscriptLine { line: None, start: ms(start), end: ms(end), text: SOUND.into() }
}

/// The text of a line that is a sound, not words.
pub const SOUND: &str = "(sound)";

fn ms(t: f64) -> f64 {
    (t * 1000.0).round() / 1000.0
}

fn summary(id: &str, m: &Manifest, status: ClipStatus, revision: u32) -> ClipSummary {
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

fn set_summary(g: &mut Inner, clip: &str, m: &Manifest, status: Option<ClipStatus>) {
    if let Some(c) = g.state.clips.iter_mut().find(|c| c.id == clip) {
        let status = status.unwrap_or_else(|| c.status.clone());
        *c = summary(clip, m, status, c.revision.max(1));
    }
    g.state.clips.sort_by_key(|c| c.title.to_lowercase());
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn read_dub_meta(dir: &Path) -> Option<DubMeta> {
    serde_json::from_slice(&std::fs::read(dir.join("dub.json")).ok()?).ok()
}

fn write_dub_meta(dir: &Path, meta: &DubMeta) -> Result<()> {
    std::fs::write(dir.join("dub.json"), serde_json::to_vec_pretty(meta)?)?;
    Ok(())
}

fn load_takes(dir: &Path) -> HashMap<String, TakeMeta> {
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
