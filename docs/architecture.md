# How the code fits together

A map for finding your way around: what each part owns, how they talk, and where
to make common changes. `DESIGN.md` says why things are the way they are; this
says where they are. Each file also starts with a comment saying what it does.

## The big picture

```
 browsers (web/)                          host program (crates/host/)
 ───────────────                          ───────────────────────────
 lib/net.svelte.ts  ── WebSocket /ws ──▶  api.rs  ──▶  game/mod.rs  Game::handle
   net.state  ◀── GameState, whole, on every change ──  Game::update
   net.send(ClientMessage)

 pages/*  ── HTTP /api/... (uploads, ──▶  api.rs  ──▶  Game's public methods
              editor tools, export)                    (game/clips.rs, speech.rs, ...)
```

- **One game per host program.** `game::Game` holds everything that changes:
  players, the phase, the clip library, casting, and the selected dub's takes.
- **State flows one way.** Every change goes through `Game::update`, which sends
  the whole new `GameState` to every browser. Browsers never patch state
  themselves; they send a `ClientMessage` and wait for the new state.
- **Big or slow things use HTTP**: uploading videos and takes, the editor's tools
  (transcribe, find lines, speakers, cut), comparing a take, and exports.
- **Types are shared.** Everything in `crates/host/src/protocol.rs` with
  `#[ts(export)]` is written to `web/src/protocol/*.ts` when `cargo test` runs.
  Change the Rust type, run `cargo test`, and the site sees the change.

## Host program (`crates/host/src`)

| File | What it owns |
|---|---|
| `main.rs` | Starting up: data folder, certificate, the web server, command-line tools |
| `api.rs` | Every route: the WebSocket and the `/api/...` endpoints, each a thin call into `Game` |
| `protocol.rs` | Every type the host and browsers exchange, and the clip manifest |
| `game/mod.rs` | `Game` and its state (`Inner`), players, the message switchboard (`handle`), casting |
| `game/clips.rs` | Importing videos and packages, saving manifests, voice separation, cutting and joining clips |
| `game/dubs.rs` | Dubs (sets of takes) and takes: choosing, making, renaming, deleting; storing and scoring takes |
| `game/speech.rs` | The editor's speech tools: find lines, transcribe, word times, who is talking |
| `game/mix.rs` | Mixing a dub's takes into one sound for watching |
| `game/video.rs` | The downloadable video: who played what, name overrides, caching exports |
| `export/` | Drawing the video extras with ffmpeg and libass: `captions.rs`, `intro.rs`, `credits.rs`, with `ass.rs` (ASS writing, text measuring) and `site.rs` (colours, credit, QR code) |
| `media.rs` | Every ffmpeg command: converting, mixing, cutting, joining, plain exports |
| `score.rs` | Loudness envelopes: scoring takes, levelling them, finding speech |
| `separate.rs` | Voice separation (MDX-Net on ONNX Runtime) |
| `transcribe/` | Whisper on candle: `mod.rs` (models, decoding, word timing), `tokens.rs`, `network.rs` |
| `speakers.rs` | Voiceprints, and grouping lines by voice |
| `layout.rs` | Where files go in the data folder, and moving older layouts there |
| `library.rs` | Reading clips from disk, and `.odub` packages |
| `sound.rs` | FLAC files, and saving space at start |
| `cert.rs` | The self-signed HTTPS certificate |

Locks: `Game` keeps its state behind one mutex (never held across an `await`).
Slow jobs (separation, transcription) take the `heavy` lock so only one runs at a
time; exports take `exporting`.

## Site (`web/src`)

| Path | What it owns |
|---|---|
| `App.svelte` | Which page shows, from the game's phase |
| `lib/net.svelte.ts` | The WebSocket: `net.state` (the latest `GameState`), `net.send`, errors, the clock offset |
| `lib/audio.ts` | Microphone, recording (AudioWorklet), calibration, WAV encoding |
| `lib/player.ts` | Playing a clip's sound in step with its video |
| `lib/clip.svelte.ts` | A clip's audio tracks and line timing (lead-in, run-out) |
| `lib/format.ts`, `lib/motion.ts` | Small helpers: times, ids, colours; motion that respects "reduce motion" |
| `pages/Join.svelte`, `pages/Calibrate.svelte` | Joining; the sound delay check |
| `pages/lobby/` | The lobby (`Lobby.svelte`), the host's clip library, saved dubs |
| `pages/record/` | Recording takes (`Record.svelte`), its countdown and loudness drawing |
| `pages/watch/` | Watching together (`Watch.svelte`) and `export/`, the download panel, a section per extra |
| `pages/editor/` | The clip editor. `session.svelte.ts` holds its state and every action; `keys.ts` the shortcuts; the `.svelte` files only show the session |
| `components/` | Pieces several pages use: avatars, captions, the scrub bar, scores, steps, full screen |
| `protocol/` | Written by `cargo test` from `protocol.rs`: do not edit by hand |
| `app.css` | The site's colours and shared styles |

## Where to change things

| To change | Look in |
|---|---|
| A message a browser sends | `ClientMessage` in `protocol.rs`, then `Game::handle` in `game/mod.rs` |
| What every browser knows | `GameState` in `protocol.rs`, set in `Game::update` or the method that changes it |
| How takes are stored or scored | `game/dubs.rs` (`add_take`), `score.rs` |
| How a dub sounds when watched | `game/mix.rs`, `media.rs` (`mix`) |
| The downloaded video's extras | `export/`, and `pages/watch/export/` for the panel |
| An editor tool | `pages/editor/session.svelte.ts` (and `game/speech.rs` or `game/clips.rs` if the host helps) |
| A keyboard shortcut | `pages/editor/keys.ts` (both the table and `plainKey`) |
| Where files are kept | `layout.rs` (and its README text) |

## Checking a change

- `cd web && npm run check && npm run build`, then `cargo build --release` (the site
  is built into the program).
- `cargo test` (also writes `web/src/protocol`) and `cargo clippy`.
- `tools/e2e/run.mjs` plays a whole game with two browsers; `tools/e2e/editor.mjs`
  tests the editor. See the README for how to run them.
