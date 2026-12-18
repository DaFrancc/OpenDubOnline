<script lang="ts">
  import { onMount } from 'svelte'
  import { net, clipFile, fetchManifest } from '../lib/net.svelte'
  import { clock, newId, nextColor } from '../lib/format'
  import type { Manifest } from '../protocol/Manifest'
  import type { Line } from '../protocol/Line'
  import type { Segment } from '../protocol/Segment'
  import type { TranscriptLine } from '../protocol/TranscriptLine'
  import type { Word } from '../protocol/Word'
  import type { SpeechModelInfo } from '../protocol/SpeechModelInfo'
  import type { CutPart } from '../protocol/CutPart'
  import CharacterAvatar from './CharacterAvatar.svelte'
  import Timeline from './Timeline.svelte'
  import PictureCrop from './PictureCrop.svelte'
  import Caption from './Caption.svelte'
  import Fullscreen from './Fullscreen.svelte'
  import Scrub from './Scrub.svelte'

  let { clipId, close }: { clipId: string; close: () => void } = $props()

  const summary = $derived(net.state!.clips.find((c) => c.id === clipId))
  let manifest = $state<Manifest | null>(null)
  let saved = $state('')
  let video = $state<HTMLVideoElement>()
  let stage = $state<HTMLDivElement>()
  let muted = $state(false)
  let level = $state(1)
  let timeline = $state<ReturnType<typeof Timeline>>()
  let now = $state(0)
  let playing = $state(false)
  let selected = $state<string | null>(null)
  let stopAt: number | null = null
  let busy = $state<string | null>(null)
  let message = $state<string | null>(null)
  let waveform = $state<number[]>([])
  let range = $state<{ start: number | null; end: number | null }>({ start: null, end: null })
  let showKeys = $state(false)
  let tab = $state<'lines' | 'characters'>('lines')
  let big = $state(localStorage.getItem('opendub.bigTimeline') === '1')
  $effect(() => localStorage.setItem('opendub.bigTimeline', big ? '1' : '0'))

  // Speech models, and the one this browser prefers.
  let models = $state<SpeechModelInfo[]>([])
  let model = $state(localStorage.getItem('opendub.speechModel') ?? 'small')
  $effect(() => localStorage.setItem('opendub.speechModel', model))
  const modelInfo = $derived(models.find((m) => m.id === model))

  // Word times of a line, once asked for: by line, for its current text and times.
  let words = $state<{ line: string; key: string; words: Word[] } | null>(null)
  let loadingWords = $state<string | null>(null)

  onMount(async () => {
    const m = await fetchManifest(clipId, summary?.revision ?? 0)
    manifest = m
    saved = JSON.stringify(m)
    history = [saved]
    at = 0
    loadModels()
  })

  async function loadModels() {
    try {
      const response = await fetch('/api/speech-models')
      models = await response.json()
      if (!models.some((m) => m.id === model)) model = models.find((m) => m.recommended)?.id ?? models[0]?.id
    } catch {
      // The menu stays empty; transcription uses the host's default.
    }
  }

  // The waveform: of the voices once separated.
  let waveKey = ''
  $effect(() => {
    const key = `${summary?.separated}:${summary?.revision}:${summary?.status.state}`
    if (key === waveKey || summary?.status.state !== 'ready') return
    waveKey = key
    fetch(`/api/clips/${clipId}/waveform`)
      .then((r) => (r.ok ? r.json() : []))
      .then((w) => (waveform = w))
      .catch(() => {})
  })

  const dirty = $derived(manifest !== null && JSON.stringify(manifest) !== saved)
  const duration = $derived(manifest?.duration || summary?.duration || 1)
  /** Lines being said at the playhead, shown over the video. */
  const speakingNow = $derived(manifest?.lines.filter((l) => now >= l.start && now <= l.end) ?? [])
  const sorted = $derived([...(manifest?.lines ?? [])].sort((a, b) => a.start - b.start))
  const selectedLine = $derived(manifest?.lines.find((l) => l.id === selected) ?? null)
  const working = $derived(summary?.status.state === 'working')

  // Keep the media flags up to date while editing (separation may finish).
  $effect(() => {
    if (manifest && summary) manifest.separated = summary.separated
  })

  // Undo and redo: a snapshot after each pause in editing.
  let history: string[] = []
  let at = $state(0)
  let historyLength = $state(0)
  let pending: number | undefined
  $effect(() => {
    if (!manifest) return
    const json = JSON.stringify(manifest)
    clearTimeout(pending)
    if (json === history[at]) return
    pending = window.setTimeout(() => record(json), 300)
  })

  function record(json: string) {
    pending = undefined
    if (json === history[at]) return
    history = history.slice(0, at + 1)
    history.push(json)
    if (history.length > 300) history.shift()
    at = history.length - 1
    historyLength = history.length
  }

  function flush() {
    if (pending !== undefined && manifest) {
      clearTimeout(pending)
      record(JSON.stringify(manifest))
    }
  }

  function undo() {
    flush()
    if (at > 0) manifest = JSON.parse(history[--at])
  }

  function redo() {
    flush()
    if (at < history.length - 1) manifest = JSON.parse(history[++at])
  }

  function say(text: string) {
    message = text
    setTimeout(() => {
      if (message === text) message = null
    }, 6000)
  }

  function save() {
    if (!manifest) return
    const problem = manifest.lines.find((l) => !(l.end > l.start))
    if (problem) {
      net.showError(`The line at ${clock(problem.start)} ends before it starts`)
      selected = problem.id
      return
    }
    net.send({ type: 'save_manifest', clip: clipId, manifest: $state.snapshot(manifest) as Manifest })
    saved = JSON.stringify(manifest)
  }

  function leave() {
    if (dirty && !confirm('Leave without saving your changes?')) return
    close()
  }

  // Playback.

  function timeUpdate() {
    if (!video) return
    now = video.currentTime
    if (stopAt !== null && now >= stopAt) {
      video.pause()
      stopAt = null
    }
  }

  // Smooth playhead while playing.
  $effect(() => {
    if (!playing) return
    let frame = 0
    const tick = () => {
      if (video) timeUpdate()
      frame = requestAnimationFrame(tick)
    }
    frame = requestAnimationFrame(tick)
    return () => cancelAnimationFrame(frame)
  })

  function seek(t: number) {
    t = Math.max(0, Math.min(duration, t))
    if (video) video.currentTime = t
    now = t
  }

  function playFrom(from: number, to: number | null) {
    if (!video) return
    video.currentTime = Math.max(0, from)
    stopAt = to
    video.play()
  }

  function playLine(line: Line) {
    selected = line.id
    playFrom(line.start - 0.3, line.end + 0.3)
  }

  function togglePlay() {
    if (!video) return
    stopAt = null
    if (video.paused) video.play()
    else video.pause()
  }

  // Characters.

  function addCharacter() {
    if (!manifest) return
    const id = newId()
    manifest.characters.push({
      id,
      name: `Character ${manifest.characters.length + 1}`,
      color: nextColor(manifest.characters.map((c) => c.color)),
      still: null,
    })
    return id
  }

  function removeCharacter(id: string) {
    if (!manifest) return
    const used = manifest.lines.filter((l) => l.character === id).length
    if (used && !confirm(`This character has ${used} lines. Delete them too?`)) return
    manifest.lines = manifest.lines.filter((l) => l.character !== id)
    manifest.characters = manifest.characters.filter((c) => c.id !== id)
  }

  /** Gives all of one character's lines to another, and removes the first: for one person heard as two. */
  function mergeCharacter(from: string, into: string) {
    if (!manifest || from === into) return
    const source = manifest.characters.find((c) => c.id === from)
    const target = manifest.characters.find((c) => c.id === into)
    if (!source || !target) return
    let moved = 0
    for (const l of manifest.lines) {
      if (l.character === from) {
        l.character = into
        moved++
      }
    }
    target.still ??= source.still
    manifest.characters = manifest.characters.filter((c) => c.id !== from)
    say(`${source.name}'s ${moved} line${moved === 1 ? '' : 's'} now belong to ${target.name}. Undo (Ctrl Z) splits them again.`)
  }

  /** The character new lines get: the selected line's, or the first. */
  function defaultCharacter(): string {
    return (selectedLine?.character ?? manifest!.characters[0]?.id) || addCharacter()!
  }

  /** Uses the current frame as a character's picture. */
  /** The character whose picture is being picked from the frame. */
  let cropping = $state<string | null>(null)
  const croppingCharacter = $derived(manifest?.characters.find((c) => c.id === cropping))

  function pickPicture(characterId: string) {
    if (!video || !video.videoWidth) return
    video.pause()
    cropping = characterId
  }

  async function savePicture(characterId: string, picture: Blob) {
    cropping = null
    const response = await fetch(`/api/clips/${clipId}/stills`, { method: 'POST', headers: { 'content-type': 'image/jpeg' }, body: picture })
    if (!response.ok) {
      net.showError(await response.text())
      return
    }
    const { file } = await response.json()
    const character = manifest?.characters.find((c) => c.id === characterId)
    if (character) character.still = file
  }

  // Lines.

  const round = (t: number) => Math.round(t * 100) / 100

  function addLine(start = now, end = now + 2, text = '') {
    if (!manifest) return
    const line: Line = { id: newId(), character: defaultCharacter(), start: round(start), end: round(Math.min(duration, end)), text }
    manifest.lines.push(line)
    selected = line.id
    return line
  }

  function removeLine(id: string) {
    if (!manifest) return
    manifest.lines = manifest.lines.filter((l) => l.id !== id)
    if (selected === id) selected = null
  }

  /** The line under the playhead: the selected one if it is, else any. */
  function lineAtPlayhead(): Line | null {
    if (selectedLine && selectedLine.start < now && selectedLine.end > now) return selectedLine
    return sorted.find((l) => l.start < now && l.end > now) ?? null
  }

  /** Splits a line at `t`: the first part keeps `before`, a new line gets `after`. */
  function splitAt(line: Line, t: number, before: string, after: string) {
    if (!manifest || t <= line.start + 0.05 || t >= line.end - 0.05) return
    const second: Line = { id: newId(), character: line.character, start: round(t), end: line.end, text: after.trim() }
    line.end = round(t)
    line.text = before.trim()
    manifest.lines.push(second)
    selected = second.id
    words = null
  }

  /** Splits the line under the playhead there, and its text at the word nearest it. */
  async function splitAtPlayhead() {
    const line = lineAtPlayhead()
    if (!line) {
      say('Move the playhead into a line to split it')
      return
    }
    const t = now
    if (!line.text.trim()) {
      splitAt(line, t, '', '')
      return
    }
    const timed = await wordsOf(line)
    if (timed && timed.length > 1) {
      let best = 1
      for (let i = 1; i < timed.length; i++) if (Math.abs(timed[i].start - t) < Math.abs(timed[best].start - t)) best = i
      splitAt(line, t, join(timed.slice(0, best)), join(timed.slice(best)))
    } else {
      // No word times: split the text in proportion, at a space.
      const share = (t - line.start) / (line.end - line.start)
      const text = line.text
      let cut = Math.round(text.length * share)
      const space = [text.lastIndexOf(' ', cut), text.indexOf(' ', cut)].filter((i) => i > 0)
      if (space.length) cut = space.reduce((a, b) => (Math.abs(a - cut) <= Math.abs(b - cut) ? a : b))
      splitAt(line, t, text.slice(0, cut), text.slice(cut))
    }
  }

  const join = (w: Word[]) => w.map((x) => x.text).join(' ')

  /** Splits a line where word `i` starts: the program finds the time. */
  function splitAtWord(line: Line, timed: Word[], i: number) {
    splitAt(line, timed[i].start, join(timed.slice(0, i)), join(timed.slice(i)))
  }

  function mergeWithNext(line: Line) {
    if (!manifest) return
    const next = sorted[sorted.findIndex((l) => l.id === line.id) + 1]
    if (!next) {
      say('There is no line after this one')
      return
    }
    line.end = Math.max(line.end, next.end)
    line.text = [line.text.trim(), next.text.trim()].filter(Boolean).join(' ')
    removeLine(next.id)
    selected = line.id
  }

  function wordKey(line: Line) {
    return `${line.start}|${line.end}|${line.text}`
  }

  /** When each word of a line is spoken, from the speech model. */
  async function wordsOf(line: Line): Promise<Word[] | null> {
    if (!manifest?.has_audio || !line.text.trim()) return null
    const key = wordKey(line)
    if (words?.line === line.id && words.key === key) return words.words
    loadingWords = line.id
    try {
      const response = await fetch(`/api/clips/${clipId}/words`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ start: line.start, end: line.end, text: line.text, model }),
      })
      if (!response.ok) throw new Error(await response.text())
      const timed: Word[] = await response.json()
      words = { line: line.id, key, words: timed }
      return timed
    } catch (e) {
      net.showError(`Could not time the words: ${(e as Error).message}`)
      return null
    } finally {
      loadingWords = null
    }
  }

  async function showWords(line: Line) {
    if (words?.line === line.id && words.key === wordKey(line)) {
      words = null
      return
    }
    selected = line.id
    await wordsOf(line)
  }

  function addCut() {
    if (!manifest) return
    if (!manifest.cuts.some((c) => Math.abs(c - now) < 0.1)) manifest.cuts = [...manifest.cuts, round(now)].sort((a, b) => a - b)
  }

  async function findLines() {
    if (!manifest) return
    busy = 'Finding lines'
    try {
      const response = await fetch(`/api/clips/${clipId}/find-lines`)
      if (!response.ok) throw new Error(await response.text())
      const segments: Segment[] = await response.json()
      const free = segments.filter((s) => !manifest!.lines.some((l) => l.start < s.end && l.end > s.start))
      if (free.length === 0) say('No new speech found outside the lines you have')
      for (const s of free) addLine(s.start, s.end)
    } catch (e) {
      net.showError(`Finding lines failed: ${(e as Error).message}`)
    } finally {
      busy = null
    }
  }

  /** Fills in empty lines and adds a line for each sentence or sound not covered yet. */
  async function transcribe() {
    if (!manifest) return
    busy = 'Transcribing'
    try {
      const response = await fetch(`/api/clips/${clipId}/transcribe?model=${encodeURIComponent(model)}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify($state.snapshot(manifest.lines)),
      })
      if (!response.ok) throw new Error(await response.text())
      const heard: TranscriptLine[] = await response.json()
      let filled = 0
      let added = 0
      for (const h of heard) {
        if (h.line) {
          const own = manifest.lines.find((l) => l.id === h.line)
          if (own && !own.text.trim()) {
            own.text = h.text
            filled++
          }
          continue
        }
        if (manifest.lines.some((l) => l.start < h.end && l.end > h.start)) continue
        addLine(h.start, h.end, h.text)
        added++
      }
      const done = `Added ${added} line${added === 1 ? '' : 's'}${filled ? ` and filled in ${filled}` : ''}`
      loadModels()
      if (filled + added === 0) {
        say('No new speech found')
      } else if (manifest.characters.length <= 1 && manifest.lines.length > 1) {
        // Nobody has set up characters yet: guess them from the voices.
        busy = 'Listening for who is talking'
        const found = await guessSpeakers(voiceCount || null)
        say(`${done}, and heard ${found} voice${found === 1 ? '' : 's'}. Name the characters, and check who says each line.`)
      } else {
        say(`${done}. Check who says each one.`)
      }
    } catch (e) {
      net.showError(`Transcribing failed: ${(e as Error).message}`)
    } finally {
      busy = null
    }
  }

  // Who is talking: lines grouped by voice, each group given a character.
  let voiceCount = $state(0)

  /** Gives each line the character whose voice it is. Returns how many voices there were. */
  async function guessSpeakers(count: number | null): Promise<number> {
    if (!manifest || manifest.lines.length === 0) return 0
    const lines = sorted
    try {
      const response = await fetch(`/api/clips/${clipId}/speakers`, {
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
        const character = kept && manifest.characters.some((c) => c.id === kept) ? kept : addCharacter()!
        claimed.add(character)
        for (const l of group) l.character = character
      }
      return groups.size
    } catch (e) {
      net.showError(`Telling the voices apart failed: ${(e as Error).message}`)
      return 0
    }
  }

  async function whoIsTalking() {
    busy = 'Listening for who is talking'
    try {
      const found = await guessSpeakers(voiceCount || null)
      if (found) say(`Heard ${found} voice${found === 1 ? '' : 's'}: each has its own character now. Undo (Ctrl Z) puts the lines back.`)
    } finally {
      busy = null
    }
  }

  // Cutting the clip itself.

  async function cutClip(parts: CutPart[], replace: boolean) {
    if (!manifest) return
    const response = await fetch(`/api/clips/${clipId}/cut`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ manifest: $state.snapshot(manifest), parts, replace }),
    })
    if (!response.ok) {
      net.showError(await response.text())
      return
    }
    if (replace) {
      close()
    } else {
      say(`Making ${parts.length === 1 ? 'a new clip' : `${parts.length} new clips`}; ${parts.length === 1 ? 'it appears' : 'they appear'} in the clip list`)
    }
  }

  const title = () => manifest!.title.trim() || 'Clip'
  const hasRange = $derived(range.start !== null && range.end !== null && range.end - range.start >= 0.5)

  function newClipFromRange() {
    if (!hasRange) return
    cutClip([{ start: range.start!, end: range.end!, title: `${title()} (${clock(range.start!, 0)}–${clock(range.end!, 0)})` }], false)
  }

  function trimToRange() {
    if (!hasRange || !confirm(`Keep only ${clock(range.start!)}–${clock(range.end!)} of "${title()}"? Lines and cuts outside it are dropped.`)) return
    cutClip([{ start: range.start!, end: range.end!, title: title() }], true)
  }

  function splitClipHere() {
    if (now < 0.5 || now > duration - 0.5) {
      say('Move the playhead to where the clip should be split')
      return
    }
    if (!confirm(`Split "${title()}" at ${clock(now)} into two clips? The two parts replace it.`)) return
    cutClip(
      [
        { start: 0, end: now, title: `${title()} 1` },
        { start: now, end: duration, title: `${title()} 2` },
      ],
      true,
    )
  }

  // Moving around, the way video editors do.

  const FRAME = 1 / 25

  /** Selects a line and moves the playhead to its start. */
  function goTo(line: Line | undefined) {
    if (!line) return
    selected = line.id
    seek(line.start)
  }

  function nextLine(step: 1 | -1) {
    if (step > 0) goTo(sorted.find((l) => l.start > now + 0.01))
    else goTo([...sorted].reverse().find((l) => l.start < now - 0.01))
  }

  /** L plays, and plays faster each time it is pressed again; K stops. */
  function shuttle() {
    if (!video) return
    stopAt = null
    if (video.paused) {
      video.playbackRate = 1
      video.play()
    } else {
      video.playbackRate = Math.min(4, video.playbackRate * 2)
    }
  }

  function pause() {
    if (!video) return
    video.pause()
    video.playbackRate = 1
  }

  function markIn() {
    range.start = round(now)
    if (range.end !== null && range.end <= range.start) range.end = null
  }

  function markOut() {
    range.end = round(now)
    if (range.start !== null && range.start >= range.end) range.start = null
  }

  function newCharacterFor(line: Line) {
    const id = addCharacter()
    if (id) line.character = id
    tab = 'characters'
  }

  // The selected line stays in view in the list.
  $effect(() => {
    if (!selected) return
    document.querySelector(`[data-line="${selected}"]`)?.scrollIntoView({ block: 'nearest' })
  })

  // Keys.

  function onKey(e: KeyboardEvent) {
    const ctrl = e.ctrlKey || e.metaKey
    const key = e.key.toLowerCase()
    if (ctrl && key === 's') {
      e.preventDefault()
      save()
      return
    }
    if ((e.target as HTMLElement).closest('input, textarea, select')) return
    if (ctrl) {
      if (key === 'z') {
        e.preventDefault()
        if (e.shiftKey) redo()
        else undo()
      } else if (key === 'y') {
        e.preventDefault()
        redo()
      } else if (key === 'b' || key === 'k') {
        // Blade, as in Resolve and Premiere.
        e.preventDefault()
        splitAtPlayhead()
      }
      return
    }
    if (e.altKey) return
    const line = selectedLine
    const handled = (() => {
      switch (key) {
        case ' ':
          togglePlay()
          return true
        case 'l':
          shuttle()
          return true
        case 'k':
          pause()
          return true
        case 'j':
          seek(now - 2)
          return true
        case 'arrowleft':
          seek(now - (e.shiftKey ? 1 : FRAME))
          return true
        case 'arrowright':
          seek(now + (e.shiftKey ? 1 : FRAME))
          return true
        case 'arrowup':
          nextLine(-1)
          return true
        case 'arrowdown':
          nextLine(1)
          return true
        case 'home':
          seek(0)
          return true
        case 'end':
          seek(duration)
          return true
        case 'a':
          addLine()
          return true
        case 's':
          splitAtPlayhead()
          return true
        case 'm':
          if (line) mergeWithNext(line)
          return true
        case 'c':
          addCut()
          return true
        case 'i':
          markIn()
          return true
        case 'o':
          markOut()
          return true
        case 'x':
          range = { start: null, end: null }
          return true
        case 'p':
          if (line) playLine(line)
          return true
        case '[':
          if (line && now < line.end) line.start = round(now)
          return true
        case ']':
          if (line && now > line.start) line.end = round(now)
          return true
        case 'delete':
        case 'backspace':
          if (line) removeLine(line.id)
          return true
        case '+':
        case '=':
          timeline?.zoomBy(1.5)
          return true
        case '-':
          timeline?.zoomBy(1 / 1.5)
          return true
        case '\\':
          timeline?.zoomFit()
          return true
        case '?':
          showKeys = !showKeys
          return true
        case 't':
          big = !big
          return true
        case 'escape':
          selected = null
          words = null
          showKeys = false
          return true
      }
      if (/^[1-9]$/.test(key) && line && manifest) {
        const c = manifest.characters[Number(key) - 1]
        if (c) line.character = c.id
        return true
      }
      return false
    })()
    if (handled) e.preventDefault()
  }

  const keys: [string, [string, string][]][] = [
    [
      'Playback',
      [
        ['Space', 'Play / pause'],
        ['J K L', 'Back 2 s / stop / play (again: faster)'],
        ['← →', 'One frame (Shift: 1 s)'],
        ['↑ ↓', 'Previous / next line'],
        ['Home End', 'Start / end of the clip'],
        ['P', 'Play the selected line'],
      ],
    ],
    [
      'Lines',
      [
        ['A', 'Add a line at the playhead'],
        ['S  Ctrl B', 'Split the line at the playhead'],
        ['M', 'Merge with the next line'],
        ['[ ]', 'Set start / end to the playhead'],
        ['1–9', 'Give the line to character 1–9'],
        ['Delete', 'Delete the line'],
      ],
    ],
    [
      'Clip',
      [
        ['C', 'Mark a scene cut'],
        ['I O', 'Mark in / out'],
        ['X', 'Clear in / out'],
        ['+ − \\', 'Zoom in / out / fit'],
        ['T', 'Bigger or smaller timeline'],
        ['Ctrl Z  Ctrl Y', 'Undo / redo'],
        ['Ctrl S', 'Save'],
      ],
    ],
  ]
</script>

<svelte:window onkeydown={onKey} />

{#if !manifest}
  <p class="muted">Loading…</p>
{:else}
  <div class="stack">
    <div class="row spread">
      <div class="row">
        <button onclick={leave}>← Back</button>
        <input class="title" bind:value={manifest.title} maxlength="100" title="Clip title" />
      </div>
      <div class="row">
        {#if working && summary?.status.state === 'working'}
          <span class="small muted">{summary.status.task}… {Math.round(summary.status.progress * 100)}%</span>
        {:else if busy}
          <span class="small muted">{busy}…</span>
        {:else if manifest.has_audio && !summary?.separated}
          <button
            onclick={() => net.send({ type: 'separate', clip: clipId })}
            title="Pull the voices away from the music and effects, so players' takes replace only the voices"
          >
            Isolate voices
          </button>
        {:else if summary?.separated}
          <span class="badge good" title="Players' takes replace only the voices; music and effects stay">✓ Voices isolated</span>
        {/if}
        <button title="Undo (Ctrl Z)" disabled={at <= 0} onclick={undo}>↶</button>
        <button title="Redo (Ctrl Y)" disabled={at >= historyLength - 1} onclick={redo}>↷</button>
        <button class="primary" disabled={!dirty} onclick={save} title="Ctrl S">{dirty ? 'Save' : 'Saved'}</button>
      </div>
    </div>
    {#if message}<p class="notice small">{message}</p>{/if}

    <div class="editor" class:big>
      <section class="stack">
        <div class="video" bind:this={stage}>
          <!-- svelte-ignore a11y_media_has_caption, a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <video
            bind:this={video}
            bind:muted
            bind:volume={level}
            src={clipFile(clipId, 'video.mp4')}
            preload="auto"
            ontimeupdate={timeUpdate}
            onseeked={timeUpdate}
            onplay={() => (playing = true)}
            onpause={() => (playing = false)}
            onclick={togglePlay}
          ></video>
          {#if speakingNow.length}
            <div class="captions">
              {#each speakingNow as line (line.id)}
                <Caption character={manifest.characters.find((c) => c.id === line.character)} text={line.text} {clipId} />
              {/each}
            </div>
          {/if}
        </div>
        <div class="transport">
          <button class="primary play" onclick={togglePlay} title="Play or pause (Space)">{playing ? '❚❚ Pause' : '▶ Play'}</button>
          <Scrub {duration} {now} lines={manifest.lines} characters={manifest.characters} onseek={seek} live />
          <button class="icon" onclick={() => (muted = !muted)} title={muted ? 'Turn the sound on' : 'Mute'} aria-label="Mute">{muted ? '🔇' : '🔊'}</button>
          <input class="level" type="range" min="0" max="1" step="0.05" bind:value={level} aria-label="Volume" />
          <Fullscreen target={stage} />
        </div>

        {#if !big}{@render editArea()}{/if}

        <details class="panel more">
          <summary><b>More clip tools</b> <span class="muted small">split the clip in two, scene cuts</span></summary>
          <div class="stack">
            <div class="row">
              <button class="small" onclick={splitClipHere} title="Split the clip into two clips at the playhead">Split clip at playhead</button>
              <span class="muted small">To join clips, use "Join clips" in your clip list.</span>
            </div>
            <div class="stack">
              <span class="small"><b>Scene cuts</b> <span class="muted">· where the picture changes shot, shown on the timeline</span></span>
              {#if manifest.cuts.length === 0}
                <p class="muted small">None yet. Press C where the picture cuts to a new shot.</p>
              {/if}
              <div class="row">
                {#each manifest.cuts as cut (cut)}
                  <span class="badge">
                    <button class="link" onclick={() => seek(cut)}>{clock(cut, 2)}</button>
                    <button class="link" title="Remove" onclick={() => (manifest!.cuts = manifest!.cuts.filter((c) => c !== cut))}>×</button>
                  </span>
                {/each}
              </div>
            </div>
          </div>
        </details>
      </section>

      <section class="panel side">
        <div class="tabs">
          <button class:on={tab === 'lines'} onclick={() => (tab = 'lines')}>Lines <span class="count">{manifest.lines.length}</span></button>
          <button class:on={tab === 'characters'} onclick={() => (tab = 'characters')}>
            Characters <span class="count">{manifest.characters.length}</span>
          </button>
        </div>

        {#if tab === 'characters'}
          <div class="stack pane">
            {#each manifest.characters as ch, i (ch.id)}
              <div class="character">
                <div class="row top">
                  <kbd title="Press {i + 1} to give the selected line to {ch.name}">{i + 1}</kbd>
                  <button class="face" onclick={() => pickPicture(ch.id)} title="Pick {ch.name}'s picture from the paused frame">
                    <CharacterAvatar character={ch} {clipId} />
                  </button>
                  <input class="grow" bind:value={ch.name} maxlength="40" aria-label="Character name" />
                  <input type="color" bind:value={ch.color} title="Colour" />
                  <button class="small danger" onclick={() => removeCharacter(ch.id)} title="Delete {ch.name}">✕</button>
                </div>
                <div class="row small tools">
                  <span class="muted small">{manifest.lines.filter((l) => l.character === ch.id).length} lines</span>
                  <button class="small" onclick={() => pickPicture(ch.id)} title="Pause on a good shot of {ch.name}, then pick their face from the frame">
                    📷 Picture from frame
                  </button>
                {#if manifest.characters.length > 1}
                  <select
                    class="small merge"
                    value=""
                    title="Same person as another character? Give all {ch.name}'s lines to them"
                    onchange={(e) => {
                      const into = (e.currentTarget as HTMLSelectElement).value
                      ;(e.currentTarget as HTMLSelectElement).value = ''
                      if (into) mergeCharacter(ch.id, into)
                    }}
                  >
                    <option value="">Merge into…</option>
                    {#each manifest.characters.filter((c) => c.id !== ch.id) as other (other.id)}<option value={other.id}>{other.name}</option>{/each}
                  </select>
                {/if}
                </div>
              </div>
            {/each}
            <button onclick={addCharacter}>＋ Add a character</button>
            <p class="muted small">
              Players pick a character in the lobby. Pause on a good shot of someone and press 📷 to pick their face from the frame.
              If one person ended up as two characters, use "Merge into…" to make them one.
              Press 1–9 to give the selected line to a character.
            </p>
          </div>
        {:else}
          <div class="stack pane">
            {#if manifest.has_audio}
              {#if manifest.lines.length === 0}
                <div class="start stack">
                  <h3>Let the computer write the lines</h3>
                  <p class="small muted">
                    It listens to the clip, adds a line for each sentence and works out who says it. Grunts and other sounds become "(sound)" lines.
                    {#if !summary?.separated}Voices are isolated first, which makes it far more accurate.{/if}
                  </p>
                  <label class="row small">How many people talk? {@render peopleCount()}</label>
                  <button class="primary big" disabled={!!busy || working} onclick={transcribe}>✨ Transcribe</button>
                  <p class="small muted">Or play the clip and press <kbd>A</kbd> wherever someone speaks.</p>
                </div>
              {:else}
                <div class="row">
                  <button class="primary small" disabled={!!busy || working} onclick={transcribe} title="Fill in empty lines, and add lines for speech and sounds not covered yet. Lines with text are left alone.">
                    ✨ Transcribe
                  </button>
                  <button class="small" disabled={!!busy || working} onclick={findLines} title="Add an empty line for each stretch of speech not covered yet">
                    Only find where people speak
                  </button>
                </div>
                <div class="row">
                  <button class="small" disabled={!!busy || working} onclick={whoIsTalking} title="Listen to every line's voice, and give the lines of each voice to one character">
                    👥 Who's talking?
                  </button>
                  {@render peopleCount()}
                </div>
              {/if}
              <details class="small">
                <summary class="muted">Speech model: {modelInfo?.name ?? model}</summary>
                <div class="stack model">
                  <select bind:value={model} title="Speech model">
                    {#each models as m (m.id)}
                      <option value={m.id}>
                        {m.name} · {m.size_mb >= 1000 ? `${(m.size_mb / 1000).toFixed(1)} GB` : `${m.size_mb} MB`}{m.downloaded ? '' : ' (downloads first)'}
                      </option>
                    {/each}
                  </select>
                  {#if modelInfo}<span class="muted">{modelInfo.note}</span>{/if}
                  {#if manifest.lines.length === 0}
                    <button class="small" disabled={!!busy || working} onclick={findLines} title="Add an empty line for each stretch of speech">
                      Only find where people speak
                    </button>
                  {/if}
                </div>
              </details>
            {:else if manifest.lines.length === 0}
              <p class="muted small">This clip has no sound. Play it and press <kbd>A</kbd> wherever someone should speak.</p>
            {/if}

            <div class="list">
              {#each sorted as line (line.id)}
                {@const ch = manifest.characters.find((c) => c.id === line.character)}
                {@const timed = words?.line === line.id && words.key === wordKey(line) ? words.words : null}
                {@const open = selected === line.id}
                <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
                <div
                  class="line"
                  class:selected={open}
                  style:--color={ch?.color}
                  data-line={line.id}
                  data-text={line.text}
                  data-start={line.start}
                  data-character={ch?.name}
                  onclick={() => !open && goTo(line)}
                >
                  {#if !open}
                    <div class="row compact">
                      {#if ch}<CharacterAvatar character={ch} {clipId} size={1.5} />{/if}
                      <span class="muted small at">{clock(line.start)}</span>
                      <span class="preview" class:empty={!line.text.trim()}>{line.text.trim() || 'No text yet'}</span>
                      {#if line.end <= line.start}<span class="badge bad">!</span>{/if}
                    </div>
                  {:else}
                    <div class="chips">
                      {#each manifest.characters as c, i (c.id)}
                        <button
                          class="chip"
                          class:on={line.character === c.id}
                          style:--color={c.color}
                          title="{c.name} says this ({i + 1})"
                          onclick={() => (line.character = c.id)}
                        >
                          <span class="dot"></span>{c.name}
                        </button>
                      {/each}
                      <button class="chip" onclick={() => newCharacterFor(line)} title="Add a character and give them this line">＋</button>
                    </div>
                    {#if timed}
                      <div class="words">
                        {#each timed as w, i (i)}
                          {#if i > 0}
                            <button
                              class="splitter"
                              title="Split here, at {clock(w.start, 2)}"
                              onclick={(e) => {
                                e.stopPropagation()
                                splitAtWord(line, timed, i)
                              }}>✂</button
                            >
                          {/if}
                          <button
                            class="word"
                            title="{clock(w.start, 2)}–{clock(w.end, 2)}: play"
                            onclick={(e) => {
                              e.stopPropagation()
                              playFrom(w.start - 0.05, w.end + 0.1)
                            }}>{w.text}</button
                          >
                        {/each}
                      </div>
                      <p class="muted small">Click ✂ between two words to split the line there. Click a word to hear it.</p>
                    {/if}
                    <textarea rows="2" placeholder="What they say" bind:value={line.text}></textarea>
                    {#if line.text.trim() === '(sound)'}
                      <p class="muted small">A sound, not words: players make it however they like.</p>
                    {/if}
                    <div class="row small times">
                      <span>Start</span>
                      <input type="number" step="0.05" min="0" bind:value={line.start} aria-label="Start (seconds)" />
                      <button class="small" title="Set to the playhead ([)" onclick={() => (line.start = round(now))}>Now</button>
                      <span>End</span>
                      <input type="number" step="0.05" min="0" bind:value={line.end} aria-label="End (seconds)" />
                      <button class="small" title="Set to the playhead (])" onclick={() => (line.end = round(now))}>Now</button>
                    </div>
                    {#if line.end <= line.start}<span class="badge bad">Ends before it starts</span>{/if}
                    <div class="row">
                      <button class="small" onclick={() => playLine(line)} title="P">▶ Play</button>
                      {#if manifest.has_audio && line.text.trim()}
                        <button
                          class="small"
                          class:active={!!timed}
                          disabled={loadingWords === line.id}
                          onclick={() => showWords(line)}
                          title="Pick a word to split the line at: the program finds when it is spoken"
                        >
                          {loadingWords === line.id ? 'Timing words…' : '✂ Split at a word'}
                        </button>
                      {/if}
                      <button class="small" onclick={() => mergeWithNext(line)} title="Merge with the next line (M)">Merge ↓</button>
                      <span class="grow"></span>
                      <button class="small danger" onclick={() => removeLine(line.id)} title="Delete">Delete</button>
                    </div>
                  {/if}
                </div>
              {/each}
            </div>
            {#if manifest.lines.length > 0}
              <p class="muted small">Click a line to edit it. ↑ ↓ move between lines.</p>
            {/if}
          </div>
        {/if}
      </section>
    </div>
    {#if big}
      <div class="stack wide">
        {@render editArea()}
      </div>
    {/if}
  </div>
{/if}

{#snippet peopleCount()}
  <select class="small" bind:value={voiceCount} title="How many people talk in this clip: lines are split into that many characters">
    <option value={0}>Work out how many</option>
    {#each [1, 2, 3, 4, 5, 6, 7, 8] as n (n)}<option value={n}>{n} {n === 1 ? 'person' : 'people'}</option>{/each}
  </select>
{/snippet}

{#snippet editArea()}
        <div class="toolbar">
          <span class="time" title="Playhead">{clock(now, 2)}</span>
          <div class="group">
            <button class="tool" onclick={() => addLine()} title="Add a line at the playhead (A)">＋ Line <kbd>A</kbd></button>
            <button class="tool" onclick={splitAtPlayhead} title="Split the line under the playhead; its words go where they are spoken (S or Ctrl B)">
              ✂ Split <kbd>S</kbd>
            </button>
            <button class="tool" disabled={!selectedLine} onclick={() => selectedLine && mergeWithNext(selectedLine)} title="Merge the selected line with the next one (M)">
              ⇣ Merge <kbd>M</kbd>
            </button>
          </div>
          <div class="group">
            <button class="tool" onclick={addCut} title="Mark a scene cut: recording starts from the cut before a line (C)">Scene cut <kbd>C</kbd></button>
          </div>
          <div class="group">
            <button class="tool" onclick={markIn} title="Mark in (I)">In <kbd>I</kbd></button>
            <button class="tool" onclick={markOut} title="Mark out (O)">Out <kbd>O</kbd></button>
          </div>
        </div>

        {#if manifest}
          <Timeline bind:this={timeline} bind:manifest bind:selected {duration} {now} {playing} {waveform} {range} {seek} lanes={big} />
        {/if}

        <div class="row under">
          {#if range.start !== null || range.end !== null}
          <div class="rangebar row small">
            <b>In</b> {range.start === null ? '–' : clock(range.start, 2)}
            <b>Out</b> {range.end === null ? '–' : clock(range.end, 2)}
            {#if hasRange}<span class="muted">({(range.end! - range.start!).toFixed(1)} s)</span>{/if}
            <span class="grow"></span>
            <button class="small" disabled={!hasRange} onclick={newClipFromRange} title="Copy the part between in and out to a new clip, with its lines">
              Extract to new clip
            </button>
            <button class="small" disabled={!hasRange} onclick={trimToRange} title="Keep only the part between in and out">Trim clip to in–out</button>
            <button class="small" onclick={() => (range = { start: null, end: null })} title="Clear in and out (X)">Clear</button>
          </div>
          {:else}
            <span class="muted small hint">
              {big
                ? "Drag a line's bar to move it, its ends to trim it, or up and down to give it to another character. Drag anywhere else to scrub."
                : "Drag a line's bar to move it, or its ends to trim it. Drag anywhere else to scrub."}
            </span>
          {/if}
          <div class="row zoom">
            <button class="tool" onclick={() => timeline?.zoomBy(1 / 1.5)} title="Zoom out (−)">−</button>
            <button class="tool" onclick={() => timeline?.zoomFit()} title="Fit the whole clip (\)">Fit</button>
            <button class="tool" onclick={() => timeline?.zoomBy(1.5)} title="Zoom in (+)">+</button>
            <button class="tool" class:active={big} onclick={() => (big = !big)} title="A bigger timeline across the page, with a row for each character (T)">
              {big ? '⤡ Smaller timeline' : '⤢ Bigger timeline'}
            </button>
            <button class="tool" class:active={showKeys} onclick={() => (showKeys = !showKeys)} title="Keyboard shortcuts (?)">⌨ Shortcuts</button>
          </div>
        </div>

        {#if showKeys}
          <div class="panel keys small">
            {#each keys as [group, list] (group)}
              <div class="stack">
                <b>{group}</b>
                {#each list as [k, what] (k)}<span class="row"><kbd>{k}</kbd> {what}</span>{/each}
              </div>
            {/each}
          </div>
        {/if}
{/snippet}

{#if cropping && croppingCharacter && video}
  {@const id = cropping}
  <PictureCrop
    {video}
    name={croppingCharacter.name}
    color={croppingCharacter.color}
    done={(picture) => savePicture(id, picture)}
    close={() => (cropping = null)}
  />
{/if}

<style>
  .editor {
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(22rem, 2fr);
    gap: 1.2rem;
    align-items: start;
  }
  @media (max-width: 900px) {
    .editor {
      grid-template-columns: 1fr;
    }
  }
  /* The big timeline: the video and lines shrink to leave it room. */
  .editor.big .video {
    aspect-ratio: auto;
    height: 40vh;
  }
  .editor.big .side {
    max-height: calc(40vh + 4.5rem);
  }
  .title {
    font-size: 1.1rem;
    font-weight: 700;
    min-width: 16rem;
  }
  .grow {
    flex: 1;
    min-width: 0.5rem;
  }
  .transport .level {
    width: 5rem;
  }
  .transport .icon {
    width: 2.4rem;
    padding-inline: 0;
  }
  .notice {
    margin: 0;
    padding: 0.4rem 0.7rem;
    border-radius: 8px;
    background: var(--panel-2);
    border: 1px solid var(--line);
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.35rem;
    padding: 0.3rem 0.4rem;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 10px;
  }
  .time {
    min-width: 4.4rem;
    font: 600 0.95rem/1 ui-monospace, 'SF Mono', Menlo, monospace;
    color: var(--accent-2);
  }
  .group {
    display: flex;
    gap: 0.1rem;
    padding-left: 0.35rem;
    border-left: 1px solid var(--line);
  }
  .tool {
    font-size: 0.85rem;
    padding: 0.25em 0.45em;
    background: none;
    border-color: transparent;
  }
  .tool:hover:not(:disabled),
  .tool.active {
    background: var(--panel-2);
    border-color: var(--line);
  }
  .tool kbd {
    opacity: 0.6;
    font-size: 0.7rem;
  }
  .under {
    flex-wrap: nowrap;
    align-items: center;
  }
  .under > :first-child {
    flex: 1;
    min-width: 0;
  }
  .zoom {
    gap: 0.1rem;
    flex: none;
  }
  .rangebar {
    padding: 0.35rem 0.6rem;
    border: 1px solid var(--accent-2);
    border-radius: 8px;
    background: color-mix(in srgb, var(--accent-2) 8%, var(--bg));
  }
  .hint {
    margin: 0;
  }
  .keys {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(14rem, 1fr));
    gap: 0.6rem 1.2rem;
  }
  .keys .stack {
    gap: 0.25rem;
  }
  kbd {
    display: inline-block;
    min-width: 1.6em;
    padding: 0 0.35em;
    border: 1px solid var(--line);
    border-bottom-width: 2px;
    border-radius: 4px;
    background: var(--panel-2);
    font: 600 0.8rem/1.5 inherit;
    text-align: center;
  }
  .more summary {
    cursor: pointer;
  }
  .more[open] summary {
    margin-bottom: 0.6rem;
  }
  .side {
    padding: 0;
    max-height: calc(100vh - 8rem);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .tabs {
    display: flex;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    flex: 1;
    justify-content: center;
    background: none;
    border: none;
    border-bottom: 2px solid transparent;
    border-radius: 0;
    padding: 0.7em;
    color: var(--muted);
  }
  .tabs button.on {
    color: var(--text);
    border-bottom-color: var(--accent);
  }
  .count {
    font-size: 0.75rem;
    background: var(--panel-2);
    border-radius: 999px;
    padding: 0 0.5em;
  }
  .pane {
    padding: 0.8rem 1rem;
    overflow: auto;
  }
  .start {
    text-align: center;
    align-items: center;
    padding: 1rem 0.5rem;
    border: 1px dashed var(--line);
    border-radius: 10px;
  }
  .start p {
    margin: 0;
  }
  .model {
    padding-top: 0.4rem;
  }
  details summary {
    cursor: pointer;
  }
  .character {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    padding: 0.5rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel-2);
  }
  .character .top {
    flex-wrap: nowrap;
  }
  .character input.grow {
    min-width: 4rem;
  }
  .character .tools {
    padding-left: 2.2rem;
  }
  .face {
    padding: 0;
    border: none;
    background: none;
    border-radius: 50%;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }
  .line {
    border: 1px solid var(--line);
    border-left: 4px solid var(--color, var(--line));
    border-radius: 8px;
    padding: 0.35rem 0.5rem;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    background: var(--panel-2);
    cursor: pointer;
  }
  .line:hover:not(.selected) {
    border-color: var(--muted);
    border-left-color: var(--color, var(--muted));
  }
  .line.selected {
    border-color: var(--accent);
    border-left-color: var(--color, var(--accent));
    padding: 0.6rem;
    cursor: default;
  }
  .compact {
    flex-wrap: nowrap;
    gap: 0.5rem;
  }
  .at {
    font-variant-numeric: tabular-nums;
    min-width: 2.6rem;
  }
  .preview {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .preview.empty {
    color: var(--muted);
    font-style: italic;
  }
  select.merge {
    width: 7.5rem;
  }
  select.small {
    font-size: 0.85rem;
    padding: 0.2em 0.4em;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.3rem;
  }
  .chip {
    font-size: 0.85rem;
    padding: 0.2em 0.7em;
    border-radius: 999px;
    background: var(--bg);
  }
  .chip .dot {
    width: 0.6rem;
    height: 0.6rem;
    border-radius: 50%;
    background: var(--color);
  }
  .chip.on {
    background: var(--color);
    border-color: var(--color);
    color: #15131b;
  }
  .chip.on .dot {
    background: #15131b;
  }
  .times {
    flex-wrap: nowrap;
  }
  .times input[type='number'] {
    width: 4.6rem;
  }
  button.active {
    border-color: var(--accent);
  }
  .words {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.15rem;
    padding: 0.3rem;
    background: var(--panel);
    border-radius: 6px;
  }
  .word {
    padding: 0.1em 0.35em;
    font-weight: 500;
    background: none;
    border-color: transparent;
  }
  .word:hover {
    border-color: var(--line);
  }
  .splitter {
    padding: 0 0.2em;
    font-size: 0.75rem;
    background: none;
    border: none;
    color: var(--muted);
    opacity: 0.5;
  }
  .splitter:hover {
    opacity: 1;
    color: var(--accent);
  }
  textarea {
    resize: vertical;
    width: 100%;
  }
  button.link {
    background: none;
    border: none;
    padding: 0 0.15em;
    color: inherit;
    font-weight: 600;
  }
</style>
