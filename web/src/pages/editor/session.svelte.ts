/**
 * One editing session of a clip, shared by the editor's parts: the manifest
 * being edited (characters, lines, scene cuts), the video and its playhead,
 * the selected line, the in/out range, and every action the editor offers.
 *
 * Changes are made to `manifest` directly; they are only sent to the host by
 * `save()`. Undo works on snapshots of the manifest (see `History`).
 *
 * The parts of the editor (`Editor.svelte` and the panels beside it) read and
 * change this object; keyboard shortcuts call it through `keys.ts`.
 */

import { net, fetchManifest } from '../../lib/net.svelte'
import { clock, newId, nextColor } from '../../lib/format'
import type { Manifest } from '../../protocol/Manifest'
import type { Line } from '../../protocol/Line'
import type { Segment } from '../../protocol/Segment'
import type { TranscriptLine } from '../../protocol/TranscriptLine'
import type { Word } from '../../protocol/Word'
import type { SpeechModelInfo } from '../../protocol/SpeechModelInfo'
import type { CutPart } from '../../protocol/CutPart'
import { History } from './history.svelte'

/** A part of the clip marked with in (I) and out (O). */
export type Range = { start: number | null; end: number | null }

/** One frame, for stepping with the arrow keys. */
export const FRAME = 1 / 25

/** Times are kept to a hundredth of a second. */
export const round = (t: number) => Math.round(t * 100) / 100

const joinWords = (w: Word[]) => w.map((x) => x.text).join(' ')

export class EditorSession {
  readonly clipId: string
  /** Leaves the editor. */
  private readonly close: () => void

  // The clip being edited.
  manifest = $state<Manifest | null>(null)
  /** The manifest as last saved, as JSON. */
  saved = $state('')
  readonly history = new History()

  // Playback.
  video = $state<HTMLVideoElement>()
  now = $state(0)
  playing = $state(false)
  /** Where playing stops by itself, when playing a line. */
  private stopAt: number | null = null

  // Selection and marks.
  selected = $state<string | null>(null)
  range = $state<Range>({ start: null, end: null })
  /** The character whose picture is being picked from the frame. */
  cropping = $state<string | null>(null)

  // What the page shows.
  /** A slow tool at work ("Transcribing"), or null. */
  busy = $state<string | null>(null)
  /** A short note for the person, gone after a few seconds. */
  message = $state<string | null>(null)
  tab = $state<'lines' | 'characters'>('lines')
  /** The big timeline, across the page with a row per character. */
  big = $state(localStorage.getItem('opendub.bigTimeline') === '1')
  showKeys = $state(false)
  waveform = $state<number[]>([])
  /** The timeline, for zooming: set by the part that shows it. */
  timeline = $state<{ zoomBy(factor: number): void; zoomFit(): void }>()

  // Speech tools.
  models = $state<SpeechModelInfo[]>([])
  /** The speech model this browser prefers. */
  model = $state(localStorage.getItem('opendub.speechModel') ?? 'small')
  /** How many people talk, for telling voices apart; 0 to work it out. */
  voiceCount = $state(0)
  /** Word times of one line, once asked for, for its text and times then. */
  words = $state<{ line: string; key: string; words: Word[] } | null>(null)
  loadingWords = $state<string | null>(null)

  summary = $derived(net.state!.clips.find((c) => c.id === this.clipId))
  working = $derived(this.summary?.status.state === 'working')
  dirty = $derived(this.manifest !== null && JSON.stringify(this.manifest) !== this.saved)
  duration = $derived(this.manifest?.duration || this.summary?.duration || 1)
  sorted = $derived([...(this.manifest?.lines ?? [])].sort((a, b) => a.start - b.start))
  selectedLine = $derived(this.manifest?.lines.find((l) => l.id === this.selected) ?? null)
  /** Lines being said at the playhead, shown over the video. */
  speakingNow = $derived(this.manifest?.lines.filter((l) => this.now >= l.start && this.now <= l.end) ?? [])
  modelInfo = $derived(this.models.find((m) => m.id === this.model))
  hasRange = $derived(this.range.start !== null && this.range.end !== null && this.range.end - this.range.start >= 0.5)

