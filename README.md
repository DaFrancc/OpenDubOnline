# OpenDubOnline

Dub over video clips with your friends. One person runs the host program; everyone,
the host included, plays in their browser. Each player records their lines on their
own machine, and the host program puts the takes together into the finished dub.

The plan and how it works are in [`DESIGN.md`](DESIGN.md).

## Status

A first playable version. Everything in the design's milestones is built and passes
an end-to-end test with two browsers (see [Testing](#testing)), but nobody has played
it on real hardware yet: real microphones and headphones, Firefox, Safari, phones,
Windows and macOS are all untried.

- Import any video ffmpeg reads; it is converted for every browser.
- Separate the voices from the music and effects (downloads a 64 MB model the first
  time), so takes replace only the voices.
- Edit a clip: characters with pictures from the video, lines with text and times,
  cuts between shots, and finding the speech automatically.
- Players join with a name, calibrate their microphone delay, and pick characters.
- Record lines against the clip with a countdown, hear them back, retake, and see how
  well each matches the original.
- Watch the result together, in step, with subtitles, and download it as a video.
- Save and open clips as `.odub` packages.

## Run it

You need Rust (1.88 or later), Node.js (22 or later) and ffmpeg. ffmpeg can be on
your PATH, or `ffmpeg` and `ffprobe` can sit beside the `opendub` program.

```sh
cd web
npm install
npm run build
cd ..
cargo run --release
```

Open https://localhost:7878. To let friends in, forward port 7878 on your router and
send them `https://YOUR-PUBLIC-IP:7878`. Their browser warns that the connection is
not private the first time, because the certificate is the host program's own: they
choose **Advanced**, then **Proceed**. Change the port with `--port`, and where clips
and takes are kept with `--data` (by default the usual place for program data, on
Linux `~/.local/share/opendub`).

Whoever opens the game on the host's own machine is the host: they import and edit
clips, cast characters, and start and stop each round.

## How a game goes

1. **Import** a video in the lobby (Clips, then Import video). **Separate voices** if
   it has sound, then **Edit** it: add characters, take their pictures from the
   video, and mark their lines (or press Find lines automatically). Save.
2. **Choose** the clip. Players pick a character each (or the host casts them), and
   press **Calibrate** in the corner with their headphones on.
3. **Start recording.** Everyone records their own lines. Characters nobody plays
   keep their original voice.
4. **Finish and watch.** The host plays the dub for everyone, and anyone can download
   it.

## Development

`npm run dev` in `web/` serves the site with live reload at http://localhost:5173 and
forwards the game's connection to a host program running on port 7878 (everyone
connecting through it counts as the host). The site is built into the host program,
so run `npm run build` before `cargo build` to ship changes.

```sh
cargo test --release         # Rust tests; also writes web/src/protocol from the Rust types
cargo clippy --all-targets   # Rust lints
cd web && npm run check      # TypeScript and Svelte checks
```

Change a message type in `crates/host/src/protocol.rs`, then run `cargo test` to
update its TypeScript in `web/src/protocol/`.

`python3 tools/make_test_clip.py OUT` makes a 20-second test clip with two speaking
characters over music, and the true voices and line times beside it.

### Testing

`tools/e2e/run.mjs` plays a whole game in two headless browsers, a host and a friend,
each with a virtual sound card whose microphone hears what the browser plays. It
checks calibration, import, separation, editing, casting, that takes line up with
the clip (within 30 ms), that host and friend watch in step, export and packages. It
needs Linux with PulseAudio, espeak-ng and Playwright; the comments at its top say
how to set up.

## Layout of the repository

| Path | What |
|---|---|
| `crates/host` | `opendub`, the host program (Rust) |
| `crates/host/src/game.rs` | The game: players, phases, clips, takes, jobs |
| `crates/host/src/api.rs` | The WebSocket and HTTP routes |
| `crates/host/src/media.rs` | ffmpeg: converting, mixing, export |
| `crates/host/src/separate.rs` | Voice separation (MDX-Net on ONNX Runtime) |
| `crates/host/src/score.rs` | Scoring takes, levelling them, finding speech |
| `crates/host/src/library.rs` | Clips on disk and `.odub` packages |
| `web/` | The site every player uses (TypeScript, Svelte, Vite) |
| `web/src/lib/audio.ts` | Microphone, recording and calibration |
| `web/src/lib/player.ts` | Playing a clip's sound in step with its video |
| `tools/` | The test clip maker and the end-to-end test |
