# OpenDubOnline: Design

Dub over video clips with friends over the internet. One person hosts; friends join
from a link, Jackbox style. Voice chat is not part of the game: people talk on Discord.

## Decisions

- **The host runs a program; everyone plays in a browser.** The host program serves the
  game and does the heavy work on the host's machine. Players, the host included, use
  the website it serves. There is no public server. Whoever connects from the host's
  own machine (a loopback address) is the host.
- **Friends connect straight to the host.** For now the host forwards a port on their
  router and friends open `https://HOST-IP:PORT`.
- **HTTPS with a self-signed certificate.** Browsers only allow the microphone on HTTPS
  pages (or localhost). The host program makes its own certificate and keeps it.
  Friends click through the browser's warning once.
- **Recording happens on each player's machine.** A take never travels through a call.
  The browser records raw audio and sends the whole take to the host program.
- **Playback happens in each browser.** Everyone already has the video from recording,
  so after a round the host program sends one mixed audio track and the browsers play
  the video with it, kept in step by the host's clock. Nobody streams a window.
- **Languages:** Rust for the host program, TypeScript with Svelte for the site.

## Parts

### Host program (`crates/host`, Rust)

| Job | How |
|---|---|
| Web server, game messages | axum and tokio; one WebSocket per player, carrying the whole game state whenever it changes |
| HTTPS | rustls (through axum-server), certificate from rcgen |
| Serving the site | rust-embed: the built site is inside the program, so it is one file |
| Converting video, mixing, export | ffmpeg, on the PATH or beside the program, run as a command |
| Separating voices from music and effects | An MDX-Net model (Kim Vocal 2, from Ultimate Vocal Remover) on ONNX Runtime (the `ort` crate); once per clip, on request. The model (64 MB) is downloaded from UVR's GitHub releases the first time and checked against its SHA-256 |
| Scoring and levelling takes, finding speech | Loudness envelopes, 100 values a second |
| Transcribing, timing words | OpenAI's Whisper on candle (pure Rust), see below |
| Cutting and joining clips | ffmpeg, encoding the picture again so cuts are exact to the frame |
| Clip packages | serde and zip |
| Message types shared with the site | ts-rs writes TypeScript from the Rust types during `cargo test` |

Separation runs on the CPU at about twice real time on four cores (a 20-second clip
takes 10 seconds). On the test clip it raised the voices' signal-to-distortion ratio
from 1 dB (the mix itself) to 10 dB.

### Transcription

The host transcribes a clip on request, in the editor:

1. The voices are separated from the music first, if they are not yet: on the test
   scene Whisper heard every line right from the separated voices, and got several
   wrong from the mix.
2. The speech is found from the voices' loudness, and each stretch is transcribed on
   its own (greedy decoding with Whisper's timestamps, so a stretch with several
   sentences becomes several lines). Lines the user already placed but left empty are
   transcribed as they are; lines with text are left alone.
3. Each sentence is timed again from its words: Whisper's cross-attention, on the
   "alignment heads" OpenAI lists for each model, shows which part of the audio each
   word comes from, and a shortest path through it (dynamic time warping) gives each
   word's start. This is how OpenAI's `word_timestamps` works. On the test clip words
   start within about 50 ms of the true time.
4. Quieter voice sounds that are not speech (grunts, gasps, screams) become lines
   reading "(sound)": on separated voices any sound is someone's voice.

Splitting a line at a word uses step 3 on the line's current text, so it works for
text the user typed or corrected too.

The models are OpenAI's, from their Hugging Face repositories, pinned to a revision
and checked by SHA-256: tiny (150 MB), base (290 MB), small (970 MB, the default),
large-v3-turbo (1.6 GB) and medium (3 GB). Each downloads the first time it is
chosen. On four CPU cores, small transcribes a 76-second scene in about 80 seconds;
turbo is about four times slower there, and pays off on a strong CPU or for other
languages. The host keeps one model loaded.

candle's Whisper does not expose the attention, so `transcribe/network.rs` is a copy of
candle's model with that one change.

Whisper writes words but cannot tell voices apart, so who is talking is a second step
(`speakers.rs`). Each line's voice becomes a 256-number voiceprint from WeSpeaker's
ResNet34 (trained on VoxCeleb, CC BY 4.0, 26 MB, run with ONNX Runtime on Kaldi-style
filter banks). Lines of a second or more are grouped by average linkage on cosine
likeness, merging while groups are at least 0.25 alike; shorter lines then join the
group they sound most like. On the test clip one voice's lines are 0.78 alike and the
two voices 0.17; on a real scene a calm speaker's lines were 0.4 to 0.8 alike, a
crying one's 0.28 to 0.41, and the two speakers about 0.1. The editor can be told how
many people talk instead, and the biggest groups keep the characters most of their
lines already have.

