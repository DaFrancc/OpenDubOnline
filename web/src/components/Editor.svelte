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

  let { clipId, close }: { clipId: string; close: () => void } = $props()

  const summary = $derived(net.state!.clips.find((c) => c.id === clipId))
  let manifest = $state<Manifest | null>(null)
  let saved = $state('')
  let video = $state<HTMLVideoElement>()
  let timeline = $state<ReturnType<typeof Timeline>>()
  let now = $state(0)
  let playing = $state(false)
  let selected = $state<string | null>(null)
  let stillFor = $state('')
  let stopAt: number | null = null
  let busy = $state<string | null>(null)
  let message = $state<string | null>(null)
  let waveform = $state<number[]>([])
  let range = $state<{ start: number | null; end: number | null }>({ start: null, end: null })
  let showKeys = $state(false)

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
    stillFor = m.characters[0]?.id ?? ''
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
    stillFor = id
    return id
  }

  function removeCharacter(id: string) {
    if (!manifest) return
    const used = manifest.lines.filter((l) => l.character === id).length
    if (used && !confirm(`This character has ${used} lines. Delete them too?`)) return
    manifest.lines = manifest.lines.filter((l) => l.character !== id)
    manifest.characters = manifest.characters.filter((c) => c.id !== id)
  }

  /** The character new lines get: the selected line's, or the first. */
  function defaultCharacter(): string {
    return (selectedLine?.character ?? manifest!.characters[0]?.id) || addCharacter()!
  }

  async function captureStill() {
    if (!manifest || !video || !stillFor) return
    // A square from the middle of the frame.
    const side = Math.min(video.videoWidth, video.videoHeight)
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = Math.min(320, side)
    canvas.getContext('2d')!.drawImage(video, (video.videoWidth - side) / 2, (video.videoHeight - side) / 2, side, side, 0, 0, canvas.width, canvas.height)
    const blob = await new Promise<Blob | null>((r) => canvas.toBlob(r, 'image/jpeg', 0.85))
    if (!blob) return
    const response = await fetch(`/api/clips/${clipId}/stills`, { method: 'POST', headers: { 'content-type': 'image/jpeg' }, body: blob })
    if (!response.ok) {
      net.showError(await response.text())
      return
    }
    const { file } = await response.json()
    const character = manifest.characters.find((c) => c.id === stillFor)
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
      say(
        filled + added === 0
          ? 'No new speech found'
          : `Added ${added} line${added === 1 ? '' : 's'}${filled ? ` and filled in ${filled}` : ''}. Check who says each one.`,
      )
      loadModels()
    } catch (e) {
      net.showError(`Transcribing failed: ${(e as Error).message}`)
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
        case 'arrowleft':
          seek(now - (e.shiftKey ? 0.1 : 1))
          return true
        case 'arrowright':
          seek(now + (e.shiftKey ? 0.1 : 1))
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
          range.start = round(now)
          if (range.end !== null && range.end <= range.start) range.end = null
          return true
        case 'o':
          range.end = round(now)
          if (range.start !== null && range.start >= range.end) range.start = null
          return true
        case 'p':
        case 'l':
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
        case 'escape':
          selected = null
          words = null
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

  const keys: [string, string][] = [
    ['Space', 'play or pause'],
    ['← →', 'move 1 s (Shift: 0.1 s)'],
    ['A', 'add a line at the playhead'],
    ['S', 'split the line at the playhead'],
    ['M', 'merge the line with the next'],
    ['[ ]', 'start or end the line at the playhead'],
    ['1–9', 'give the line to character 1–9'],
    ['P', 'play the line'],
    ['Delete', 'delete the line'],
    ['C', 'mark a cut'],
    ['I O', 'mark in and out, to cut the clip'],
    ['+ −', 'zoom (or Ctrl + wheel)'],
    ['Ctrl Z / Ctrl Y', 'undo / redo'],
    ['Ctrl S', 'save'],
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
        <input class="title" bind:value={manifest.title} maxlength="100" />
      </div>
      <div class="row">
        {#if working && summary?.status.state === 'working'}
          <span class="small muted">{summary.status.task}… {Math.round(summary.status.progress * 100)}%</span>
        {:else if busy}
          <span class="small muted">{busy}…</span>
        {:else if manifest.has_audio && !summary?.separated}
          <button onclick={() => net.send({ type: 'separate', clip: clipId })} title="Split the voices from the music and effects, so takes replace only the voices">
            Separate voices
          </button>
        {:else if summary?.separated}
          <span class="badge good">voices separated</span>
        {/if}
        <button title="Undo (Ctrl Z)" disabled={at <= 0} onclick={undo}>↶</button>
        <button title="Redo (Ctrl Y)" disabled={at >= historyLength - 1} onclick={redo}>↷</button>
        <button class="primary" disabled={!dirty} onclick={save}>{dirty ? 'Save' : 'Saved'}</button>
      </div>
    </div>
    {#if message}<p class="notice small">{message}</p>{/if}

    <div class="editor">
      <section class="stack">
        <div class="video">
          <!-- svelte-ignore a11y_media_has_caption -->
          <video
            bind:this={video}
            src={clipFile(clipId, 'video.mp4')}
            controls
            preload="auto"
            ontimeupdate={timeUpdate}
            onseeked={timeUpdate}
            onplay={() => (playing = true)}
            onpause={() => (playing = false)}
          ></video>
        </div>

        <Timeline bind:this={timeline} bind:manifest bind:selected {duration} {now} {playing} {waveform} {range} {seek} />

        <div class="row">
          <span class="muted small time">{clock(now, 2)}</span>
          <button class="small" onclick={() => addLine()} title="A">Add a line</button>
          <button class="small" onclick={splitAtPlayhead} title="S: split the line under the playhead, its words where they are spoken">Split line here</button>
          <button class="small" onclick={addCut} title="C">Mark a cut</button>
          <span class="grow"></span>
          <button class="small" onclick={() => timeline?.zoomBy(1 / 1.5)} title="Zoom out (−)">−</button>
          <button class="small" onclick={() => timeline?.zoomBy(1.5)} title="Zoom in (+)">+</button>
          <button class="small" onclick={() => (showKeys = !showKeys)}>Keys</button>
        </div>
        {#if showKeys}
          <div class="panel keys small">
            {#each keys as [k, what] (k)}<span><kbd>{k}</kbd> {what}</span>{/each}
          </div>
        {/if}

        {#if manifest.has_audio}
          <div class="panel stack">
            <h3>Find the lines for me</h3>
            <div class="row">
              <button class="primary" disabled={!!busy || working} onclick={transcribe} title="Write out what is said, as lines: fills in empty lines, and adds lines for speech and sounds not covered yet">
                Transcribe
              </button>
              <select bind:value={model} title="Speech model">
                {#each models as m (m.id)}
                  <option value={m.id}>{m.name} · {m.size_mb >= 1000 ? `${(m.size_mb / 1000).toFixed(1)} GB` : `${m.size_mb} MB`}{m.downloaded ? '' : ' (downloads first)'}</option>
                {/each}
              </select>
              <button class="small" disabled={!!busy || working} onclick={findLines} title="Add an empty line for each stretch of speech not covered yet">Only find where people speak</button>
            </div>
            <p class="muted small">
              {#if modelInfo}{modelInfo.note}{/if}
              {#if !summary?.separated}Voices are separated from the music first, which makes transcribing far more accurate.{/if}
              Lines with text are left alone. Grunts and other sounds become "(sound)" lines.
            </p>
          </div>
        {/if}

        <div class="panel stack">
          <div class="row spread">
            <h3>Characters</h3>
            <button class="small" onclick={addCharacter}>Add a character</button>
          </div>
          {#each manifest.characters as ch, i (ch.id)}
            <div class="row">
              <kbd title="Press {i + 1} to give the selected line to {ch.name}">{i + 1}</kbd>
              <CharacterAvatar character={ch} {clipId} />
              <input type="color" bind:value={ch.color} />
              <input class="grow" bind:value={ch.name} maxlength="40" />
              <button class="small danger" onclick={() => removeCharacter(ch.id)}>Delete</button>
            </div>
          {/each}
          {#if manifest.characters.length}
            <div class="row small">
              <span>Use the current frame as the picture of</span>
              <select bind:value={stillFor}>
                {#each manifest.characters as ch (ch.id)}<option value={ch.id}>{ch.name}</option>{/each}
              </select>
              <button class="small" onclick={captureStill}>Take picture</button>
            </div>
          {/if}
        </div>

        <div class="panel stack">
          <h3>Cuts</h3>
          {#if manifest.cuts.length === 0}
            <p class="muted small">Mark where the picture cuts to a new shot. Recording starts at the cut before a line, which feels more natural.</p>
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

        <div class="panel stack">
          <h3>Cut the clip</h3>
          <div class="row small">
            <button class="small" onclick={() => (range.start = round(now))} title="I">Mark in</button>
            <span>{range.start === null ? '–' : clock(range.start)}</span>
            <button class="small" onclick={() => (range.end = round(now))} title="O">Mark out</button>
            <span>{range.end === null ? '–' : clock(range.end)}</span>
            {#if range.start !== null || range.end !== null}
              <button class="small link" onclick={() => (range = { start: null, end: null })}>clear</button>
            {/if}
          </div>
          <div class="row">
            <button class="small" disabled={!hasRange} onclick={newClipFromRange} title="Copy the part between in and out to a new clip, with its lines">New clip from in–out</button>
            <button class="small" disabled={!hasRange} onclick={trimToRange} title="Keep only the part between in and out">Trim to in–out</button>
            <button class="small" onclick={splitClipHere} title="Split the clip into two clips at the playhead">Split clip at playhead</button>
          </div>
          <p class="muted small">New clips keep their lines, cuts and characters. To join clips, choose "Join clips" in the clip list.</p>
        </div>
      </section>

      <section class="panel stack lines">
        <h3>Lines ({manifest.lines.length})</h3>
        {#if manifest.lines.length === 0}
          <p class="muted small">Press Transcribe to have the lines written out for you, or play the clip and press "Add a line" where someone speaks.</p>
        {/if}
        {#each sorted as line (line.id)}
          {@const ch = manifest.characters.find((c) => c.id === line.character)}
          {@const timed = words?.line === line.id && words.key === wordKey(line) ? words.words : null}
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div class="line" class:selected={selected === line.id} style:--color={ch?.color} onclick={() => (selected = line.id)}>
            <div class="row">
              <select bind:value={line.character}>
                {#each manifest.characters as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
              </select>
              <button class="small" onclick={() => playLine(line)}>Play</button>
              {#if manifest.has_audio && line.text.trim()}
                <button class="small" class:active={!!timed} disabled={loadingWords === line.id} onclick={() => showWords(line)} title="Split this line at a word: the program finds when it is spoken">
                  {loadingWords === line.id ? 'Timing words…' : 'Split at a word'}
                </button>
              {/if}
              <button class="small" onclick={() => mergeWithNext(line)} title="Join with the next line (M)">Merge ↓</button>
              <button class="small danger" onclick={() => removeLine(line.id)}>Delete</button>
            </div>
            {#if timed}
              <div class="words">
                {#each timed as w, i (i)}
                  {#if i > 0}
                    <button class="splitter" title="Split here, at {clock(w.start, 2)}" onclick={(e) => { e.stopPropagation(); splitAtWord(line, timed, i) }}>✂</button>
                  {/if}
                  <button class="word" title="{clock(w.start, 2)}–{clock(w.end, 2)}: play" onclick={(e) => { e.stopPropagation(); playFrom(w.start - 0.05, w.end + 0.1) }}>{w.text}</button>
                {/each}
              </div>
              <p class="muted small">Click ✂ between two words to split the line there. Click a word to hear it.</p>
            {/if}
            <textarea rows="2" placeholder="What they say" bind:value={line.text}></textarea>
            {#if line.text.trim() === '(sound)'}
              <p class="muted small">A sound, not words: players make it however they like.</p>
            {/if}
            <div class="row small">
              <span>From</span>
              <input type="number" step="0.05" min="0" bind:value={line.start} />
              <button class="small" title="Start at the playhead ([)" onclick={() => (line.start = round(now))}>Now</button>
              <span>to</span>
              <input type="number" step="0.05" min="0" bind:value={line.end} />
              <button class="small" title="End at the playhead (])" onclick={() => (line.end = round(now))}>Now</button>
            </div>
            {#if line.end <= line.start}<span class="badge bad">Ends before it starts</span>{/if}
          </div>
        {/each}
      </section>
    </div>
  </div>
{/if}

<style>
  .editor {
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(20rem, 2fr);
    gap: 1.2rem;
    align-items: start;
  }
  @media (max-width: 900px) {
    .editor {
      grid-template-columns: 1fr;
    }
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
  .time {
    min-width: 4.5rem;
    font-variant-numeric: tabular-nums;
  }
  .notice {
    margin: 0;
    padding: 0.4rem 0.7rem;
    border-radius: 8px;
    background: var(--panel-2);
    border: 1px solid var(--line);
  }
  .keys {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
    gap: 0.3rem 1rem;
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
  .lines {
    max-height: calc(100vh - 8rem);
    overflow: auto;
  }
  .line {
    border: 1px solid var(--line);
    border-left: 4px solid var(--color, var(--line));
    border-radius: 8px;
    padding: 0.5rem;
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    background: var(--panel-2);
  }
  .line.selected {
    border-color: var(--accent);
    border-left-color: var(--color, var(--accent));
  }
  .line input[type='number'] {
    width: 5.5rem;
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
