// Plays part of a clip: sound tracks on the audio clock, with a muted video
// element kept in step with what is being heard.

import { audio, outputLatency } from './audio'

export interface Track {
  buffer: AudioBuffer
  /** Clip time where the buffer starts. 0 for tracks the length of the clip. */
  offset?: number
  gain?: number
  /** Clip-time windows where this track drops to `duck` (default silence). */
  mutes?: [number, number][]
  duck?: number
}

export interface Segment {
  /** The clip time being heard now. */
  clipTime(): number
  stop(): void
  /** Resolves when the segment has played out or been stopped. */
  done: Promise<void>
  /** Audio clock time when the clip is at `from` (before output delay). */
  t0: number
}

export const volume = { value: 1 }

export function playSegment(tracks: Track[], from: number, to: number, video?: HTMLVideoElement | null, lead = 0.2): Segment {
  const ctx = audio()
  const t0 = ctx.currentTime + lead
  const master = ctx.createGain()
  master.gain.value = volume.value
  master.connect(ctx.destination)
  const sources: AudioBufferSourceNode[] = []
  const at = (clip: number) => Math.max(t0, t0 + (clip - from))

  for (const track of tracks) {
    const offset = track.offset ?? 0
    const end = Math.min(to, offset + track.buffer.duration)
    if (end <= from || end <= offset) continue
    const source = ctx.createBufferSource()
    source.buffer = track.buffer
    const gain = ctx.createGain()
    const level = track.gain ?? 1
    gain.gain.setValueAtTime(level, ctx.currentTime)
    for (const [a, b] of track.mutes ?? []) {
      if (b <= from || a >= to) continue
      gain.gain.setValueAtTime(track.duck ?? 0, at(a))
      gain.gain.setValueAtTime(level, at(b))
    }
    source.connect(gain).connect(master)
    if (from >= offset) source.start(t0, from - offset, end - from)
    else source.start(t0 + (offset - from), 0, end - offset)
    sources.push(source)
  }

  let stopped = false
  let frame = 0
  const heard = () => from + (ctx.currentTime - t0) - outputLatency()
  if (video) {
    video.muted = true
    video.pause()
    video.currentTime = from
  }
  let finish: () => void = () => {}
  const done = new Promise<void>((resolve) => (finish = resolve))
  const stop = () => {
    if (stopped) return
    stopped = true
    cancelAnimationFrame(frame)
    for (const s of sources) {
      try {
        s.stop()
      } catch {
        // Not started yet.
      }
    }
    master.disconnect()
    if (video) {
      video.pause()
      video.playbackRate = 1
    }
    finish()
  }
  const tick = () => {
    if (stopped) return
    const t = heard()
    if (t >= to) {
      stop()
      return
    }
    if (video && t >= from) {
      if (video.paused) video.play().catch(() => {})
      // The picture follows the sound. It is muted, so a small difference is
      // made up by running it a little fast or slow, which can't be seen; it
      // only jumps when it is far off.
      const drift = video.currentTime - t
      const size = Math.abs(drift)
      if (size > 0.5) video.currentTime = t
      const rate = size > 0.1 ? 0.12 : size > 0.03 ? 0.04 : 0
      const want = 1 - Math.sign(drift) * rate
      if (video.playbackRate !== want) video.playbackRate = want
    }
    frame = requestAnimationFrame(tick)
  }
  frame = requestAnimationFrame(tick)
  // Also end on time when the tab is hidden and animation frames stop.
  const ms = (t0 - ctx.currentTime + (to - from) + outputLatency()) * 1000
  setTimeout(stop, ms + 50)

  return { clipTime: () => Math.min(to, Math.max(from, heard())), stop, done, t0 }
}