  constructor(clipId: string, close: () => void) {
    this.clipId = clipId
    this.close = close
  }

  /** Starts the session's background work. Call while the editor is being made. */
  attach() {
    $effect(() => localStorage.setItem('opendub.bigTimeline', this.big ? '1' : '0'))
    $effect(() => localStorage.setItem('opendub.speechModel', this.model))
    // Each edit is kept for undo once editing pauses.
    $effect(() => {
      if (this.manifest) this.history.changed(JSON.stringify(this.manifest))
    })
    // The media flags follow the library (voice separation may finish).
    $effect(() => {
      if (this.manifest && this.summary) this.manifest.separated = this.summary.separated
    })
    // The waveform: of the voices once separated.
    let waveKey = ''
    $effect(() => {
      const s = this.summary
      const key = `${s?.separated}:${s?.revision}:${s?.status.state}`
      if (key === waveKey || s?.status.state !== 'ready') return
      waveKey = key
      fetch(`/api/clips/${this.clipId}/waveform`)
        .then((r) => (r.ok ? r.json() : []))
        .then((w) => (this.waveform = w))
        .catch(() => {})
    })
    // A smooth playhead while playing.
    $effect(() => {
      if (!this.playing) return
      let frame = 0
      const tick = () => {
        this.timeUpdate()
        frame = requestAnimationFrame(tick)
      }
      frame = requestAnimationFrame(tick)
      return () => cancelAnimationFrame(frame)
    })
    // The selected line stays in view in the list.
    $effect(() => {
      if (this.selected) document.querySelector(`[data-line="${this.selected}"]`)?.scrollIntoView({ block: 'nearest' })
    })
  }

  /** Fetches the clip's manifest and the speech models. */
  async load() {
    const m = await fetchManifest(this.clipId, this.summary?.revision ?? 0)
    this.manifest = m
    this.saved = JSON.stringify(m)
    this.history.reset(this.saved)
    this.loadModels()
  }

  async loadModels() {
    try {
      const response = await fetch('/api/speech-models')
      this.models = await response.json()
      if (!this.models.some((m) => m.id === this.model)) {
        this.model = this.models.find((m) => m.recommended)?.id ?? this.models[0]?.id
      }
    } catch {
      // The menu stays empty; transcription uses the host's default.
    }
  }

  // Saving and leaving.

  undo() {
    const json = this.manifest && this.history.undo(JSON.stringify(this.manifest))
    if (json) this.manifest = JSON.parse(json)
  }

  redo() {
    const json = this.manifest && this.history.redo(JSON.stringify(this.manifest))
    if (json) this.manifest = JSON.parse(json)
  }

  /** Shows `text` for a few seconds. */
  say(text: string) {
    this.message = text
    setTimeout(() => {
      if (this.message === text) this.message = null
    }, 6000)
  }

  save() {
    if (!this.manifest) return
    const problem = this.manifest.lines.find((l) => !(l.end > l.start))
    if (problem) {
      net.showError(`The line at ${clock(problem.start)} ends before it starts`)
      this.selected = problem.id
      return
    }
    net.send({ type: 'save_manifest', clip: this.clipId, manifest: $state.snapshot(this.manifest) as Manifest })
    this.saved = JSON.stringify(this.manifest)
  }

  leave() {
    if (this.dirty && !confirm('Leave without saving your changes?')) return
    this.close()
  }

  // Playback.

  /** Follows the video's time; stops at `stopAt`. */
  timeUpdate() {
    const video = this.video
    if (!video) return
    this.now = video.currentTime
    if (this.stopAt !== null && this.now >= this.stopAt) {
      video.pause()
      this.stopAt = null
    }
  }

  seek(t: number) {
    t = Math.max(0, Math.min(this.duration, t))
    if (this.video) this.video.currentTime = t
    this.now = t
  }

