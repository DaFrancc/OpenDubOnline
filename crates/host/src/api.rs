//! The host program's web API: the WebSocket each browser keeps open, and the
//! HTTP routes for uploads and downloads.
//!
//! The host is whoever connects from this machine. Routes that change the
//! library check for that.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::{
    Json, Router,
    body::Body,
    extract::{
        ConnectInfo, DefaultBodyLimit, Path, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tower_http::services::ServeDir;

use crate::game::{Game, new_id, now_ms};
use crate::protocol::{ClientMessage, CutRequest, ExportOptions, JoinRequest, Line, ServerMessage};

type Error = (StatusCode, String);

fn bad(e: impl std::fmt::Display) -> Error {
    (StatusCode::BAD_REQUEST, e.to_string())
}

fn require_host(addr: &SocketAddr) -> Result<(), Error> {
    if addr.ip().is_loopback() { Ok(()) } else { Err((StatusCode::FORBIDDEN, "only the host can do that".into())) }
}

pub fn router(game: Arc<Game>) -> Router {
    let clips = ServeDir::new(&game.paths.clips);
    Router::new()
        .route("/ws", get(ws))
        .route("/api/clips", post(upload_video))
        .route("/api/packages", post(upload_package))
        .route("/api/join", post(join_clips))
        .route("/api/clips/{id}/package", get(download_package))
        .route("/api/clips/{id}/stills", post(upload_still))
        .route("/api/clips/{id}/find-lines", get(find_lines))
        .route("/api/clips/{id}/waveform", get(waveform))
        .route("/api/clips/{id}/transcribe", post(transcribe))
        .route("/api/clips/{id}/words", post(word_times))
        .route("/api/speech-models", get(speech_models))
        .route("/api/clips/{id}/speakers", post(speakers))
        .route("/api/clips/{id}/cut", post(cut_clip))
        .route("/api/takes/{line}", get(take_sound).post(upload_take).layer(DefaultBodyLimit::max(64 << 20)))
        .route("/api/compare/{line}", get(compare))
        .route("/api/export", get(export).post(export_with))
        .route("/api/export/progress", get(export_progress))
        .route("/api/export/intro-preview", post(intro_preview))
        .layer(DefaultBodyLimit::max(16 << 20))
        .nest_service("/clips", clips)
        .with_state(game)
}

// The WebSocket.

async fn ws(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let host = addr.ip().is_loopback();
    upgrade.on_upgrade(move |socket| connection(game, socket, host))
}

async fn send(sink: &mut futures_util::stream::SplitSink<WebSocket, Message>, message: &ServerMessage) -> bool {
    let text = serde_json::to_string(message).expect("messages serialize");
    sink.send(Message::Text(text.into())).await.is_ok()
}

async fn connection(game: Arc<Game>, socket: WebSocket, host: bool) {
    let (mut sink, mut stream) = socket.split();
    let mut player: Option<String> = None;
    let mut states = game.subscribe();
    loop {
        tokio::select! {
            incoming = stream.next() => {
                let Some(Ok(message)) = incoming else { break };
                let text = match message {
                    Message::Text(text) => text,
                    Message::Close(_) => break,
                    _ => continue,
                };
                let message: ClientMessage = match serde_json::from_str(&text) {
                    Ok(m) => m,
                    Err(e) => {
                        if !send(&mut sink, &ServerMessage::Error { message: format!("a message I don't understand: {e}") }).await { break }
                        continue;
                    }
                };
                match (&player, message) {
                    (_, ClientMessage::Ping { client }) => {
                        if !send(&mut sink, &ServerMessage::Pong { client, server: now_ms() }).await { break }
                    }
                    (None, ClientMessage::Join { token, name }) => {
                        let id = game.join(&token, &name, host);
                        player = Some(id.clone());
                        let welcome = ServerMessage::Welcome { player: id, host, version: env!("CARGO_PKG_VERSION").into() };
                        let state = ServerMessage::State { state: (**states.borrow_and_update()).clone() };
                        if !send(&mut sink, &welcome).await || !send(&mut sink, &state).await { break }
                    }
                    (None, _) => {
                        if !send(&mut sink, &ServerMessage::Error { message: "join first".into() }).await { break }
                    }
                    (Some(id), message) => {
                        if let Err(message) = game.handle(id, host, message)
                            && !send(&mut sink, &ServerMessage::Error { message }).await
                        {
                            break;
                        }
                    }
                }
            }
            changed = states.changed(), if player.is_some() => {
                if changed.is_err() { break }
                let state = ServerMessage::State { state: (**states.borrow_and_update()).clone() };
                if !send(&mut sink, &state).await { break }
            }
        }
    }
    if let Some(id) = player {
        game.leave(&id);
    }
}

// Uploads.

/// Streams a request body into a new file in the uploads folder.
async fn save_upload(game: &Game, body: Body) -> Result<std::path::PathBuf, Error> {
    let path = game.paths.uploads.join(format!("{}.upload", new_id()));
    let mut file = tokio::fs::File::create(&path).await.map_err(bad)?;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                let _ = tokio::fs::remove_file(&path).await;
                return Err(bad(format!("the upload stopped: {e}")));
            }
        };
        file.write_all(&chunk).await.map_err(bad)?;
    }
    file.flush().await.map_err(bad)?;
    Ok(path)
}

