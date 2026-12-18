// Audio in the browser: one AudioContext for playback and recording, so both
// run on the same clock and a take can be lined up with the clip exactly.

let context: AudioContext | null = null

export function audio(): AudioContext {
  if (!context) context = new AudioContext({ latencyHint: 'interactive' })
  return context
}

/** Call from a click: browsers only start sound after the person does something. */
export async function unlockAudio() {
  const ctx = audio()
  if (ctx.state !== 'running') await ctx.resume()
}

/** The delay from playing a sound to hearing it, as the browser reports it. */
export function outputLatency(): number {
  const ctx = audio()
  return (ctx.outputLatency || 0) + (ctx.baseLatency || 0)
}

const buffers = new Map<string, Promise<AudioBuffer>>()

/** Fetches and decodes a sound file, once per URL. */
export function loadBuffer(url: string): Promise<AudioBuffer> {
  let buffer = buffers.get(url)
  if (!buffer) {
    buffer = fetch(url)
      .then((r) => {
        if (!r.ok) throw new Error(`could not load ${url}`)
        return r.arrayBuffer()
      })
      .then((data) => audio().decodeAudioData(data))
    buffer.catch(() => buffers.delete(url))
    buffers.set(url, buffer)
  }
  return buffer
}

// The microphone.

let microphone: Promise<MediaStream> | null = null

export function getMicrophone(): Promise<MediaStream> {
  if (!window.isSecureContext) {
    return Promise.reject(new Error('this page is not on HTTPS, so the browser will not allow the microphone'))
  }
  if (!microphone) {
    // The voice as it is: the browser's call processing would cut and colour it.
    microphone = navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1 },
    })
    microphone.catch(() => (microphone = null))
  }
  return microphone
}

export interface Recording {
  samples: Float32Array
  rate: number
  /** Audio clock time (seconds) when the first sample reached the recorder. */
  startTime: number
}

let workletLoaded: Promise<void> | null = null

let sharedRecorder: Promise<Recorder> | null = null

export class Recorder {
  private node: AudioWorkletNode
  private chunks: { frame: number; samples: Float32Array }[] = []
  private done: (() => void) | null = null

  private constructor(node: AudioWorkletNode) {
    this.node = node
    node.port.onmessage = (event) => {
      if (event.data.done) this.done?.()
      else this.chunks.push(event.data)
    }
  }

  /**
   * The one recorder, for the sound check and for takes alike. The path from
   * the microphone into the page has a small buffer whose length is set when
   * it is connected, so a second connection could be a few hundredths of a
   * second slower or faster than the one the sound check measured.
   */
  static shared(): Promise<Recorder> {
    sharedRecorder ??= Recorder.create()
    sharedRecorder.catch(() => (sharedRecorder = null))
    return sharedRecorder
  }

  private static async create(): Promise<Recorder> {
    const ctx = audio()
    workletLoaded ??= ctx.audioWorklet.addModule('/recorder-worklet.js')
    await workletLoaded
    const stream = await getMicrophone()
    const node = new AudioWorkletNode(ctx, 'recorder', { numberOfInputs: 1, numberOfOutputs: 1, channelCount: 1 })
    ctx.createMediaStreamSource(stream).connect(node)
    // Some browsers only run a node that leads somewhere.
    const silent = ctx.createGain()
    silent.gain.value = 0
    node.connect(silent).connect(ctx.destination)
    return new Recorder(node)
  }

  start() {
    this.chunks = []
    this.node.port.postMessage('start')
  }

  async stop(): Promise<Recording> {
    await new Promise<void>((resolve) => {
      this.done = resolve
      this.node.port.postMessage('stop')
    })
    const rate = audio().sampleRate
    if (this.chunks.length === 0) return { samples: new Float32Array(0), rate, startTime: 0 }
    const first = this.chunks[0].frame
    const last = this.chunks[this.chunks.length - 1]
    // Place each batch by its frame number, so a dropped batch leaves a gap
    // instead of shifting everything after it.
    const samples = new Float32Array(last.frame - first + last.samples.length)
    for (const chunk of this.chunks) samples.set(chunk.samples, chunk.frame - first)
    return { samples, rate, startTime: first / rate }
  }
}

