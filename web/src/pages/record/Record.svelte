<script lang="ts">
  /**
   * Recording: each player's own lines, in order. For a line, the clip plays
   * from a little before it (the lead-in), a countdown shows when to speak,
   * and the microphone records until a little after it. The take is sent to
   * the host, which scores it against the original line; the player can play
   * it back and try again. The host finishes recording for everyone.
   */
  import { onDestroy } from 'svelte'
  import { net, clipFile, playerName } from '../../lib/net.svelte'
  import { Recorder, OutputMeter, takeDelay, encodeWav, toBuffer, loadBuffer, savedLatency, unlockAudio } from '../../lib/audio'
  import { playSegment, type Segment, type Track } from '../../lib/player'
  import { runUp, runOut, timing, saveTiming, window as lineWindow, loadClipAudio, clipTracks, type ClipAudio } from '../../lib/clip.svelte'
  import { clock } from '../../lib/format'
  import type { Line } from '../../protocol/Line'
  import type { Comparison } from '../../protocol/Comparison'
  import CharacterAvatar from '../../components/CharacterAvatar.svelte'
  import Envelope from './Envelope.svelte'
  import Score from '../../components/Score.svelte'
  import Countdown from './Countdown.svelte'
  import Caption from '../../components/Caption.svelte'
  import Steps from '../../components/Steps.svelte'
  import { slide } from 'svelte/transition'
  import { ms } from '../../lib/motion'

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
  /** What plays while recording: everything (the original voice as a guide),
   *  everything but the character's voice, or nothing at all. */
  type Hear = 'all' | 'background' | 'nothing'
  let hear = $state<Hear>((localStorage.getItem('opendub.hear') as Hear) ?? 'background')
  $effect(() => localStorage.setItem('opendub.hear', hear))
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

  /** Measures the output delay while a take is recorded. */
  let meter: OutputMeter | null = null

  function follow() {
    meter?.sample()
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
      const buffer = await loadBuffer(`/api/takes/${encodeURIComponent(line.id)}?r=${info.revision}`)
      take = { buffer, start: info.start, revision: info.revision }
    }
    return { buffer: take.buffer, offset: take.start }
  }

  async function record(line: Line) {
    if (!manifest || !clipAudio) return
    stop()
    try {
      await unlockAudio()
      recorder ??= await Recorder.shared()
    } catch (e) {
      net.showError(`The microphone did not start: ${(e as Error).message}`)
      return
    }
    const sound = clipTracks(clipAudio, hear === 'all' ? [] : [lineWindow(line)], duck)
    // Silent still plays the tracks, at no volume, so the timing is the same.
    const tracks = hear === 'nothing' ? sound.map((t) => ({ ...t, gain: 0, duck: 0 })) : sound
    busy = { kind: 'record', line: line.id }
    meter = new OutputMeter()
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
    const delay = takeDelay(meter.average)
    meter = null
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

  /** The countdown to a line: the second (3, 2, 1) and how much of it is
   *  left, then "Now" while the line runs. */
  function countdown(line: Line, t: number): { n: number; left: number } | 'now' | null {
    const left = line.start - t
    if (left > 3) return null
    if (left > 0) {
      const n = Math.ceil(left)
      return { n, left: left - (n - 1) }
    }
    return t <= line.end ? 'now' : null
  }
</script>

<Steps at={2} />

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
          {#if busy.kind === 'record'}<span class="rec"><i></i> REC</span>{/if}
          {#if busy.kind === 'upload'}<span class="rec sending"><span class="spinner"></span> Sending…</span>{/if}
          {#if busy.kind === 'record'}
            {@const cue = countdown(active, now)}
            {#if cue}
              <div class="count">
                {#if cue === 'now'}
                  <span class="now">Now</span>
                {:else}
                  <Countdown n={cue.n} left={cue.left} />
                {/if}
              </div>
            {/if}
          {/if}
          <Caption character={ch} text={active.text} clipId={clip.id}>
            {#if manifest}
              {@const from = runUp(manifest, active)}
              {@const to = runOut(manifest, active)}
              {@const at = (t: number) => `${Math.min(100, Math.max(0, ((t - from) / (to - from)) * 100))}%`}
              <div class="lane" title="The line's run-up, the line itself (coloured) and what follows it">
                {#each Array.from({ length: Math.min(10, Math.floor(active.start - from)) }, (_, i) => i + 1) as s (s)}
                  <span class="sec" style:left={at(active.start - s)}>{s}</span>
                {/each}
                <div class="speak" style:left={at(active.start)} style:width="calc({at(active.end)} - {at(active.start)})">
                  <div style:width="{progress * 100}%"></div>
                </div>
                <div class="head" style:left={at(now)}></div>
              </div>
            {/if}
          </Caption>
        </div>
      {/if}
    </div>
    <div class="row spread">
      <div class="row">
        <button onclick={stop} disabled={!busy || busy.kind === 'upload'}>Stop</button>
        <span class="muted small time">{clock(now)}</span>
      </div>
      <div class="row small">
        <span class="row timing" title="How much of the clip plays before and after each of your lines">
          <label class="row"
            >Lead-in
            <select bind:value={timing.lead} onchange={saveTiming} disabled={!!busy}>
              {#each [1, 2, 3, 4, 5, 7, 10] as s (s)}<option value={s}>{s} s</option>{/each}
            </select></label
          >
          <label class="row"
            >Run-out
            <select bind:value={timing.tail} onchange={saveTiming} disabled={!!busy}>
              {#each [0, 0.5, 1, 2, 3, 5] as s (s)}<option value={s}>{s ? `${s} s` : 'none'}</option>{/each}
            </select></label
          >
        </span>
        {#if manifest?.has_audio}
          <fieldset class="row hear">
            <legend>While recording, hear:</legend>
            <label class="row" title="The clip as it is, with your character's own voice as a guide (it isn't recorded)">
              <input type="radio" bind:group={hear} value="all" /> Everything
            </label>
            <label class="row" title="The clip without your character's voice, so you hear the music and effects">
              <input type="radio" bind:group={hear} value="background" /> All but my character
            </label>
            <label class="row" title="No sound at all while recording">
              <input type="radio" bind:group={hear} value="nothing" /> Nothing
            </label>
          </fieldset>
          {#if !manifest.separated && hear === 'background'}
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
          <b>How it works:</b> press <b>● Record</b>. The clip plays from a few seconds before your line (set how long with <b>Lead-in</b>) and counts down 3, 2, 1.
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
              <Score score={take.score} />
            {:else if take}
              <span class="badge good">✓ Recorded</span>
            {:else}
              <span class="badge">To do</span>
            {/if}
          </div>
          <p class="text">{line.text || '(no text)'}</p>
          {#if take && take.player !== net.me}
            <span class="muted small">Recorded by {take.name || playerName(take.player)}{game.players.some((p) => p.id === take.player) ? '' : ', kept from an earlier dub'}</span>
          {/if}
          {#if comparisons[line.id] && take}
            <div transition:slide={{ duration: ms(250) }}><Envelope comparison={comparisons[line.id]} color={ch?.color} /></div>
            {#if line.id === explained}<span class="muted small legend">Grey is the original, the line is you: the closer they follow each other, the better the timing.</span>{/if}
          {/if}
          <div class="row">
            <button class="primary" disabled={!clipAudio || !!busy} onclick={() => record(line)}>● {take ? 'Try again' : 'Record'}</button>
            <button class="small" disabled={!clipAudio || !!busy} onclick={() => play('listen', line)} title="Hear how the line goes in the clip">
              ▶ Hear the original
            </button>
            {#if take}
              <button class="small" disabled={!clipAudio || !!busy} onclick={() => play('playback', line)} title="Hear the take in the clip">
                ▶ Hear {take.player === net.me ? 'yours' : 'it'}
              </button>
              <button
                class="small"
                disabled={!!busy}
                title="Take this take out: the line has the original voice again"
                onclick={() => confirm('Remove this take? The line goes back to the original voice.') && net.send({ type: 'delete_take', line: line.id })}
                >✕ Remove take</button
              >
            {/if}
          </div>
        </div>
      {/each}
    </div>
  </section>

  <aside class="stack">
    <div class="panel stack">
      <h2>Everyone's progress</h2>
      {#if game.dubs.find((d) => d.id === game.dub)}<p class="muted small">Recording into {game.dubs.find((d) => d.id === game.dub)?.name}</p>{/if}
      <div class="progress"><div style:width="{(recorded / Math.max(1, lines.length)) * 100}%"></div></div>
      <p class="muted small">{recorded} of {lines.length} lines recorded</p>
      {#each manifest?.characters ?? [] as ch (ch.id)}
        {@const own = lines.filter((l) => l.character === ch.id)}
        {@const done = own.filter((l) => game.takes[l.id]).length}
        <div class="row spread">
          <span class="row">
            <CharacterAvatar character={ch} clipId={clip.id} size={1.6} />
            <span>{ch.name} <span class="muted small">· {game.cast[ch.id] ? playerName(game.cast[ch.id]) : done ? 'kept takes' : 'original voice'}</span></span>
          </span>
          <span class="small">{game.cast[ch.id] || done ? (done === own.length ? '✓ done' : `${done}/${own.length}`) : ''}</span>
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
    letter-spacing: 0.06em;
    padding: 0.2em 0.65em;
    border-radius: 6px;
    display: inline-flex;
    align-items: center;
    gap: 0.4em;
    box-shadow: 0 4px 14px -4px rgb(0 0 0 / 0.6);
    animation: fade-in 0.2s ease-out;
  }
  .rec i {
    width: 0.55em;
    height: 0.55em;
    border-radius: 50%;
    background: #fff;
    animation: pulse 1s ease-in-out infinite;
  }
  .rec.sending {
    background: rgb(10 8 14 / 0.85);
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
  /* The line's own little timeline: run-up, the line, what follows. */
  .lane {
    position: relative;
    height: 10px;
    margin: 0.9rem 0 0.2rem;
    border-radius: 5px;
    background: rgb(255 255 255 / 0.12);
  }
  .speak {
    position: absolute;
    top: 0;
    bottom: 0;
    border-radius: 5px;
    background: color-mix(in srgb, var(--color, var(--accent)) 40%, transparent);
    overflow: hidden;
  }
  .speak div {
    height: 100%;
    background: var(--color, var(--accent));
  }
  .sec {
    position: absolute;
    bottom: 12px;
    transform: translateX(-50%);
    font-size: 0.7rem;
    font-weight: 700;
    color: rgb(255 255 255 / 0.7);
  }
  .sec::after {
    content: '';
    position: absolute;
    left: 50%;
    top: 100%;
    width: 1px;
    height: 12px;
    background: rgb(255 255 255 / 0.5);
  }
  .head {
    position: absolute;
    top: -4px;
    bottom: -4px;
    width: 3px;
    margin-left: -1px;
    border-radius: 2px;
    background: #fff;
    box-shadow: 0 0 6px rgb(0 0 0 / 0.6);
  }
  .now {
    padding: 0.1em 0.5em;
    border-radius: 12px;
    background: var(--bad);
    font-size: 3.5rem;
    box-shadow: 0 0 40px -6px var(--bad);
    animation: now-in 0.25s cubic-bezier(0.3, 1.6, 0.5, 1);
  }
  @keyframes now-in {
    from {
      transform: scale(0.6);
      opacity: 0;
    }
  }
  .overlay.recording {
    animation: fade-in 0.2s ease-out;
  }
  .timing {
    gap: 0.6rem;
  }
  .hear {
    border: none;
    padding: 0;
    margin: 0;
    gap: 0.6rem;
  }
  .hear legend {
    float: left;
    margin-right: 0.2rem;
    color: var(--muted);
  }
  .take {
    border: 1px solid var(--line);
    background: var(--panel-2);
    border-radius: 10px;
    padding: 0.7rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    transition:
      border-color 0.25s,
      box-shadow 0.3s;
  }
  .take.current {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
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