  /** Plays from `from`, stopping at `to` if given. */
  playFrom(from: number, to: number | null) {
    if (!this.video) return
    this.video.currentTime = Math.max(0, from)
    this.stopAt = to
    this.video.play()
  }

  playLine(line: Line) {
    this.selected = line.id
    this.playFrom(line.start - 0.3, line.end + 0.3)
  }

  togglePlay() {
    if (!this.video) return
    this.stopAt = null
    if (this.video.paused) this.video.play()
    else this.video.pause()
  }

  /** L plays, and plays faster each time it is pressed again; K stops. */
  shuttle() {
    if (!this.video) return
    this.stopAt = null
    if (this.video.paused) {
      this.video.playbackRate = 1
      this.video.play()
    } else {
      this.video.playbackRate = Math.min(4, this.video.playbackRate * 2)
    }
  }

  pause() {
    if (!this.video) return
    this.video.pause()
    this.video.playbackRate = 1
  }

  /** Selects a line and moves the playhead to its start. */
  goTo(line: Line | undefined) {
    if (!line) return
    this.selected = line.id
    this.seek(line.start)
  }

  nextLine(step: 1 | -1) {
    if (step > 0) this.goTo(this.sorted.find((l) => l.start > this.now + 0.01))
    else this.goTo([...this.sorted].reverse().find((l) => l.start < this.now - 0.01))
  }

  // Characters.

  /** Adds a character with the next free colour; returns its id. */
  addCharacter(): string | undefined {
    if (!this.manifest) return
    const id = newId()
    this.manifest.characters.push({
      id,
      name: `Character ${this.manifest.characters.length + 1}`,
      color: nextColor(this.manifest.characters.map((c) => c.color)),
      still: null,
    })
    return id
  }

  removeCharacter(id: string) {
    const m = this.manifest
    if (!m) return
    const used = m.lines.filter((l) => l.character === id).length
    if (used && !confirm(`This character has ${used} lines. Delete them too?`)) return
    m.lines = m.lines.filter((l) => l.character !== id)
    m.characters = m.characters.filter((c) => c.id !== id)
  }

  /** Gives all of one character's lines to another, and removes the first: for one person heard as two. */
  mergeCharacter(from: string, into: string) {
    const m = this.manifest
    if (!m || from === into) return
    const source = m.characters.find((c) => c.id === from)
    const target = m.characters.find((c) => c.id === into)
    if (!source || !target) return
    let moved = 0
    for (const l of m.lines) {
      if (l.character === from) {
        l.character = into
        moved++
      }
    }
    target.still ??= source.still
    m.characters = m.characters.filter((c) => c.id !== from)
    this.say(`${source.name}'s ${moved} line${moved === 1 ? '' : 's'} now belong to ${target.name}. Undo (Ctrl Z) splits them again.`)
  }

  /** Adds a character and gives it `line`. */
  newCharacterFor(line: Line) {
    const id = this.addCharacter()
    if (id) line.character = id
    this.tab = 'characters'
  }

  /** The character new lines get: the selected line's, or the first. */
  private defaultCharacter(): string {
    return (this.selectedLine?.character ?? this.manifest!.characters[0]?.id) || this.addCharacter()!
  }

  /** Pauses so the person can pick a character's face from the frame. */
  pickPicture(characterId: string) {
    if (!this.video || !this.video.videoWidth) return
    this.video.pause()
    this.cropping = characterId
  }

  async savePicture(characterId: string, picture: Blob) {
    this.cropping = null
    const response = await fetch(`/api/clips/${this.clipId}/stills`, {
      method: 'POST',
      headers: { 'content-type': 'image/jpeg' },
      body: picture,
    })
    if (!response.ok) {
      net.showError(await response.text())
      return
    }
    const { file } = await response.json()
    const character = this.manifest?.characters.find((c) => c.id === characterId)
    if (character) character.still = file
  }

  // Lines.

