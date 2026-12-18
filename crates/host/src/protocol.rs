//! What the host program and the browsers say to each other, and the clip
//! manifest. `cargo test` writes these types as TypeScript into
//! web/src/protocol, so the site uses the same definitions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A clip's description: its characters, their lines and the cuts between
/// scenes. Stored as manifest.json in the clip's folder and in .odub packages.
#[derive(Clone, Debug, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct Manifest {
    /// The format's version, 1 for now.
    pub format: u32,
    pub title: String,
    /// Seconds.
    pub duration: f64,
    /// False for a video without sound: no background, guide or scoring.
    pub has_audio: bool,
    /// True once the voices have been separated from the background.
    pub separated: bool,
    pub characters: Vec<Character>,
    pub lines: Vec<Line>,
    /// Times (seconds) where the picture cuts to a new shot.
    pub cuts: Vec<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct Character {
    pub id: String,
    pub name: String,
    /// A CSS colour such as #e0569b.
    pub color: String,
    /// A picture of the character: a file name in the clip's stills folder.
    pub still: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct Line {
    pub id: String,
    /// The id of the character who says it.
    pub character: String,
    /// Seconds from the start of the clip.
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Phase {
    /// Players join, calibrate and pick characters; the host prepares clips.
    Lobby,
    /// Everyone records their lines.
    Recording,
    /// The host program is putting the takes together.
    Mixing,
    /// Everyone watches the result together.
    Watching,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PlayerInfo {
    pub id: String,
    pub name: String,
    /// Playing on the host's own machine, with control of the game.
    pub host: bool,
    pub connected: bool,
    /// The delay measured by calibration, from sound out to microphone in.
    pub latency_ms: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "snake_case")]
#[ts(export)]
pub enum ClipStatus {
    Ready,
    /// A job is running: converting, downloading the voice model, separating.
    Working {
        task: String,
        progress: f32,
    },
    Failed {
        message: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClipSummary {
    pub id: String,
    pub title: String,
    pub duration: f64,
    pub has_audio: bool,
    pub separated: bool,
    pub characters: u32,
    pub lines: u32,
    pub status: ClipStatus,
    /// Goes up each time the clip's files change, so browsers fetch them anew.
    pub revision: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TakeInfo {
    /// Who recorded it: their player id in the game where they did.
    pub player: String,
    /// Their name then, for takes kept from an earlier game.
    pub name: String,
    /// How well it matches the original line, 0 to 100, when there is one.
    pub score: Option<u32>,
    /// Goes up with each retake.
    pub revision: u32,
    /// Clip time of the take's first sample.
    pub start: f64,
}

/// Where the shared playback is. While playing, the position at server time
/// `t` is `position + (t - at) / 1000`. `at` can be a moment in the future:
/// then every browser starts at that moment.
#[derive(Clone, Debug, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Playback {
    pub playing: bool,
    /// Seconds into the clip.
    pub position: f64,
    /// Server time, milliseconds since 1970, when the clip was at `position`.
    pub at: f64,
}

/// One saved dub of a clip: a set of takes, kept until deleted.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DubSummary {
    pub id: String,
    pub name: String,
    /// Milliseconds since 1970.
    pub created: f64,
    /// How many lines have a take.
    pub takes: u32,
    /// Whether it has been mixed, so it can be watched straight away.
    pub mixed: bool,
    /// Who voiced each character in it, in the clip's order.
    pub voices: Vec<DubVoice>,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DubVoice {
    pub character: String,
    /// The players' names, joined.
    pub names: String,
    pub lines: u32,
}

/// Extras for a downloaded video. All off gives the plain video.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct ExportOptions {
    /// Lines written on the picture, rising in and falling away.
    pub subtitles: bool,
    /// An opening card that says who voices which character.
    pub intro: bool,
    /// Scrolling end credits: white on black.
    pub credits: bool,
    /// The person's own text before the credits' cast list.
    pub credits_above: String,
    /// The person's own text after it.
    pub credits_below: String,
    /// How fast the credits roll: 1 is normal, 0.5 half as fast.
    pub credits_speed: f64,
}

impl ExportOptions {
    pub fn plain(&self) -> bool {
        !self.subtitles && !self.intro && !self.credits
    }
}

/// Everything every browser shows. Sent whole whenever it changes.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GameState {
    pub phase: Phase,
    pub players: Vec<PlayerInfo>,
    pub clips: Vec<ClipSummary>,
    /// The clip being played.
    pub clip: Option<String>,
    /// Character id to player id.
    pub cast: BTreeMap<String, String>,
    /// The dub being recorded or watched. None in the lobby means a new dub
    /// is made when recording starts.
    pub dub: Option<String>,
    /// The chosen clip's saved dubs, oldest first.
    pub dubs: Vec<DubSummary>,
    /// Line id to its take, in the chosen dub.
    pub takes: BTreeMap<String, TakeInfo>,
    /// Goes up with each new mix; 0 before the first.
    pub mix_revision: u32,
    pub playback: Playback,
    /// Something every player should see, such as why mixing failed.
    pub notice: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum ClientMessage {
    /// The first message. `token` is the browser's own secret, kept so a player
    /// who reloads the page comes back as the same player.
    Join {
        token: String,
        name: String,
    },
    /// For clock sync: `client` is the browser's clock in milliseconds.
    Ping {
        client: f64,
    },
    SetLatency {
        ms: f64,
    },
    /// A player may take a free character or give up their own; the host may
    /// cast anyone.
    Cast {
        character: String,
        player: Option<String>,
    },
    // The rest are the host's.
    SelectClip {
        clip: Option<String>,
    },
    SaveManifest {
        clip: String,
        manifest: Manifest,
    },
    DeleteClip {
        clip: String,
    },
    Separate {
        clip: String,
    },
    /// Record into a saved dub (continue it), or with None, into a new one.
    SelectDub {
        dub: Option<String>,
    },
    /// A new dub that starts with the takes of `from` for the characters in
    /// `keep`; the others are recorded again.
    NewDub {
        from: String,
        keep: Vec<String>,
    },
    /// Mix a saved dub and watch it.
    WatchDub {
        dub: String,
    },
    RenameDub {
        dub: String,
        name: String,
    },
    DeleteDub {
        dub: String,
    },
    StartRecording,
    FinishRecording,
    /// Take a line's take out of the dub, so it has the original voice again.
    /// The host's, or the player's who recorded it or plays the character.
    DeleteTake {
        line: String,
    },
    Playback {
        playing: bool,
        position: f64,
    },
    BackToLobby,
    RemovePlayer {
        player: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum ServerMessage {
    Welcome { player: String, host: bool, version: String },
    State { state: GameState },
    Pong { client: f64, server: f64 },
    Error { message: String },
}

/// The answer to GET /api/compare/{line}: loudness envelopes of the original
/// line and the take, 100 values a second from `start`, each 0 to 1.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Comparison {
    pub start: f64,
    pub reference: Vec<f32>,
    pub take: Vec<f32>,
    pub score: Option<u32>,
}

/// A stretch of speech found in a clip, from GET /api/clips/{id}/find-lines.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
}

/// Lines to sort by voice, for POST /api/clips/{id}/speakers: `count` is how
/// many people speak, if known. The answer is a voice number for each span,
/// counted from 0 in order of first appearance.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SpeakersRequest {
    pub spans: Vec<Segment>,
    pub count: Option<u32>,
}

/// Text the speech model heard, from POST /api/clips/{id}/transcribe. `line`
/// is the line it belongs to, for lines that were sent without text; new
/// lines have none.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TranscriptLine {
    pub line: Option<String>,
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// POST /api/clips/{id}/cut: make new clips from parts of a clip. The
/// manifest is the editor's current one, saved or not.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CutRequest {
    pub manifest: Manifest,
    pub parts: Vec<CutPart>,
    /// Delete the clip once the parts are made.
    pub replace: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CutPart {
    pub start: f64,
    pub end: f64,
    pub title: String,
}

/// POST /api/join: a new clip made of these clips, one after another.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct JoinRequest {
    pub clips: Vec<String>,
    pub title: String,
}

impl Line {
    pub fn span(&self) -> Segment {
        Segment { start: self.start, end: self.end }
    }
}

/// A speech model the host can transcribe with, from GET /api/speech-models.
#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SpeechModelInfo {
    pub id: String,
    pub name: String,
    pub note: String,
    pub size_mb: u32,
    pub downloaded: bool,
    pub recommended: bool,
}
