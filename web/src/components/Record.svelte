<script lang="ts">
  import { onDestroy } from 'svelte'
  import { net, clipFile, playerName } from '../lib/net.svelte'
  import { Recorder, encodeWav, toBuffer, loadBuffer, savedLatency, guessedLatency, unlockAudio } from '../lib/audio'
  import { playSegment, type Segment, type Track } from '../lib/player'
  import { runUp, runOut, window as lineWindow, loadClipAudio, clipTracks, type ClipAudio } from '../lib/clip'
  import { clock, scoreLabel } from '../lib/format'
  import type { Line } from '../protocol/Line'
  import type { Comparison } from '../protocol/Comparison'
  import CharacterAvatar from './CharacterAvatar.svelte'
  import Envelope from './Envelope.svelte'

  let { calibrate }: { calibrate: () => void } = $props()

  const game = $derived(net.state!)
  const clip = $derived(net.clip!)
  const manifest = $derived(net.manifest)
  const lines = $derived([...(manifest?.lines ?? [])].sort((a, b) => a.start - b.start))
  const mine = $derived(lines.filter((l) => game.cast[l.character] === net.me))
  const latency = $derived(savedLatency())

  let video = $state<HTMLVideoElement>()
  let clipAudio = $state<ClipAudio | null>(null)
  let loadError = $state('')
  let recorder: Recorder | null = null
  let busy = $state<{ kind: 'listen' | 'record' | 'playback' | 'upload'; line: string } | null>(null)
  let segment: Segment | null = null
  let now = $state(0)
  let guide = $state(false)
  let duck = $state(0.15)
  let comparisons = $state<Record<string, Comparison>>({})
  let frame = 0

  // Load the clip's sound once per clip revision.
  let loadedKey = ''
  $effect(() => {
    if (!manifest || !clip) return
    const key = `${clip.id}:${clip.revision}`
    if (key === loadedKey) return
    loadedKey = key
    clipAudio = null
    loadClipAudio(clip, manifest)
      .then((a) => (clipAudio = a))
      .catch((e) => (loadError = (e as Error).message))
  })

  // Fetch comparisons for lines with takes.
  $effect(() => {
    for (const line of mine) {
      const take = game.takes[line.id]
      const have = comparisons[line.id]
      if (take && (!have || (have as Comparison & { revision?: number }).revision !== take.revision)) {
        const revision = take.revision
        fetch(`/api/compare/${line.id}`)
          .then((r) => r.json())
          .then((c: Comparison) => (comparisons[line.id] = Object.assign(c, { revision })))
          .catch(() => {})
      }
    }
  })

  function character(id: string) {
    return manifest?.characters.find((c) => c.id === id)
  }

  function follow() {
    if (segment) now = segment.clipTime()
    frame = requestAnimationFrame(follow)
  }

  async function play(kind: 'listen' | 'playback', line: Line) {
    if (!manifest || !clipAudio) return
    stop()
    await unlockAudio()
    let tracks: Track[]
    if (kind === 'listen') {
      tracks = clipTracks(clipAudio, [])
    } else {
      const take = await takeBuffer(line)
      if (!take) return
      tracks = [...clipTracks(clipAudio, [lineWindow(line)]), take]
    }
    busy = { kind, line: line.id }
    segment = playSegment(tracks, runUp(manifest, line), runOut(manifest, line), video)
    follow()
    await segment.done
    if (busy?.line === line.id && busy.kind === kind) finish()
  }

  /** A take to play: the one just recorded here, or the stored one. */
  const localTakes = new Map<string, { buffer: AudioBuffer; start: number; revision: number }>()
  async function takeBuffer(line: Line): Promise<Track | null> {
    const info = game.takes[line.id]
    if (!info) return null
    let take = localTakes.get(line.id)
    if (!take || take.revision !== info.revision) {
      const buffer = await loadBuffer(`/session/${clip.id}/takes/${line.id}.wav?r=${info.revision}`)
      take = { buffer, start: info.start, revision: info.revision }
    }
    return { buffer: take.buffer, offset: take.start }
  }

  async function record(line: Line) {
    if (!manifest || !clipAudio) return
    stop()
    try {
      await unlockAudio()
      recorder ??= await Recorder.create()
    } catch (e) {
      net.showError(`The microphone did not start: ${(e as Error).message}`)
      return
    }
    const delay = savedLatency() ?? guessedLatency()
    const tracks = clipTracks(clipAudio, guide ? [] : [lineWindow(line)], duck)
    busy = { kind: 'record', line: line.id }
    recorder.start()
    const from = runUp(manifest, line)
    segment = playSegment(tracks, from, runOut(manifest, line), video, 0.3)
    follow()
    const { t0 } = segment
    await segment.done
    if (busy?.kind !== 'record') {
      // Stopped part way: keep nothing.
      await recorder.stop()
      return
    }
    // Keep listening for the delay, so the end of the line is not cut off.
    await new Promise((r) => setTimeout(r, (delay + 0.1) * 1000))
    const recording = await recorder.stop()
    // A sample that reached the recorder at audio time T was said when the
    // clip was at from + (T - t0) - delay.
    const start = from + (recording.startTime - t0) - delay
    busy = { kind: 'upload', line: line.id }
    try {
      const response = await fetch(`/api/takes/${line.id}?start=${start.toFixed(4)}`, {
        method: 'POST',
        headers: { 'x-token': net.token, 'content-type': 'audio/wav' },
        body: encodeWav(recording.samples, recording.rate),
      })
      if (!response.ok) throw new Error(await response.text())
      const revision = (game.takes[line.id]?.revision ?? 0) + 1
      localTakes.set(line.id, { buffer: toBuffer(recording.samples, recording.rate), start, revision })
    } catch (e) {
      net.showError(`The take did not reach the host: ${(e as Error).message}`)
    }
    finish()
  }

  function finish() {
    busy = null
    segment = null
    cancelAnimationFrame(frame)
  }

  function stop() {
    const s = segment
    if (busy?.kind === 'upload') return
    busy = null
    s?.stop()
    segment = null
    cancelAnimationFrame(frame)
  }

  onDestroy(stop)

  const active = $derived(busy ? lines.find((l) => l.id === busy!.line) : undefined)
  const recorded = $derived(lines.filter((l) => game.takes[l.id]).length)
  const recordedMine = $derived(mine.filter((l) => game.takes[l.id]).length)
  /** The graph is explained under the first take that has one. */
  const explained = $derived(mine.find((l) => comparisons[l.id] && game.takes[l.id])?.id)

  function countdown(line: Line, t: number): string {
    const left = line.start - t
    if (left > 0) return left > 3 ? '' : String(Math.ceil(left))
    return t <= line.end ? 'Now' : ''
  }