  addLine(start = this.now, end = this.now + 2, text = ''): Line | undefined {
    if (!this.manifest) return
    const line: Line = {
      id: newId(),
      character: this.defaultCharacter(),
      start: round(start),
      end: round(Math.min(this.duration, end)),
      text,
    }
    this.manifest.lines.push(line)
    this.selected = line.id
    return line
  }

  removeLine(id: string) {
    if (!this.manifest) return
    this.manifest.lines = this.manifest.lines.filter((l) => l.id !== id)
    if (this.selected === id) this.selected = null
  }

  /** The line under the playhead: the selected one if it is, else any. */
  private lineAtPlayhead(): Line | null {
    const s = this.selectedLine
    if (s && s.start < this.now && s.end > this.now) return s
    return this.sorted.find((l) => l.start < this.now && l.end > this.now) ?? null
  }

  /** Splits a line at `t`: the first part keeps `before`, a new line gets `after`. */
  splitAt(line: Line, t: number, before: string, after: string) {
    if (!this.manifest || t <= line.start + 0.05 || t >= line.end - 0.05) return
    const second: Line = { id: newId(), character: line.character, start: round(t), end: line.end, text: after.trim() }
    line.end = round(t)
    line.text = before.trim()
    this.manifest.lines.push(second)
    this.selected = second.id
    this.words = null
  }

  /** Splits the line under the playhead there, and its text at the word nearest it. */
  async splitAtPlayhead() {
    const line = this.lineAtPlayhead()
    if (!line) {
      this.say('Move the playhead into a line to split it')
      return
    }
    const t = this.now
    if (!line.text.trim()) {
      this.splitAt(line, t, '', '')
      return
    }
    const timed = await this.wordsOf(line)
    if (timed && timed.length > 1) {
      let best = 1
      for (let i = 1; i < timed.length; i++) if (Math.abs(timed[i].start - t) < Math.abs(timed[best].start - t)) best = i
      this.splitAt(line, t, joinWords(timed.slice(0, best)), joinWords(timed.slice(best)))
    } else {
      // No word times: split the text in proportion, at a space.
      const share = (t - line.start) / (line.end - line.start)
      const text = line.text
      let cut = Math.round(text.length * share)
      const space = [text.lastIndexOf(' ', cut), text.indexOf(' ', cut)].filter((i) => i > 0)
      if (space.length) cut = space.reduce((a, b) => (Math.abs(a - cut) <= Math.abs(b - cut) ? a : b))
      this.splitAt(line, t, text.slice(0, cut), text.slice(cut))
    }
  }

  /** Splits a line where word `i` starts: the program finds the time. */
  splitAtWord(line: Line, timed: Word[], i: number) {
    this.splitAt(line, timed[i].start, joinWords(timed.slice(0, i)), joinWords(timed.slice(i)))
  }

  mergeWithNext(line: Line) {
    const next = this.sorted[this.sorted.findIndex((l) => l.id === line.id) + 1]
    if (!next) {
      this.say('There is no line after this one')
      return
    }
    line.end = Math.max(line.end, next.end)
    line.text = [line.text.trim(), next.text.trim()].filter(Boolean).join(' ')
    this.removeLine(next.id)
    this.selected = line.id
  }

  /** Sets the selected line's start or end to the playhead. */
  setEdge(edge: 'start' | 'end') {
    const line = this.selectedLine
    if (!line) return
    if (edge === 'start' && this.now < line.end) line.start = round(this.now)
    if (edge === 'end' && this.now > line.start) line.end = round(this.now)
  }

  /** Gives the selected line to character number `n` (from 1). */
  giveTo(n: number) {
    const c = this.manifest?.characters[n - 1]
    if (c && this.selectedLine) this.selectedLine.character = c.id
  }

  // Word times.

  /** What word times were found for: a line's times and text. */
  wordKey(line: Line) {
    return `${line.start}|${line.end}|${line.text}`
  }

  /** The line's word times, if they have been found for it as it is now. */
  timedWords(line: Line): Word[] | null {
    return this.words?.line === line.id && this.words.key === this.wordKey(line) ? this.words.words : null
  }

