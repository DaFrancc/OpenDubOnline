//! The OpenDubOnline host program: serves the game to every player's browser,
//! the host's included, and does the heavy work (video conversion, voice
//! separation, scoring and mixing) on this machine.

mod api;
mod cert;
mod export;
mod game;
mod layout;
mod library;
mod media;
mod protocol;
mod score;
mod separate;
mod sound;
mod speakers;
mod transcribe;
mod whisper_model;

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result};
use axum::{
    http::{Uri, header},
    response::{Html, IntoResponse, Response},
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
    /// Folder for clips, takes and settings. Defaults to the usual place for
    /// program data on this system.
    #[arg(long, env = "OPENDUB_DATA")]
    data: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Split a 44.1 kHz stereo WAV into voices and background (for testing).
    #[command(hide = true)]
    Separate { model: PathBuf, input: PathBuf, out_dir: PathBuf },
    /// Print the speech in a 16 kHz mono WAV as text (for testing).
    #[command(hide = true)]
    Transcribe { model_dir: PathBuf, input: PathBuf },
    /// Group spans of a 16 kHz mono WAV by voice, "start-end,..." (for testing).
    #[command(hide = true)]
    Speakers { model: PathBuf, input: PathBuf, spans: String },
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
    if let Some(Command::Separate { model, input, out_dir }) = args.command {
        return separate_files(&model, &input, &out_dir);
    }
    if let Some(Command::Speakers { model, input, spans }) = args.command {
        let audio = score::Audio::read(&input)?;
        let spans: Vec<(f64, f64)> = spans
            .split(',')
            .filter_map(|s| s.split_once('-'))
            .map(|(a, b)| Ok((a.trim().parse()?, b.trim().parse()?)))
            .collect::<Result<_, std::num::ParseFloatError>>()?;
        let mut voices = speakers::Voiceprints::load(&model)?;
        let started = std::time::Instant::now();
        let mut prints = Vec::new();
        for &(a, b) in &spans {
            let (a, b) = ((a * 16000.0) as usize, ((b * 16000.0) as usize).min(audio.samples.len()));
            prints.push(voices.voiceprint(&audio.samples[a.min(b)..b])?);
        }
        let groups = voices.group(&audio.samples, &spans, None)?;
        for (i, (&(a, b), g)) in spans.iter().zip(&groups).enumerate() {
            let row: Vec<String> = prints
                .iter()
                .map(|p| format!("{:5.2}", p.iter().zip(&prints[i]).map(|(x, y)| x * y).sum::<f32>()))
                .collect();
            println!("{a:6.2}-{b:6.2}  voice {g}  {}", row.join(" "));
        }
        eprintln!("took {:.1} s", started.elapsed().as_secs_f64());
        return Ok(());
    }
    if let Some(Command::Transcribe { model_dir, input }) = args.command {
        let audio = score::Audio::read(&input)?;
        let windows: Vec<_> = score::find_speech(&audio)
            .into_iter()
            .map(|s| transcribe::Window { start: s.start, end: s.end, split: true })
            .collect();
        let started = std::time::Instant::now();
        let mut transcriber = transcribe::Transcriber::load(&model_dir)?;
        let heard = transcribe::transcribe_windows(&mut transcriber, &audio.samples, &windows, |_| {})?;
        for (w, h) in windows.iter().zip(&heard) {
            if h.is_empty() {
                println!("{:6.2} {:6.2}  (no words)", w.start, w.end);
            }
        }
        for h in heard.iter().flatten() {
            println!("{:6.2} {:6.2}  {}", h.start, h.end, h.text);
            let from = (h.start - 0.3).max(0.0);
            let (a, b) = ((from * 16000.0) as usize, ((h.end + 0.3) * 16000.0) as usize);
            let words = transcriber.word_times(&audio.samples[a..b.min(audio.samples.len())], &h.text)?;
            let words: Vec<String> =
                words.iter().map(|w| format!("{}@{:.2}-{:.2}", w.text, from + w.start, from + w.end)).collect();
            println!("        {}", words.join(" "));
        }
        eprintln!("took {:.1} s", started.elapsed().as_secs_f64());
        return Ok(());
    }

    let data = match args.data {
        Some(dir) => dir,
        None => directories::ProjectDirs::from("com", "dafrancc", "opendub")
            .context("find a folder for the program's data")?
            .data_dir()
            .to_path_buf(),
    };
    let cert = cert::load_or_create(&data.join("tls"))?;
    let tls = axum_server::tls_rustls::RustlsConfig::from_pem_file(&cert.cert, &cert.key)
        .await
        .context("load the certificate")?;
    let paths = game::Paths::new(&data)?;
    layout::tidy(&data);
    let (files, saved) = sound::squeeze(&data);
    if files > 0 {
        println!("Tidied {files} files, freeing {:.0} MB.", saved as f64 / 1e6);
    }
    let game = game::Game::new(paths)?;
    let app = api::router(game).fallback(site);

    let addr = SocketAddr::from(([0, 0, 0, 0], args.port));
    println!("OpenDubOnline is running.");
    println!("  You:     https://localhost:{}", args.port);
    println!("  Friends: https://YOUR-PUBLIC-IP:{} (forward port {} on your router)", args.port, args.port);
    println!("Friends will see a warning that the connection is not private the first time:");
    println!("they choose Advanced, then Proceed. Press Ctrl-C to stop.");
    println!("Clips and takes are kept in {}", data.display());

    let handle = axum_server::Handle::new();
    let shutdown = handle.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        shutdown.graceful_shutdown(Some(std::time::Duration::from_secs(2)));
    });
    axum_server::bind_rustls(addr, tls)
        .handle(handle)
        .serve(app.into_make_service_with_connect_info::<SocketAddr>())
        .await
        .with_context(|| format!("serve on port {}", args.port))
}

fn separate_files(model: &std::path::Path, input: &std::path::Path, out_dir: &std::path::Path) -> Result<()> {
    let mix = separate::read_stereo(input)?;
    let mut separator = separate::Separator::load(model)?;
    let started = std::time::Instant::now();
    let (voices, rest) = separator.separate(&mix, |p| eprint!("\r{:.0}%", p * 100.0))?;
    eprintln!("\nseparated in {:.1}s", started.elapsed().as_secs_f32());
    std::fs::create_dir_all(out_dir)?;
    separate::write_stereo(&out_dir.join("voices.wav"), &voices)?;
    separate::write_stereo(&out_dir.join("background.wav"), &rest)?;
    Ok(())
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