async fn upload_video(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>, Error> {
    require_host(&addr)?;
    let name =
        headers.get("x-file-name").and_then(|v| v.to_str().ok()).map(percent_decode).unwrap_or_else(|| "Clip".into());
    let path = save_upload(&game, body).await?;
    let id = game.import_video(path, &name);
    Ok(Json(serde_json::json!({ "id": id })))
}

async fn upload_package(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    body: Body,
) -> Result<Json<serde_json::Value>, Error> {
    require_host(&addr)?;
    let path = save_upload(&game, body).await?;
    let id = game.import_package(path);
    Ok(Json(serde_json::json!({ "id": id })))
}

async fn upload_still(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<serde_json::Value>, Error> {
    require_host(&addr)?;
    game.manifest(&id).ok_or_else(|| bad("there is no such clip"))?;
    let ext = match headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) {
        Some("image/jpeg") => "jpg",
        Some("image/png") => "png",
        Some("image/webp") => "webp",
        _ => return Err(bad("stills must be JPEG, PNG or WebP")),
    };
    let dir = game.paths.clip(&id).join("stills");
    std::fs::create_dir_all(&dir).map_err(bad)?;
    let file = format!("{}.{ext}", new_id());
    std::fs::write(dir.join(&file), &body).map_err(bad)?;
    Ok(Json(serde_json::json!({ "file": file })))
}

#[derive(Deserialize)]
struct TakeQuery {
    start: f64,
}

async fn upload_take(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(line): Path<String>,
    Query(query): Query<TakeQuery>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<serde_json::Value>, Error> {
    let token = headers.get("x-token").and_then(|v| v.to_str().ok()).ok_or_else(|| bad("who are you?"))?;
    let player = game.player_for_token(token).ok_or_else(|| bad("join the game first"))?;
    let host = addr.ip().is_loopback();
    let game2 = game.clone();
    let score = tokio::task::spawn_blocking(move || game2.add_take(&player, host, &line, query.start, &body))
        .await
        .map_err(bad)?
        .map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(serde_json::json!({ "score": score })))
}

// Downloads.

async fn compare(State(game): State<Arc<Game>>, Path(line): Path<String>) -> Result<Response, Error> {
    let comparison = tokio::task::spawn_blocking(move || game.compare(&line))
        .await
        .map_err(bad)?
        .map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(comparison).into_response())
}

async fn find_lines(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
) -> Result<Response, Error> {
    require_host(&addr)?;
    let segments = tokio::task::spawn_blocking(move || game.find_lines(&id))
        .await
        .map_err(bad)?
        .map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(segments).into_response())
}

async fn waveform(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
) -> Result<Response, Error> {
    require_host(&addr)?;
    let values = tokio::task::spawn_blocking(move || game.waveform(&id))
        .await
        .map_err(bad)?
        .map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(values).into_response())
}

#[derive(Deserialize)]
struct ModelQuery {
    model: Option<String>,
}

fn model_or_default(model: &Option<String>) -> &str {
    model.as_deref().unwrap_or(crate::transcribe::DEFAULT_MODEL)
}

/// Runs until the transcription is done, which can take minutes; the clip's
/// status shows the progress meanwhile.
async fn transcribe(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    Query(query): Query<ModelQuery>,
    Json(lines): Json<Vec<Line>>,
) -> Result<Response, Error> {
    require_host(&addr)?;
    let heard = game.transcribe(&id, lines, model_or_default(&query.model)).await.map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(heard).into_response())
}

#[derive(Deserialize)]
struct WordsRequest {
    start: f64,
    end: f64,
    text: String,
    model: Option<String>,
}

async fn word_times(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    Json(request): Json<WordsRequest>,
) -> Result<Response, Error> {
    require_host(&addr)?;
    let words = game
        .word_times(&id, request.start, request.end, request.text.clone(), model_or_default(&request.model))
        .await
        .map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(words).into_response())
}

