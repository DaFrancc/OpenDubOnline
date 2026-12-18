// What a clip's lines need for playing and recording.

import type { Line } from '../protocol/Line'
import type { Manifest } from '../protocol/Manifest'
import type { ClipSummary } from '../protocol/ClipSummary'
import { loadBuffer } from './audio'
import { clipFile } from './net.svelte'
import type { Track } from './player'

/** How long the clip plays before and after a line, as each player likes it
 *  (kept on this device). */
export const timing = $state({
  lead: Number(localStorage.getItem('opendub.lead') ?? 3),
  tail: Number(localStorage.getItem('opendub.tail') ?? 1),
})

export function saveTiming() {
  localStorage.setItem('opendub.lead', String(timing.lead))
  localStorage.setItem('opendub.tail', String(timing.tail))
}

/** Where playing a line starts: the player's lead-in before it. */
export function runUp(_manifest: Manifest, line: Line): number {
  return Math.max(0, line.start - timing.lead)
}

/** Where playing a line stops: the player's run-out after it. */
export function runOut(manifest: Manifest, line: Line): number {
  return Math.min(manifest.duration, line.end + timing.tail)
}

/** The window where a take replaces the original voice. */
export function window(line: Line): [number, number] {
  return [line.start - 0.1, line.end + 0.1]
}

export interface ClipAudio {
  /** Separated: everything but the voices. */
  background?: AudioBuffer
  /** Separated: the voices alone. Not separated: the whole sound. */
  voices?: AudioBuffer
  separated: boolean
}

export async function loadClipAudio(clip: ClipSummary, manifest: Manifest): Promise<ClipAudio> {
  if (!manifest.has_audio) return { separated: false }
  if (manifest.separated) {
    const [background, voices] = await Promise.all([
      loadBuffer(clipFile(clip.id, 'background.m4a', clip.revision)),
      loadBuffer(clipFile(clip.id, 'voices.m4a', clip.revision)),
    ])
    return { background, voices, separated: true }
  }
  return { voices: await loadBuffer(clipFile(clip.id, 'audio.m4a', clip.revision)), separated: false }
}

/**
 * The clip's own sound, with the original voice taken out (or turned down,
 * when not separated) in `windows`.
 */
export function clipTracks(audio: ClipAudio, windows: [number, number][], duck = 0.12): Track[] {
  const tracks: Track[] = []
  if (audio.background) tracks.push({ buffer: audio.background })
  if (audio.voices) tracks.push({ buffer: audio.voices, mutes: windows, duck: audio.separated ? 0 : duck })
  return tracks
}
