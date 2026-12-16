//! The OpenDubOnline host program: serves the game to every player's browser,
//! the host's included, and does the heavy work (video conversion, voice
//! separation, scoring and mixing) on this machine.

mod cert;

use std::net::SocketAddr;

use anyhow::{Context, Result};
use axum::{
    Router,
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    http::{Uri, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use clap::Parser;
use rust_embed::RustEmbed;

/// Host an OpenDubOnline game.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Port to serve the game on. Friends join at https://YOUR-IP:PORT.
    #[arg(long, default_value_t = 7878)]
    port: u16,
}

/// The site, built by `npm run build` in web/.
#[derive(RustEmbed)]
#[folder = "../../web/dist"]
struct Site;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "opendub=info,opendub_host=info".into()),
        )
        .init();
    let args = Args::parse();

    let dirs = directories::ProjectDirs::from("com", "dafrancc", "opendub")
        .context("find a folder for the program's data")?;
    let cert = cert::load_or_create(&dirs.data_dir().join("tls"))?;
    let tls = axum_server::tls_rustls::RustlsConfig::from_pem_file(&cert.cert, &cert.key)
        .await
        .context("load the certificate")?;

    let app = Router::new().route("/ws", get(ws)).fallback(site);

    let addr = SocketAddr::from(([0, 0, 0, 0], args.port));
    println!("OpenDubOnline is running.");
    println!("  You:     https://localhost:{}", args.port);
    println!("  Friends: https://YOUR-PUBLIC-IP:{} (forward port {} on your router)", args.port, args.port);
    println!("Friends will see a warning that the connection is not private the first time:");
    println!("they choose Advanced, then Proceed. Press Ctrl-C to stop.");

    let handle = axum_server::Handle::new();
    let shutdown = handle.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        shutdown.graceful_shutdown(Some(std::time::Duration::from_secs(2)));
    });
    axum_server::bind_rustls(addr, tls)
        .handle(handle)
        .serve(app.into_make_service())
        .await
        .with_context(|| format!("serve on port {}", args.port))
}

/// Serves the built site. Paths that are not files get index.html, so the
/// site can have its own routes.
async fn site(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let (path, file) = match Site::get(path) {
        Some(file) if !path.is_empty() => (path, file),
        _ => match Site::get("index.html") {
            Some(file) => ("index.html", file),
            None => return Html(NOT_BUILT).into_response(),
        },
    };
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    ([(header::CONTENT_TYPE, mime.as_ref())], file.data).into_response()
}

const NOT_BUILT: &str = "<!doctype html><title>OpenDubOnline</title>\
    <p>The site has not been built. Run <code>npm install && npm run build</code> \
    in <code>web/</code>, then build the host program again.</p>";

async fn ws(upgrade: WebSocketUpgrade) -> impl IntoResponse {
    upgrade.on_upgrade(player)
}

/// One player's connection. For now it only says hello; the game's messages
/// come later.
async fn player(mut socket: WebSocket) {
    let welcome = serde_json::json!({ "type": "welcome", "version": env!("CARGO_PKG_VERSION") });
    if socket.send(Message::Text(welcome.to_string().into())).await.is_err() {
        return;
    }
    while let Some(Ok(message)) = socket.recv().await {
        if let Message::Close(_) = message {
            break;
        }
    }
}