async fn speakers(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    Json(request): Json<crate::protocol::SpeakersRequest>,
) -> Result<Response, Error> {
    require_host(&addr)?;
    let voices = game.speakers(&id, request).await.map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(voices).into_response())
}

async fn speech_models(State(game): State<Arc<Game>>) -> Response {
    Json(game.speech_models()).into_response()
}

async fn cut_clip(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
    Json(request): Json<CutRequest>,
) -> Result<Response, Error> {
    require_host(&addr)?;
    let ids = game.cut_clip(&id, request).map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(ids).into_response())
}

async fn join_clips(
    State(game): State<Arc<Game>>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(request): Json<JoinRequest>,
) -> Result<Response, Error> {
    require_host(&addr)?;
    let id = game.join_clips(request).map_err(|e| bad(format!("{e:#}")))?;
    Ok(Json(id).into_response())
}

async fn file_response(path: &std::path::Path, name: &str, content_type: &str) -> Result<Response, Error> {
    let file = tokio::fs::File::open(path).await.map_err(bad)?;
    let length = file.metadata().await.map_err(bad)?.len();
    let body = Body::from_stream(tokio_util::io::ReaderStream::new(file));
    let disposition = format!("attachment; filename=\"{}\"", name.replace('"', ""));
    Ok((
        [
            (header::CONTENT_TYPE, content_type.to_string()),
            (header::CONTENT_LENGTH, length.to_string()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        body,
    )
        .into_response())
}

async fn download_package(State(game): State<Arc<Game>>, Path(id): Path<String>) -> Result<Response, Error> {
    let manifest = game.manifest(&id).ok_or_else(|| bad("there is no such clip"))?;
    let dir = game.paths.clip(&id);
    let out = game.paths.uploads.join(format!("{}.odub", new_id()));
    let (m, o) = (manifest.clone(), out.clone());
    tokio::task::spawn_blocking(move || crate::library::pack(&dir, &m, &o)).await.map_err(bad)?.map_err(bad)?;
    let response = file_response(&out, &format!("{}.odub", manifest.title), "application/zip").await;
    // The open file keeps streaming after the name is gone, except on Windows,
    // where the uploads folder is emptied at the next start instead.
    let _ = std::fs::remove_file(&out);
    response
}

/// The chosen dub's take of a line, as it was recorded.
async fn take_sound(State(game): State<Arc<Game>>, Path(line): Path<String>) -> Result<Response, Error> {
    let path = game.take_sound(&line).ok_or((StatusCode::NOT_FOUND, "that line has no take".into()))?;
    let kind = if path.extension().is_some_and(|e| e == "wav") { "audio/wav" } else { "audio/flac" };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    file_response(&path, &name, kind).await
}

#[derive(Deserialize)]
struct ExportQuery {
    /// An export made by a POST to this route, with the name to save it as.
    file: Option<String>,
    name: Option<String>,
}

/// The plain video, or one made earlier with extras.
async fn export(State(game): State<Arc<Game>>, Query(query): Query<ExportQuery>) -> Result<Response, Error> {
    if let Some(file) = query.file {
        let path = game.exported(&file).ok_or((StatusCode::NOT_FOUND, "that video is gone: make it again".into()))?;
        let name: String = query
            .name
            .unwrap_or_else(|| "dub.mp4".into())
            .chars()
            .map(|c| if c.is_alphanumeric() || " -()._".contains(c) { c } else { '_' })
            .collect();
        return file_response(&path, &name, "video/mp4").await;
    }
    let (path, name) = game.export(&ExportOptions::default()).await.map_err(|e| bad(format!("{e:#}")))?;
    file_response(&path, &name, "video/mp4").await
}

/// Makes the video with the extras asked for; then the browser downloads it
/// from the GET route, so it shows its own download progress.
async fn export_with(
    State(game): State<Arc<Game>>,
    Json(options): Json<ExportOptions>,
) -> Result<Json<serde_json::Value>, Error> {
    let (path, name) = game.export(&options).await.map_err(|e| bad(format!("{e:#}")))?;
    let file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let url = if options.plain() {
        "/api/export".to_string()
    } else {
        format!("/api/export?file={}&name={}", encode(&file), encode(&name))
    };
    Ok(Json(serde_json::json!({ "url": url, "name": name })))
}

/// A picture of the opening card as it would be made.
async fn intro_preview(State(game): State<Arc<Game>>, Json(options): Json<ExportOptions>) -> Result<Response, Error> {
    let jpeg = game.preview_intro(&options).await.map_err(|e| bad(format!("{e:#}")))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], jpeg).into_response())
}

async fn export_progress(State(game): State<Arc<Game>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "progress": game.export_progress() }))
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