</script>

<div class="record">
  <section class="stack">
    <div class="stage stack">
    <div class="video">
      <!-- svelte-ignore a11y_media_has_caption -->
      <video bind:this={video} src={clipFile(clip.id, 'video.mp4', clip.revision)} preload="auto" playsinline muted></video>
      {#if active && busy}
        {@const ch = character(active.character)}
        {@const progress = Math.min(1, Math.max(0, (now - active.start) / (active.end - active.start)))}
        <div class="overlay" class:recording={busy.kind === 'record'}>
          {#if busy.kind === 'record'}<span class="rec">● REC</span>{/if}
          {#if busy.kind === 'upload'}<span class="rec">Sending…</span>{/if}
          {#if busy.kind === 'record'}<div class="count">{countdown(active, now)}</div>{/if}
          <div class="line" style:--color={ch?.color}>
            <b>{ch?.name}:</b>
            {active.text}
            <div class="bar"><div style:width="{progress * 100}%"></div></div>
          </div>
        </div>
      {/if}
    </div>
    <div class="row spread">
      <div class="row">
        <button onclick={stop} disabled={!busy || busy.kind === 'upload'}>Stop</button>
        <span class="muted small">{clock(now)}</span>
      </div>
      <div class="row small">
        {#if manifest?.has_audio}
          <label class="row" title="Play the original voice in your headphones as a guide. It isn't recorded."
            ><input type="checkbox" bind:checked={guide} /> Hear the original voice while I record</label
          >
          {#if !manifest.separated && !guide}
            <label class="row" title="How loud the clip's own sound plays during your lines"
              >Clip sound during my lines <input type="range" min="0" max="0.5" step="0.05" bind:value={duck} /></label
            >
          {/if}
        {/if}
      </div>
    </div>
    </div>
    {#if latency === null}
      <p class="badge warn">
        Do the quick sound check so your voice lines up with the video. <button class="small" onclick={calibrate}>Sound check</button>
      </p>
    {/if}
    {#if loadError}<p class="badge bad">Could not load the clip's sound: {loadError}</p>{/if}

    <div class="panel stack">
      <h2>Your lines</h2>
      {#if mine.length === 0}
        <p class="muted">You have no lines in this clip. Watch the others' progress, or ask the host for a character.</p>
      {:else if recordedMine === 0}
        <div class="howto small">
          <b>How it works:</b> press <b>● Record</b>. The clip plays from just before your line and counts down 3, 2, 1.
          Say the line when you see <b>Now</b>, while the words are on screen. Try again as often as you like: only your last take is used.
        </div>
      {/if}
      {#each mine as line (line.id)}
        {@const ch = character(line.character)}
        {@const take = game.takes[line.id]}
        <div class="take" class:current={busy?.line === line.id}>
          <div class="row spread">
            <span class="row">
              {#if ch}<CharacterAvatar character={ch} clipId={clip.id} size={1.8} />{/if}
              <span class="muted small">{clock(line.start)}</span>
            </span>
            {#if take?.score != null}
              {@const label = scoreLabel(take.score)}
              <span class="badge {label.tone}" title="Timing match with the original: {take.score}%">{label.text}</span>
            {:else if take}
              <span class="badge good">✓ Recorded</span>
            {:else}
              <span class="badge">To do</span>
            {/if}
          </div>
          <p class="text">{line.text || '(no text)'}</p>
          {#if comparisons[line.id] && take}
            <Envelope comparison={comparisons[line.id]} color={ch?.color} />
            {#if line.id === explained}<span class="muted small legend">Grey is the original, the line is you: the closer they follow each other, the better the timing.</span>{/if}
          {/if}
          <div class="row">
            <button class="primary" disabled={!clipAudio || !!busy} onclick={() => record(line)}>● {take ? 'Try again' : 'Record'}</button>
            <button class="small" disabled={!clipAudio || !!busy} onclick={() => play('listen', line)} title="Hear how the line goes in the clip">
              ▶ Hear the original
            </button>
            {#if take}
              <button class="small" disabled={!clipAudio || !!busy} onclick={() => play('playback', line)} title="Hear your take in the clip">▶ Hear yours</button>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  </section>

  <aside class="stack">
    <div class="panel stack">
      <h2>Everyone's progress</h2>
      <div class="progress"><div style:width="{(recorded / Math.max(1, lines.length)) * 100}%"></div></div>
      <p class="muted small">{recorded} of {lines.length} lines recorded</p>
      {#each manifest?.characters ?? [] as ch (ch.id)}
        {@const own = lines.filter((l) => l.character === ch.id)}
        {@const done = own.filter((l) => game.takes[l.id]).length}
        <div class="row spread">
          <span class="row">
            <CharacterAvatar character={ch} clipId={clip.id} size={1.6} />
            <span>{ch.name} <span class="muted small">· {game.cast[ch.id] ? playerName(game.cast[ch.id]) : 'original voice'}</span></span>
          </span>
          <span class="small">{game.cast[ch.id] ? (done === own.length ? '✓ done' : `${done}/${own.length}`) : ''}</span>
        </div>
      {/each}
    </div>
    {#if net.host}
      <div class="panel stack">
        <button class="primary big" onclick={() => net.send({ type: 'finish_recording' })}>Finish and watch</button>
        <p class="muted small">Press when everyone is happy with their takes. Lines nobody recorded keep their original voice.</p>
        <button onclick={() => net.send({ type: 'back_to_lobby' })}>Back to the lobby</button>
      </div>
    {:else}
      <p class="muted small">When everyone is done, the host puts the dub together and you watch it here.</p>
    {/if}
  </aside>
</div>

<style>
  .record {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(16rem, 1fr);
    gap: 1.2rem;
    align-items: start;
  }
  @media (max-width: 800px) {
    .record {
      grid-template-columns: 1fr;
    }
  }
  /* The video stays in view while scrolling down the lines. */
  .stage {
    position: sticky;
    top: 0;
    z-index: 2;
    background: var(--bg);
    padding-top: 0.5rem;
    margin-top: -0.5rem;
  }
  .video {
    max-height: 55vh;
  }
  .overlay {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    padding: 1rem;
    pointer-events: none;
  }
  .overlay.recording {
    box-shadow: inset 0 0 0 4px var(--bad);
  }
  .rec {
    position: absolute;
    top: 0.8rem;
    left: 0.8rem;
    color: #fff;
    background: var(--bad);
    font-weight: 700;
    font-size: 0.8rem;
    padding: 0.15em 0.6em;
    border-radius: 4px;
  }
  .count {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    font-size: 5rem;
    font-weight: 800;
    color: #fff;
    text-shadow: 0 2px 12px rgb(0 0 0 / 0.7);
  }
  .line {
    background: rgb(10 8 14 / 0.8);
    border-left: 4px solid var(--color, var(--accent));
    padding: 0.6rem 0.8rem;
    border-radius: 6px;
    font-size: 1.15rem;
    color: #fff;
  }
  .line b {
    color: var(--color, var(--accent));
  }
  .bar {
    height: 3px;
    margin-top: 0.4rem;
    background: rgb(255 255 255 / 0.15);
  }
  .bar div {
    height: 100%;
    background: var(--color, var(--accent));
  }
  .take {
    border: 1px solid var(--line);
    background: var(--panel-2);
    border-radius: 10px;
    padding: 0.7rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .take.current {
    border-color: var(--accent);
  }
  .howto {
    padding: 0.6rem 0.8rem;
    border-radius: 8px;
    background: var(--panel-2);
    border-left: 3px solid var(--accent-2);
  }
  .legend {
    margin-top: -0.3rem;
  }
  .text {
    margin: 0;
    font-size: 1.05rem;
  }
</style>
