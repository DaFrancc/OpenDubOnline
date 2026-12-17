<script lang="ts">
  import { onDestroy } from 'svelte'
  import { net, clipFile, playerName } from '../lib/net.svelte'
  import { loadBuffer, outputLatency, unlockAudio } from '../lib/audio'
  import { playSegment, volume, type Segment } from '../lib/player'
  import { clock, scoreLabel } from '../lib/format'
  import CharacterAvatar from './CharacterAvatar.svelte'

  const game = $derived(net.state!)
  const clip = $derived(net.clip!)
  const manifest = $derived(net.manifest)
  const playback = $derived(game.playback)
  const duration = $derived(manifest?.duration ?? clip.duration)

  let video = $state<HTMLVideoElement>()
  let mix = $state<AudioBuffer | null>(null)
  let segment: Segment | null = null
  let now = $state(0)
  let subtitles = $state(true)
  let level = $state(volume.value)
  let seeking = $state<number | null>(null)
  let frame = 0
  const LEAD = 0.25

  $effect(() => {
    mix = null
    loadBuffer(`/session/${clip.id}/mix.m4a?r=${game.mix_revision}`)
      .then((b) => (mix = b))
      .catch((e) => net.showError(`Could not load the dub: ${(e as Error).message}`))
  })

  /** Where the shared playback is at host time `t`. */
  function positionAt(t: number): number {
    const p = playback
    return p.playing ? p.position + (t - p.at) / 1000 : p.position
  }

  function start() {
    segment?.stop()
    segment = null
    if (!mix || !video) return
    if (!playback.playing) {
      video.pause()
      video.currentTime = playback.position
      now = playback.position
      return
    }
    // Start the sound so that, once it is heard, it is where the host's clock says.
    const from = positionAt(net.serverNow() + (LEAD + outputLatency()) * 1000)
    if (from >= duration) {
      now = duration
      return
    }
    segment = playSegment([{ buffer: mix }], from, duration, video, LEAD)
  }

  // Restart when the host plays, pauses or seeks, or once the dub has loaded.
  $effect(() => {
    void playback.playing
    void playback.position
    void playback.at
    void mix
    void video
    start()
  })

  // Show the time, and correct drift from the host's clock.
  let lastCheck = 0
  function tick(time: number) {
    if (segment) {
      now = segment.clipTime()
      if (time - lastCheck > 2000) {
        lastCheck = time
        const expected = positionAt(net.serverNow())
        if (Math.abs(expected - now) > 0.08 && expected < duration) start()
      }
    }
    frame = requestAnimationFrame(tick)
  }
  frame = requestAnimationFrame(tick)

  onDestroy(() => {
    cancelAnimationFrame(frame)
    segment?.stop()
  })

  function setVolume() {
    volume.value = level
    if (playback.playing) start()
  }

  async function togglePlay() {
    await unlockAudio()
    const position = positionAt(net.serverNow())
    net.send({ type: 'playback', playing: !playback.playing, position: position >= duration - 0.05 ? 0 : position })
  }

  function seek(position: number) {
    seeking = null
    net.send({ type: 'playback', playing: playback.playing, position })
  }

  const speaking = $derived(manifest?.lines.filter((l) => now >= l.start && now <= l.end + 0.2) ?? [])
  const sorted = $derived([...(manifest?.lines ?? [])].sort((a, b) => a.start - b.start))

  function character(id: string) {
    return manifest?.characters.find((c) => c.id === id)
  }
</script>

<div class="watch">
  <section class="stack">
    <div class="video">
      <!-- svelte-ignore a11y_media_has_caption -->
      <video bind:this={video} src={clipFile(clip.id, 'video.mp4', clip.revision)} preload="auto" playsinline muted></video>
      {#if subtitles && speaking.length}
        <div class="subs">
          {#each speaking as line (line.id)}
            {@const ch = character(line.character)}
            <div class="sub" style:--color={ch?.color}>
              {#if ch}<CharacterAvatar character={ch} clipId={clip.id} size={1.6} />{/if}
              <span><b>{ch?.name}</b> {line.text}</span>
            </div>
          {/each}
        </div>
      {/if}
      {#if !mix}<div class="loading">Loading the dub…</div>{/if}
    </div>

    <div class="row">
      {#if net.host}
        <button class="primary" disabled={!mix} onclick={togglePlay}>{playback.playing ? 'Pause' : 'Play'}</button>
        <button onclick={() => seek(0)}>Restart</button>
      {:else}
        <span class="badge">{playback.playing ? '▶ Playing' : 'Paused'} · the host controls playback</span>
      {/if}
      <input
        class="seek"
        type="range"
        min="0"
        max={duration}
        step="0.05"
        value={seeking ?? now}
        disabled={!net.host}
        oninput={(e) => (seeking = Number((e.currentTarget as HTMLInputElement).value))}
        onchange={(e) => seek(Number((e.currentTarget as HTMLInputElement).value))}
      />
      <span class="muted small">{clock(seeking ?? now)} / {clock(duration)}</span>
    </div>
    <div class="row small">
      <label class="row">Volume <input type="range" min="0" max="1.5" step="0.05" bind:value={level} onchange={setVolume} /></label>
      <label class="row"><input type="checkbox" bind:checked={subtitles} /> Subtitles</label>
      <a class="button small" href="/api/export" download>Download the video</a>
    </div>
  </section>

  <aside class="stack">
    <div class="panel stack">
      <h2>Who said what</h2>
      {#each sorted as line (line.id)}
        {@const ch = character(line.character)}
        {@const take = game.takes[line.id]}
        <div class="row spread">
          <span class="row line-row">
            {#if ch}<CharacterAvatar character={ch} clipId={clip.id} size={1.5} />{/if}
            <span class="small">
              <b>{take ? playerName(take.player) : 'Original'}</b> <span class="muted">as {ch?.name}</span><br />
              <span class="muted">{line.text}</span>
            </span>
          </span>
          {#if take?.score != null}
            {@const label = scoreLabel(take.score)}
            <span class="badge {label.tone}" title="Timing match with the original: {take.score}%">{label.text}</span>
          {/if}
        </div>
      {/each}
    </div>
    {#if net.host}
      <div class="panel stack">
        <button onclick={() => net.send({ type: 'start_recording' })} title="Go back and redo some lines">Record more</button>
        <button onclick={() => net.send({ type: 'back_to_lobby' })}>Back to the lobby</button>
        <button
          class="danger"
          onclick={() => confirm('Throw away every take for this clip?') && net.send({ type: 'clear_takes' })}>Start over (delete takes)</button
        >
      </div>
    {/if}
  </aside>
</div>

<style>
  .watch {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(16rem, 1fr);
    gap: 1.2rem;
    align-items: start;
  }
  @media (max-width: 800px) {
    .watch {
      grid-template-columns: 1fr;
    }
  }
  .seek {
    flex: 1;
    min-width: 8rem;
  }
  .subs {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0.8rem;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.3rem;
    pointer-events: none;
  }
  .sub {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    background: rgb(10 8 14 / 0.82);
    color: #fff;
    padding: 0.35rem 0.8rem 0.35rem 0.4rem;
    border-radius: 999px;
    font-size: 1.05rem;
    max-width: 90%;
  }
  .sub b {
    color: var(--color);
    margin-right: 0.3em;
  }
  .line-row {
    flex-wrap: nowrap;
    align-items: flex-start;
    min-width: 0;
  }
  .loading {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: #fff;
  }
</style>