  /** When each word of a line is spoken, from the speech model. */
  async wordsOf(line: Line): Promise<Word[] | null> {
    if (!this.manifest?.has_audio || !line.text.trim()) return null
    const known = this.timedWords(line)
    if (known) return known
    const key = this.wordKey(line)
    this.loadingWords = line.id
    try {
      const response = await fetch(`/api/clips/${this.clipId}/words`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ start: line.start, end: line.end, text: line.text, model: this.model }),
      })
      if (!response.ok) throw new Error(await response.text())
      const timed: Word[] = await response.json()
      this.words = { line: line.id, key, words: timed }
      return timed
    } catch (e) {
      net.showError(`Could not time the words: ${(e as Error).message}`)
      return null
    } finally {
      this.loadingWords = null
    }
  }

  /** Shows or hides a line's words, to split it at one. */
  async toggleWords(line: Line) {
    if (this.timedWords(line)) {
      this.words = null
      return
    }
    this.selected = line.id
    await this.wordsOf(line)
  }

  // Finding and transcribing lines.

  /** Adds an empty line for each stretch of speech not covered yet. */
  async findLines() {
    const m = this.manifest
    if (!m) return
    this.busy = 'Finding lines'
    try {
      const response = await fetch(`/api/clips/${this.clipId}/find-lines`)
      if (!response.ok) throw new Error(await response.text())
      const segments: Segment[] = await response.json()
      const free = segments.filter((s) => !m.lines.some((l) => l.start < s.end && l.end > s.start))
      if (free.length === 0) this.say('No new speech found outside the lines you have')
      for (const s of free) this.addLine(s.start, s.end)
    } catch (e) {
      net.showError(`Finding lines failed: ${(e as Error).message}`)
    } finally {
      this.busy = null
    }
  }

  /** Fills in empty lines and adds a line for each sentence or sound not covered yet. */
  async transcribe() {
    const m = this.manifest
    if (!m) return
    this.busy = 'Transcribing'
    try {
      const response = await fetch(`/api/clips/${this.clipId}/transcribe?model=${encodeURIComponent(this.model)}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify($state.snapshot(m.lines)),
      })
      if (!response.ok) throw new Error(await response.text())
      const heard: TranscriptLine[] = await response.json()
      let filled = 0
      let added = 0
      for (const h of heard) {
        if (h.line) {
          const own = m.lines.find((l) => l.id === h.line)
          if (own && !own.text.trim()) {
            own.text = h.text
            filled++
          }
          continue
        }
        if (m.lines.some((l) => l.start < h.end && l.end > h.start)) continue
        this.addLine(h.start, h.end, h.text)
        added++
      }
      const done = `Added ${added} line${added === 1 ? '' : 's'}${filled ? ` and filled in ${filled}` : ''}`
      this.loadModels()
      if (filled + added === 0) {
        this.say('No new speech found')
      } else if (m.characters.length <= 1 && m.lines.length > 1) {
        // Nobody has set up characters yet: guess them from the voices.
        this.busy = 'Listening for who is talking'
        const found = await this.guessSpeakers(this.voiceCount || null)
        this.say(`${done}, and heard ${found} voice${found === 1 ? '' : 's'}. Name the characters, and check who says each line.`)
      } else {
        this.say(`${done}. Check who says each one.`)
      }
    } catch (e) {
      net.showError(`Transcribing failed: ${(e as Error).message}`)
    } finally {
      this.busy = null
    }
  }

  /** Gives each line the character whose voice it is. Returns how many voices there were. */
  private async guessSpeakers(count: number | null): Promise<number> {
    const m = this.manifest
    if (!m || m.lines.length === 0) return 0
    const lines = this.sorted
    try {
      const response = await fetch(`/api/clips/${this.clipId}/speakers`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ spans: lines.map((l) => ({ start: l.start, end: l.end })), count }),
      })
      if (!response.ok) throw new Error(await response.text())
      const voices: number[] = await response.json()
      const groups = new Map<number, Line[]>()
      lines.forEach((l, i) => groups.set(voices[i], [...(groups.get(voices[i]) ?? []), l]))
      // The biggest groups choose first: each keeps the character most of its
      // lines already have, if no bigger group took it; others get a new one.
      const claimed = new Set<string>()
      for (const group of [...groups.values()].sort((a, b) => b.length - a.length)) {
        const tally = new Map<string, number>()
        for (const l of group) if (!claimed.has(l.character)) tally.set(l.character, (tally.get(l.character) ?? 0) + 1)
        const kept = [...tally.entries()].sort((a, b) => b[1] - a[1])[0]?.[0]
        const character = kept && m.characters.some((c) => c.id === kept) ? kept : this.addCharacter()!
        claimed.add(character)
        for (const l of group) l.character = character
      }
      return groups.size
    } catch (e) {
      net.showError(`Telling the voices apart failed: ${(e as Error).message}`)
      return 0
    }
  }

  async whoIsTalking() {
    this.busy = 'Listening for who is talking'
    try {
      const found = await this.guessSpeakers(this.voiceCount || null)
      if (found) this.say(`Heard ${found} voice${found === 1 ? '' : 's'}: each has its own character now. Undo (Ctrl Z) puts the lines back.`)
    } finally {
      this.busy = null
    }
  }

  // Scene cuts, in and out, and cutting the clip itself.

  addCut() {
    const m = this.manifest
    if (!m) return
    if (!m.cuts.some((c) => Math.abs(c - this.now) < 0.1)) m.cuts = [...m.cuts, round(this.now)].sort((a, b) => a - b)
  }

  removeCut(cut: number) {
    if (this.manifest) this.manifest.cuts = this.manifest.cuts.filter((c) => c !== cut)
  }

  markIn() {
    this.range.start = round(this.now)
    if (this.range.end !== null && this.range.end <= this.range.start) this.range.end = null
  }

  markOut() {
    this.range.end = round(this.now)
    if (this.range.start !== null && this.range.start >= this.range.end) this.range.start = null
  }

  clearRange() {
    this.range = { start: null, end: null }
  }

  private title() {
    return this.manifest!.title.trim() || 'Clip'
  }

  /** Asks the host to cut the clip into `parts`, as new clips or in its place. */
  private async cutClip(parts: CutPart[], replace: boolean) {
    if (!this.manifest) return
    const response = await fetch(`/api/clips/${this.clipId}/cut`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ manifest: $state.snapshot(this.manifest), parts, replace }),
    })
    if (!response.ok) {
      net.showError(await response.text())
      return
    }
    if (replace) {
      this.close()
    } else {
      const one = parts.length === 1
      this.say(`Making ${one ? 'a new clip' : `${parts.length} new clips`}; ${one ? 'it appears' : 'they appear'} in the clip list`)
    }
  }

  newClipFromRange() {
    const { start, end } = this.range
    if (!this.hasRange) return
    this.cutClip([{ start: start!, end: end!, title: `${this.title()} (${clock(start!, 0)}–${clock(end!, 0)})` }], false)
  }

  trimToRange() {
    const { start, end } = this.range
    if (!this.hasRange) return
    if (!confirm(`Keep only ${clock(start!)}–${clock(end!)} of "${this.title()}"? Lines and cuts outside it are dropped.`)) return
    this.cutClip([{ start: start!, end: end!, title: this.title() }], true)
  }

  splitClipHere() {
    const now = this.now
    if (now < 0.5 || now > this.duration - 0.5) {
      this.say('Move the playhead to where the clip should be split')
      return
    }
    if (!confirm(`Split "${this.title()}" at ${clock(now)} into two clips? The two parts replace it.`)) return
    this.cutClip(
      [
        { start: 0, end: now, title: `${this.title()} 1` },
        { start: now, end: this.duration, title: `${this.title()} 2` },
      ],
      true,
    )
  }
}
