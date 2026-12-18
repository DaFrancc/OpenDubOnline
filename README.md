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
- Isolate the voices from the music and effects (downloads a 64 MB model the first
  time), so takes replace only the voices.
- Transcribe a clip: the lines are written out for you, split into sentences, with
  grunts and other wordless sounds as "(sound)" lines. Uses OpenAI's Whisper, in a
  size you choose (150 MB to 3 GB, downloaded the first time it is used). It also works
  out who is talking and gives each voice its own character (WeSpeaker's voiceprints,
  26 MB); "Merge into…" joins two characters that turn out to be one person.
- Edit a clip: characters with pictures cropped from the video, lines with text and
  times, cuts between shots. Lines can be dragged on a waveform timeline (or a bigger
  one across the page, with a row per character to drag lines between), split at a word
  (the program finds when each word is spoken), merged, and given to characters with
  the number keys; there is undo, and shortcuts like other video editors (J K L,
  I/O, S or Ctrl B to split, ↑ ↓ between lines; press ? in the editor for the list).
- Cut a clip: trim it, split it in two, or copy a part into a new clip; join clips
  into one. Lines, cuts and characters come along.
- Players join with a name, do a ten-second sound check so their voice lines up, and
  pick characters; the host can drag players onto characters.
- Record lines against the clip with a film-leader countdown and a little timeline of
  the line's lead-in, the line and its run-out (each player sets how long those are);
  choose to hear everything, all but your character, or nothing while recording. Hear
  takes back, retake, and get a score out of 100 for each.
- Watch the result together: it starts at the same moment on every screen, the
  host plays, pauses and seeks for everyone, and each player's average
  score is shown. Subtitles, full screen, and download it as a video.
- Extras for the downloaded video, each optional:
  - Subtitles drawn on the picture. You choose the name before each line (character,
    player, both or none), a dark box or an outline, the size, top or bottom, and
    whether lines rise in, fade or just cut. A line gives way to the next one rather
    than stacking, unless the two are said together.
  - An opening card in the site's style saying who plays which character, over a
    blurred frame or plain dark, with a preview. It can fade to black before the clip
    or cross-fade into its start, for as long as you like.
  - Rolling end credits as films have them: white on black, the title, the cast in
    two columns, your own text above and below, and a speed setting.
  - A credit for OpenDubOnline with a link and QR code to this page on the card and
    in the credits. It is on unless you turn it off.
  - A new title, character names and "played by" names for the video, without
    changing the clip or the dub.
- Everything the host keeps is in plain folders you can look through and edit: each
  clip in a folder named after it, its dubs inside it, and each take named after its
  line ("03 Omni-Man - Listen to me Mark [id].flac"). A README.txt in the data folder
  explains it. Sound is kept as FLAC (lossless, half the size of WAV); older WAVs are
  converted, and leftover files removed, when the host program starts.
- Every dub is saved. Start a new dub from scratch, add to an old one, or make a new
  one that keeps some characters' takes and redoes the others; watch, rename or
  delete old dubs. Remove a single take to give a line its original voice back.
- Export clips to share as `.odub` files, and open shared ones (drop them on the clip
  list, like videos).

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

1. **Import** a video in the lobby (Import video, or drop it on Your clips), then
   **Edit** it: press **Transcribe** to have the lines written out (this isolates the
   voices first), name the characters and give each line to one (select a line, then
   click a name or press 1, 2, 3…), take their pictures from the video (📷 Use frame),
   and fix any words. Save.
2. **Play this clip.** Players pick a character each (or the host casts them), and do
   the **Sound check** with their headphones on.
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

`tools/e2e/editor.mjs` tests the editor in one browser on any video: transcribing,
splitting a line at a word, undo, merging, dragging on the timeline, cutting a new
clip and joining clips.

`opendub transcribe MODEL_FOLDER VOICES_16K.wav` (hidden) prints what a speech model
hears in a 16 kHz mono WAV, with each word's time.

## Layout of the repository

`docs/architecture.md` explains how the parts fit together and where to make
common changes. `docs/battle-mode.md` is the plan for a team battle mode (not built yet).

| Path | What |
|---|---|
| `crates/host` | `opendub`, the host program (Rust) |
| `crates/host/src/game/` | The game: players, phases, clips, dubs and takes, mixing, the speech tools |
| `crates/host/src/api.rs` | The WebSocket and HTTP routes |
| `crates/host/src/protocol.rs` | Everything the host and the site say to each other |
| `crates/host/src/export/` | Videos with extras: subtitles, intro card and credits |
| `crates/host/src/transcribe/` | Speech to text and word times (Whisper on candle) |
| `crates/host/src/media.rs` | ffmpeg: converting, mixing, cutting, export |
| `crates/host/src/separate.rs` | Voice separation (MDX-Net on ONNX Runtime) |
| `crates/host/src/score.rs` | Scoring takes, levelling them, finding speech |
| `crates/host/src/speakers.rs` | Who is talking: voiceprints and grouping lines by voice |
| `crates/host/src/layout.rs`, `library.rs`, `sound.rs` | Files on disk: where they go, clips and packages, FLAC |
| `crates/host/assets/fonts` | Inter, for the extras (SIL Open Font License) |
| `web/` | The site every player uses (TypeScript, Svelte, Vite) |
| `web/src/pages/` | A folder per page: lobby, record, watch (with the download panel), editor |
| `web/src/components/` | Pieces several pages share |
| `web/src/lib/` | The connection to the host, audio, playback |
| `tools/` | The test clip maker and the end-to-end test |