### Site (`web/`, TypeScript and Svelte)

| Job | How |
|---|---|
| Recording | getUserMedia with echo cancellation, noise suppression and auto gain off; an AudioWorklet captures raw PCM with the audio clock's frame number, so each take's start is known exactly |
| Playback while recording | Web Audio on the same AudioContext as the recorder: the background and voice tracks scheduled at a known time, the video (muted) kept in step with what is heard |
| Watching together | The mix on Web Audio, started so that once heard it is where the host's clock says; the clock offset comes from ping round trips |
| Subtitles | Drawn over the video from the manifest's lines, with the character's colour and picture (the export carries them as a subtitle track) |
| Waveforms | Canvas: the original line's loudness and the take's |

Two audiences. Players are laypeople: their screens (join, lobby, recording, watching)
use plain words, show one clear next step, and turn numbers into words ("Spot on!"
rather than 87%, "Sound check" rather than a delay in milliseconds). The host, who
edits clips, can be assumed to know a video editor, so the editor works like one:
viewer, toolbar, waveform timeline, a list of lines where only the selected one opens,
in and out points, and the usual shortcuts (J K L, I O, S or Ctrl B, ↑ ↓).

## Clip packages (`.odub`)

A zip that any part of the project can read:

- `manifest.json`: title, characters (id, name, colour, still), lines (id, character,
  start and end time, text), cuts, and whether the clip has sound and separated voices.
- `video.mp4`: H.264 and AAC, so every browser plays it. Converted on import.
- `audio.m4a`: the clip's sound alone.
- `background.m4a`: music and effects with the voices removed (when separated).
- `voices.m4a`: the voices alone (when separated), for reference and scoring.
- `poster.jpg`: a frame for the clip list.
- `stills/`: pictures of the characters.
- `subtitles.vtt`: the lines, for other players.

AAC rather than Opus, because every browser (Safari too) decodes it. Opening a
package makes the FLAC files the host program works with.

## The host's files

