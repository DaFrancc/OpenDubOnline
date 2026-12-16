#!/usr/bin/env python3
"""Make a short test clip with two speaking characters over background music.

Writes, into the output folder:
  test-clip.mp4         the clip: a test pattern with captions, voices and music
  test-clip-voices.wav  the voices alone (what voice separation should find)
  test-clip-music.wav   the music alone
  test-clip-lines.json  the characters and lines, with their times

Needs ffmpeg and espeak-ng. Usage: make_test_clip.py [OUTPUT_FOLDER]
"""

import json
import math
import struct
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

RATE = 44100
LENGTH = 20.0
FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"

CHARACTERS = [
    {"id": "alice", "name": "Alice", "color": "#e0569b", "voice": "en-us+f3"},
    {"id": "bob", "name": "Bob", "color": "#3f8fe0", "voice": "en-gb+m3"},
]
LINES = [
    ("alice", 2.0, "Did you hear that noise outside?"),
    ("bob", 5.5, "It's probably just the wind. Go back to sleep."),
    ("alice", 10.0, "The wind doesn't knock three times."),
    ("bob", 14.0, "Okay. Now I'm scared too."),
]


def speak(text, voice, path):
    subprocess.run(["espeak-ng", "-v", voice, "-s", "150", "-w", str(path), text], check=True)
    out = path.with_suffix(".44k.wav")
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(path), "-ar", str(RATE), "-ac", "1", str(out)], check=True)
    return read_wav(out)


def read_wav(path):
    with wave.open(str(path)) as w:
        frames = w.readframes(w.getnframes())
    return [s / 32768 for s in struct.unpack(f"<{len(frames) // 2}h", frames)]


def write_wav(path, samples):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<h", max(-32767, min(32767, int(s * 32767)))) for s in samples))


def music(n):
    # A slow chord progression, one chord every two seconds, with a soft pulse.
    chords = [(220.0, 277.2, 329.6), (196.0, 246.9, 293.7), (174.6, 220.0, 261.6), (196.0, 246.9, 311.1)]
    out = []
    for i in range(n):
        t = i / RATE
        chord = chords[int(t / 2) % len(chords)]
        pulse = 0.6 + 0.4 * math.cos(2 * math.pi * 2 * t)
        out.append(0.06 * pulse * sum(math.sin(2 * math.pi * f * t) for f in chord))
    return out


def main():
    out_dir = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    out_dir.mkdir(parents=True, exist_ok=True)
    n = int(LENGTH * RATE)
    voices = [0.0] * n
    lines = []
    voice_of = {c["id"]: c["voice"] for c in CHARACTERS}
    with tempfile.TemporaryDirectory() as tmp:
        for i, (character, start, text) in enumerate(LINES):
            samples = speak(text, voice_of[character], Path(tmp) / f"line{i}.wav")
            offset = int(start * RATE)
            for j, s in enumerate(samples):
                if offset + j < n:
                    voices[offset + j] += 0.8 * s
            lines.append({"character": character, "start": start,
                          "end": round(start + len(samples) / RATE, 3), "text": text})
    background = music(n)
    write_wav(out_dir / "test-clip-voices.wav", voices)
    write_wav(out_dir / "test-clip-music.wav", background)
    mixed = out_dir / "test-clip-mixed.wav"
    write_wav(mixed, [v + m for v, m in zip(voices, background)])

    # Captions on the video: the time, and who is speaking.
    text_filters = [f"drawtext=fontfile={FONT}:text='%{{pts\\:hms}}':x=20:y=20:fontsize=28:fontcolor=white:box=1:boxcolor=black@0.6"]
    names = {c["id"]: c["name"] for c in CHARACTERS}
    for line in lines:
        label = names[line["character"]].upper() + " SPEAKING"
        text_filters.append(
            f"drawtext=fontfile={FONT}:text='{label}':x=(w-tw)/2:y=h-80:fontsize=36:fontcolor=white:"
            f"box=1:boxcolor=black@0.6:enable='between(t,{line['start']},{line['end']})'")
    subprocess.run([
        "ffmpeg", "-v", "error", "-y",
        "-f", "lavfi", "-i", f"testsrc2=size=640x360:rate=30:duration={LENGTH}",
        "-i", str(mixed),
        "-vf", ",".join(text_filters),
        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-preset", "veryfast",
        "-c:a", "aac", "-b:a", "160k", "-shortest",
        str(out_dir / "test-clip.mp4"),
    ], check=True)
    mixed.unlink()
    characters = [{k: c[k] for k in ("id", "name", "color")} for c in CHARACTERS]
    (out_dir / "test-clip-lines.json").write_text(json.dumps({"characters": characters, "lines": lines}, indent=2))
    print(f"wrote test-clip.mp4 and its parts to {out_dir}")


if __name__ == "__main__":
    main()
