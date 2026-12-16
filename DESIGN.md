# OpenDubOnline: Design

Dub over video clips with friends over the internet. One person hosts; friends join
from a link, Jackbox style. Voice chat is not part of the game: people talk on Discord.

## Decisions

- **The host runs a program; everyone plays in a browser.** The host program serves the
  game and does the heavy work on the host's machine. Players, the host included, use
  the website it serves. There is no public server.
- **Friends connect straight to the host.** For now the host forwards a port on their
  router and friends open `https://HOST-IP:PORT`.
- **HTTPS with a self-signed certificate.** Browsers only allow the microphone on HTTPS
  pages (or localhost). The host program makes its own certificate and keeps it.
  Friends click through the browser's warning once.
- **Recording happens on each player's machine.** A take never travels through a call.
  The browser records raw audio and sends the whole take to the host program.
- **Playback happens in each browser.** Everyone already has the video from recording,
  so after a round the host program sends one mixed audio track and the browsers play
  the video with it. The host keeps everyone roughly in step. Nobody streams a window.
- **Languages:** Rust for the host program, TypeScript with Svelte for the site.

## Parts

### Host program (`crates/host`, Rust)

| Job | How |
|---|---|
| Web server, game messages | axum and tokio; one WebSocket per player |
| HTTPS | rustls (through axum-server), certificate from rcgen |
| Serving the site | rust-embed: the built site is inside the program, so it is one file |
| Converting video, mixing, export | ffmpeg, shipped beside the program and run as a command |
| Separating voices from music and effects | A Demucs model on ONNX Runtime (the `ort` crate); once per clip, when it is imported |
| Waveform-matching score | Loudness and pitch envelopes compared by dynamic time warping (rustfft) |
| Clip packages | serde and zip |
| Message types shared with the site | ts-rs generates the TypeScript from the Rust types |

### Site (`web/`, TypeScript and Svelte)

| Job | How |
|---|---|
| Recording | getUserMedia with echo cancellation, noise suppression and auto gain off; an AudioWorklet captures raw PCM with a known start time (MediaRecorder compresses and does not say exactly when it started) |
| Playback | `<video>` plus Web Audio for the mixed track |
| Subtitles | WebVTT, which browsers show natively |
| Waveforms | Canvas |

## Clip packages (`.odub`)

A zip that any part of the project can read:

- `manifest.json`: title, characters (name, colour, still), lines (character, start and
  end time, text), cuts, and which tracks are present.
- `video.mp4`: H.264 and AAC, so every browser plays it. Converted on import.
- `background.opus`: music and effects with the original voices removed.
- `voices/<character>.opus`: each character's original voice, for reference and scoring.
- `stills/`: pictures of the characters.
- `subtitles.vtt`: optional.

A video with no audio track still works: the host program warns, and there is no
background track, reference voices or scoring.

## How a game goes

1. **Import.** The host gives the program a video. It converts the video and separates
   the voices from the background. The host marks characters, lines and cuts in the
   browser, or opens a ready-made `.odub`.
2. **Lobby.** Friends open the link and pick names. Each picks a character, or the host
   assigns them.
3. **Calibrate.** Each player taps along to a beat with headphones on. This measures
   the delay between their speakers and microphone, so their takes line up with the
   video. Bluetooth headphones can add 150 to 300 ms; the measurement covers it.
4. **Record.** Each player watches the clip on their own machine and records their
   lines. Headphones are required, or the microphone picks up the clip. Players can
   hear the original voice as a guide and retake a line. Takes go to the host program
   as WAV.
5. **Score (optional).** The host program compares each take with the original line.
6. **Watch.** The host program mixes the background with every take and sends the mix
   out. Everyone watches together in their browser.
7. **Export.** The host program saves the finished dub as a video file.

Players never hear each other while recording. Over the internet that delay would
throw off everyone's timing, so they record against the clip alone and hear the
result together afterwards.

## Milestones

1. **Skeleton.** The host program serves the site over HTTPS, and the page connects
   back and checks the microphone. *Done.*
2. **Lobby.** Players join with a name; everyone sees who is in.
3. **One clip, one player.** Import a video (ffmpeg conversion), play it in the
   browser, record a take with the AudioWorklet, send it to the host, play it back over
   the video.
4. **Calibration.** The tap test and the offset applied to takes.
5. **Several players and characters.** The `.odub` manifest, characters, lines and
   assignments; the mixed track; watching together in step.
6. **Voice separation.** Demucs on ONNX Runtime at import; background and reference
   voices in the package.
7. **Clip editor.** Characters, stills, lines, cuts and subtitles marked in the browser.
8. **Scoring and export.**

## Later

- A window or tray icon for the host program (Tauri).
- Hosting without forwarding a port.
- A certificate without the warning, for hosts with their own domain.
