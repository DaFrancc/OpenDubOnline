//! The game: one per host program. It holds the players, the phase
//! (lobby, recording, watching), the clip library, casting, and the selected
//! dub's takes.
//!
//! State lives in [`Inner`] behind a mutex. Every change goes through
//! [`Game::update`], which publishes a fresh [`GameState`] that each
//! websocket connection sends to its browser; reads go through
//! [`Game::read`]. Browsers change the game with [`ClientMessage`]s, all
//! handled in [`Game::handle`]; bigger things (uploads, exports, editor
//! tools) come through [`crate::api`] and call the public methods directly.
//!
//! The methods are spread over files by subject, all `impl Game`:
//! - this file: setup, players, the message switchboard, casting, the clip choice
//! - [`clips`]: importing, editing, separating voices, cutting and joining clips
//! - [`dubs`]: dubs and takes
//! - [`speech`]: finding lines, transcription, speakers
//! - [`mix`]: mixing a dub's takes into one sound for watching
//! - [`video`]: the downloadable video
//!
//! Files on disk are laid out as [`crate::layout`] describes.

mod clips;
mod dubs;
mod mix;
mod speech;
mod video;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::layout::Paths;
use crate::library;
use crate::media;
use crate::protocol::*;
use crate::score::{self, Audio};

use clips::*;
use dubs::*;

/// The notice every browser gets before playback starts or jumps, so that
/// all of them can start at the same moment.
const PLAY_NOTICE_MS: f64 = 500.0;

/// Everything that changes as the game goes on, behind [`Game`]'s mutex.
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

/// The game, shared by every connection and request as an `Arc<Game>`.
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

/// The time now, in milliseconds since 1970: the clock playback is
/// scheduled by.
pub fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// A random id for a player, dub, line or character: ten letters and digits
/// that cannot be mistaken for one another.
pub fn new_id() -> String {
    use rand::Rng;
    const CHARS: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut rng = rand::rng();
    (0..10).map(|_| CHARS[rng.random_range(0..CHARS.len())] as char).collect()
}

/// The answer to a browser's message: nothing, or why it could not be done
/// (shown to the person).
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
}