Kept so a person can find and change them (the data folder's README.txt says the same):

- `clips/NAME/`: one folder per clip, named after its title: `manifest.json`,
  `video.mp4`, `audio.m4a`, `poster.jpg`, `stills/`, and the sound the host program
  works with as 44.1 kHz stereo FLAC (`original.flac`, and `voices.flac` and
  `background.flac` once separated, with `.m4a` copies for browsers).
- `clips/NAME/dubs/NAME/`: one folder per dub: `dub.json` (name, date), `mix.m4a`,
  and `takes/`, a FLAC and a JSON per line named like
  `03 Omni-Man - Listen to me Mark [LINE-ID].flac`. The id in brackets is how the
  program finds a take; the rest is for people. The JSON says who recorded it, where
  it starts, its level and score, and the line's character and words.
- `models/` (downloaded models) and `uploads/` (emptied at start).

Folder and take names follow the names in the app each time the host program
starts; older layouts (dubs under `session/`, random folder names, WAVs) are put
right then too. FLAC is lossless at about half the size of WAV. Files that are made
again on demand (downloaded videos, part-written files, old 16 kHz copies for the
speech model) are removed at start.

A video with no sound still works: the lobby says so, and there is no background,
guide or scoring. Takes go over silence.

## How a game goes

1. **Import.** The host gives the program a video. It converts it, and on request
   separates the voices from the background. The host marks characters, lines and cuts
   in the editor (Find lines proposes a line for each stretch of speech), or opens a
   ready-made `.odub`.
2. **Lobby.** Friends open the link and pick names. Each picks a character, or the host
   casts them. Characters nobody plays keep their original voice. The host picks the
   dub to record into: a new one, a saved one to add to, or a new one that starts
   with some characters' takes from a saved one ("Redo some characters"). Each dub is
   a folder (see [The host's files](#the-hosts-files)). Dubs are kept until deleted; one nobody recorded in is not. A mix is reused while no
   take or line has changed since.
3. **Calibrate.** Each player says "ta" with eight beeps, headphones on. The median
   delay from beep to voice is the time from sound out to microphone in, plus how the
   player times things; takes are moved back by it. Saved in the browser. The sound
   check and takes use one microphone connection, because each connection's buffer
   differs by a few hundredths of a second. The output delay the browser reports is averaged
   during the sound check and during each take, and a take is moved by the
   difference too: the system adds buffering when the computer falls behind.
4. **Record.** Each player plays their lines' scenes on their own machine and records
   over them, with a countdown into each line. Playing starts a lead-in before the
   line (3 s unless the player picks another) and runs on after it (1 s unless
   picked); both are kept in the player's browser. While recording, the
   player hears the background and the other characters' original voices; their own
   is taken out (or, without separation, turned down), unless they ask to hear it.
   Takes go to the host program as WAV with the clip time of their first sample;
   it keeps them as FLAC.
   Headphones are needed, or the microphone hears the clip.
5. **Score.** The host program compares each take's loudness envelope with the
   original line's (correlation at the best shift within 0.3 s, less a little for
   being early or late), and levels the take to the original's loudness.
6. **Watch.** The host program mixes: the background, the original voices except under
   recorded lines, and each take, kept from 0.35 s before its line to 0.8 s after with
   short fades. Everyone watches together; the host plays, pauses and seeks. Playing or
   jumping sets the shared start time half a second ahead, so every browser
   schedules its sound for that same moment.
7. **Export.** The dub as a video with the lines as a subtitle track. Optional
   extras, each drawn by ffmpeg's libass from an ASS file the host program writes,
   in the Inter fonts that come with it. Subtitles on the picture: one rounded box per
   line with a stripe in the character's colour, or outlined text; each line moves
   up into place and fades in, then sinks and fades. A line that is still showing
   when the next starts leaves at once so the new one takes its place, unless the
   two overlap by more than 0.3 s; then they stack. The opening card copies the
   site's panels (colours, rounded corners, ringed avatars) over a blurred still or
   plain dark, and either fades to black or cross-fades (ffmpeg's xfade and
   acrossfade) into the clip. End credits are the usual kind: centred text, the cast
   as right-aligned character and left-aligned bold name, rolling up a black screen
   at a tenth of the screen's height a second times the chosen speed. The site
   credit (on by default) adds the project's link and a QR code for it, drawn as
   ASS vector shapes from the qrcode crate. Title, character and player names can be
   replaced for one export; the replacements are kept in the browser per clip. With any
   extra the whole video is encoded again; the latest such video is kept until the
   next one or the next start, so downloading it again is instant.

Players never hear each other while recording. Over the internet that delay would
throw off everyone's timing, so they record against the clip alone and hear the
result together afterwards.

## Milestones

1. **Skeleton.** The host program serves the site over HTTPS, and the page connects
   back and checks the microphone. *Done.*
2. **Lobby.** Players join with a name; everyone sees who is in. *Done.*
3. **One clip, one player.** Import, play, record, send, play back. *Done.*
4. **Calibration.** *Done.*
5. **Several players and characters.** Manifest, casting, mixing, watching in step. *Done.*
6. **Voice separation.** *Done.*
7. **Clip editor.** *Done.*
8. **Scoring and export.** *Done.*
9. **Transcription and better editing.** Transcribing with a choice of model, word
   times, splitting lines at a word, a waveform timeline with dragging, undo, keys,
   cutting and joining clips. *Done.*
10. **Friendlier interface.** Plain words and guidance for players; an editor laid
    out like a video editor, with rarer tools tucked away. *Done.*
11. **Who is talking, and casting by hand.** Voices told apart into characters,
    merging characters, cropped pictures, a big timeline with a lane per character,
    and dragging players onto characters in the lobby. *Done.*

All tested end to end in headless Chromium on Linux, with virtual sound cards whose
microphones hear what the browser plays (`tools/e2e/run.mjs`): takes line up with the
clip within 10 to 20 ms, and two players watching stay within 20 to 60 ms of each
other.

## Not tried yet

- Real microphones, headphones and voices; Firefox, Safari and phones; Windows and
  macOS builds. Only Chromium on Linux has run it.
- How calibration feels with a person instead of a loopback.
- Long clips: everything loads a clip's sound whole, which is fine for a few minutes.
- Transcribing other languages: the models are multilingual and detect the language,
  but only English has been tried.
- Telling apart voices that sound alike, people talking over each other, and scenes
  with many speakers: only two-person scenes have been tried.

## Later

- A window or tray icon for the host program (Tauri), and ffmpeg shipped with it.
- Hosting without forwarding a port.
- A certificate without the warning, for hosts with their own domain.
- Hearing friends' takes of the other characters while recording, instead of the
  original voices.
- Separation and transcription on the GPU.
- Telling speakers apart when transcribing, so lines come with a character already.