/** A take as a 16-bit mono WAV file. */
export function encodeWav(samples: Float32Array, rate: number): Blob {
  const buffer = new ArrayBuffer(44 + samples.length * 2)
  const view = new DataView(buffer)
  const text = (offset: number, s: string) => [...s].forEach((c, i) => view.setUint8(offset + i, c.charCodeAt(0)))
  text(0, 'RIFF')
  view.setUint32(4, 36 + samples.length * 2, true)
  text(8, 'WAVE')
  text(12, 'fmt ')
  view.setUint32(16, 16, true)
  view.setUint16(20, 1, true)
  view.setUint16(22, 1, true)
  view.setUint32(24, rate, true)
  view.setUint32(28, rate * 2, true)
  view.setUint16(32, 2, true)
  view.setUint16(34, 16, true)
  text(36, 'data')
  view.setUint32(40, samples.length * 2, true)
  for (let i = 0; i < samples.length; i++) {
    const s = Math.max(-1, Math.min(1, samples[i]))
    view.setInt16(44 + i * 2, s < 0 ? s * 0x8000 : s * 0x7fff, true)
  }
  return new Blob([buffer], { type: 'audio/wav' })
}

/** A recording as an AudioBuffer, to play back. */
export function toBuffer(samples: Float32Array, rate: number): AudioBuffer {
  const buffer = audio().createBuffer(1, Math.max(1, samples.length), rate)
  buffer.copyToChannel(new Float32Array(samples), 0)
  return buffer
}

// Calibration.

/**
 * Finds when each beep was answered in a recording. `beeps` are audio clock
 * times of the beeps; the answer to each is the first moment the recording
 * gets loud within a window around it. Returns the delays in seconds of the
 * beeps that were answered.
 */
export function answerDelays(recording: Recording, beeps: number[]): number[] {
  const { samples, rate, startTime } = recording
  // A loudness envelope: the largest level in each 2 ms.
  const step = Math.max(1, Math.round(rate * 0.002))
  const env = new Float32Array(Math.ceil(samples.length / step))
  for (let i = 0; i < env.length; i++) {
    let peak = 0
    for (let j = i * step; j < Math.min(samples.length, (i + 1) * step); j++) peak = Math.max(peak, Math.abs(samples[j]))
    env[i] = peak
  }
  const timeOf = (i: number) => startTime + (i * step) / rate
  const indexOf = (t: number) => Math.round(((t - startTime) * rate) / step)
  // The noise before the first beep sets the floor.
  const before = env.slice(0, Math.max(1, indexOf(beeps[0] - 0.05)))
  const sorted = [...before].sort((a, b) => a - b)
  const noise = sorted[Math.floor(sorted.length * 0.9)] ?? 0
  const peak = env.reduce((a, b) => Math.max(a, b), 0)
  const threshold = Math.max(noise * 4, peak * 0.3, 0.01)
  const delays: number[] = []
  for (const beep of beeps) {
    const from = Math.max(0, indexOf(beep - 0.15))
    const to = Math.min(env.length, indexOf(beep + 0.45))
    for (let i = from; i < to; i++) {
      if (env[i] >= threshold) {
        delays.push(timeOf(i) - beep)
        break
      }
    }
  }
  return delays
}

export function median(values: number[]): number {
  const s = [...values].sort((a, b) => a - b)
  const m = Math.floor(s.length / 2)
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2
}

/** The delay to use when the player has not calibrated: the browser's guess. */
export function guessedLatency(): number {
  return outputLatency() + 0.02
}

export function savedLatency(): number | null {
  const v = localStorage.getItem('opendub.latency')
  return v === null ? null : Number(v)
}

/** The output delay the browser reported during the sound check. */
export function savedOutput(): number | null {
  const v = localStorage.getItem('opendub.latencyOutput')
  return v === null ? null : Number(v)
}

export function saveLatency(seconds: number, output: number | null = null) {
  localStorage.setItem('opendub.latency', String(seconds))
  if (output === null) localStorage.removeItem('opendub.latencyOutput')
  else localStorage.setItem('opendub.latencyOutput', String(output))
}

/**
 * The output delay the browser reports while sound plays, averaged. It
 * changes as the computer gets busier (the system adds buffering when it
 * falls behind), so a take is moved back by the sound check's delay plus
 * however much this has grown since.
 */
export class OutputMeter {
  private sum = 0
  private count = 0
  sample() {
    const v = audio().outputLatency
    if (v > 0) {
      this.sum += v
      this.count++
    }
  }
  get average(): number | null {
    return this.count ? this.sum / this.count : null
  }
}

/** How far to move a take back: the sound check's delay, corrected by how
 *  the output delay has changed since (`output`, measured during the take). */
export function takeDelay(output: number | null): number {
  const saved = savedLatency()
  if (saved === null) return guessedLatency()
  const then = savedOutput()
  if (then === null || output === null) return saved
  return saved + Math.min(0.15, Math.max(-0.15, output - then))
}
