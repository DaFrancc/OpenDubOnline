<script lang="ts">
  /**
   * Watching the dub together: the clip with the mix of everyone's takes,
   * started and stopped by the host at the same moment on every screen.
   * Shows subtitles, each player's average score, every line with its take,
   * and the panel to download the video.
   */
  import { onDestroy } from 'svelte'
  import { net, clipFile, playerName } from '../../lib/net.svelte'
  import { loadBuffer, outputLatency, unlockAudio } from '../../lib/audio'
  import { playSegment, volume, type Segment } from '../../lib/player'
  import { clock } from '../../lib/format'
  import CharacterAvatar from '../../components/CharacterAvatar.svelte'
  import Score from '../../components/Score.svelte'
  import Scrub from '../../components/Scrub.svelte'
  import Caption from '../../components/Caption.svelte'
  import Fullscreen from '../../components/Fullscreen.svelte'
  import Steps from '../../components/Steps.svelte'
  import ExportVideo from './export/ExportVideo.svelte'
  import { fly } from 'svelte/transition'
  import { flip } from 'svelte/animate'
  import { ms, rise } from '../../lib/motion'

  const game = $derived(net.state!)
  const clip = $derived(net.clip!)
  const manifest = $derived(net.manifest)
  const playback = $derived(game.playback)
  const duration = $derived(manifest?.duration ?? clip.duration)

  let video = $state<HTMLVideoElement>()
  let stage = $state<HTMLDivElement>()
  /** Server time, updated every frame. */
  let serverNow = net.serverNow()
  let mix = $state<AudioBuffer | null>(null)
  let segment: Segment | null = null
  let now = $state(0)
  let subtitles = $state(true)
  let level = $state(volume.value)
  let frame = 0
  const LEAD = 0.25

  $effect(() => {
    mix = null
    loadBuffer(clipFile(clip.id, `dubs/${game.dub}/mix.m4a`, game.mix_revision))
      .then((b) => (mix = b))
      .catch((e) => net.showError(`Could not load the dub: ${(e as Error).message}`))
  })

  /** Where the shared playback is at host time `t`. Before a start that
   *  everyone is counting down to, it is still at the start. */
  function positionAt(t: number): number {
    const p = playback
    return p.playing && t > p.at ? p.position + (t - p.at) / 1000 : p.position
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
    // A start a moment away: schedule the sound to be heard right then.
    const wait = (playback.at - net.serverNow()) / 1000 - outputLatency()
    if (wait > LEAD) {
      now = playback.position
      segment = playSegment([{ buffer: mix }], playback.position, duration, video, wait)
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

  // Show the time. Once started, the sound plays straight through on this
  // device's audio clock, which keeps time with the host's to within
  // milliseconds over a clip, so it is never nudged: small corrections would
  // be heard as jumps. Only a big slip (the tab or phone slept) is caught up,
  // and only when two checks in a row agree.
  const SLIPPED = 0.5
  let lastCheck = 0
  let slips = 0
  function tick(time: number) {
    serverNow = net.serverNow()
    if (segment) {
      now = segment.clipTime()
      if (time - lastCheck > 2000 && serverNow > playback.at + 500) {
        lastCheck = time
        const expected = positionAt(serverNow)
        slips = Math.abs(expected - now) > SLIPPED && expected < duration ? slips + 1 : 0
        if (slips >= 2) {
          slips = 0
          start()
        }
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
    net.send({ type: 'playback', playing: playback.playing, position })
  }

  /** Lines on screen now. A line gives way as soon as the next one starts,
   * so captions stay low, unless the two are said together. */
  const speaking = $derived.by(() => {
    const on = manifest?.lines.filter((l) => now >= l.start && now <= l.end + 0.2) ?? []
    return on.filter((l) => !on.some((m) => m !== l && m.start > l.start && m.start >= l.end - 0.3))
  })

  /** A caption on its way out stops taking room, so the next line takes its
   * place at once; it stays where it was while it fades away. */
  function leave(node: HTMLElement) {
    const box = node.parentElement
    if (box) {
      const bottom = box.clientHeight - node.offsetTop - node.offsetHeight
      const { offsetLeft: left, offsetWidth: width } = node
      Object.assign(node.style, { position: 'absolute', left: `${left}px`, width: `${width}px`, bottom: `${bottom}px` })
    }
    return fly(node, rise(10, 180))
  }
  const dub = $derived(game.dubs.find((d) => d.id === game.dub))
  const sorted = $derived([...(manifest?.lines ?? [])].sort((a, b) => a.start - b.start))

  /** Each player's average score over their scored lines, best first. */
  const averages = $derived.by(() => {
    const by = new Map<string, number[]>()
    for (const take of Object.values(game.takes)) {
      const who = take.name || playerName(take.player)
      if (take.score != null) by.set(who, [...(by.get(who) ?? []), take.score])
    }
    return [...by]
      .map(([player, scores]) => ({ player, score: Math.round(scores.reduce((a, b) => a + b, 0) / scores.length), lines: scores.length }))
      .sort((a, b) => b.score - a.score)
  })

  /** Each character with lines, and who played it in this dub (most lines
   * first), for the download's names. */
  const roles = $derived.by(() => {
    if (!manifest) return []
    return manifest.characters
      .filter((c) => manifest.lines.some((l) => l.character === c.id))
      .map((c) => {
        const counts = new Map<string, number>()
        for (const line of manifest.lines.filter((l) => l.character === c.id)) {
          const take = game.takes[line.id]
          if (!take) continue
          const who = take.name || playerName(take.player)
          counts.set(who, (counts.get(who) ?? 0) + 1)
        }
        const players = [...counts].sort((a, b) => b[1] - a[1]).map(([who]) => who)
        return { id: c.id, name: c.name, color: c.color, players: players.join(' & ') }
      })
  })

  function character(id: string) {
    return manifest?.characters.find((c) => c.id === id)
  }
</script>

<Steps at={3} />

<div class="watch">
  <section class="stack">
    <div class="video" bind:this={stage}>
      <!-- svelte-ignore a11y_media_has_caption -->
      <video bind:this={video} src={clipFile(clip.id, 'video.mp4', clip.revision)} preload="auto" playsinline muted></video>
      {#if subtitles}
        <div class="captions">
          {#each speaking as line (line.id)}
            <div animate:flip={{ duration: ms(200) }} in:fly={rise(18, 260)} out:leave>
              <Caption character={character(line.character)} text={line.text} clipId={clip.id} />
            </div>
          {/each}
        </div>
      {/if}
      {#if !mix}<div class="loading"><span><span class="spinner"></span> Loading the dub…</span></div>{/if}
    </div>

    <div class="transport">
      {#if net.host}
        <button class="primary play" disabled={!mix} onclick={togglePlay}>{playback.playing ? '❚❚ Pause' : '▶ Play'}</button>
      {:else}
        <span class="badge state" title="The host starts and stops the video for everyone">{playback.playing ? '▶ Playing' : '❚❚ Paused'}</span>
      {/if}
      <Scrub {duration} {now} lines={sorted} characters={manifest?.characters ?? []} onseek={net.host ? seek : undefined} />
      <span class="muted small time">{clock(now)} / {clock(duration)}</span>
      <Fullscreen target={stage} />
    </div>
    {#if net.host}
      <div class="row">
        <button onclick={() => net.send({ type: 'back_to_lobby' })}>← Back to the lobby</button>
        <button onclick={() => net.send({ type: 'start_recording' })} title="Go back and redo some lines of this dub">● Record more</button>
        <span class="muted small">{dub ? `Watching ${dub.name}. It's saved: find it under Dubs in the lobby.` : ''}</span>
      </div>
    {/if}
    <div class="row small">
      {#if net.host}
        <button class="small" onclick={() => seek(0)}>⏮ From the start</button>
      {:else}
        <span class="muted">Everyone watches together: the host starts and stops it.</span>
      {/if}
      <label class="row">Volume <input type="range" min="0" max="1.5" step="0.05" bind:value={level} onchange={setVolume} /></label>
      <label class="row"><input type="checkbox" bind:checked={subtitles} /> Subtitles</label>
    </div>
    <ExportVideo title={manifest?.title ?? clip.title} clipId={clip.id} {roles} />
  </section>

  <aside class="stack">
    {#if averages.length}
      <div class="panel stack">
        <h2>Scores</h2>
        {#each averages as a (a.player)}
          <div class="row spread">
            <span><b>{a.player}</b> <span class="muted small">· average of {a.lines} {a.lines === 1 ? 'line' : 'lines'}</span></span>
            <Score score={a.score} />
          </div>
        {/each}
      </div>
    {/if}
    <div class="panel stack">
      <h2>Who said what</h2>
      {#each sorted as line (line.id)}
        {@const ch = character(line.character)}
        {@const take = game.takes[line.id]}
        <div class="row spread said">
          <span class="row line-row">
            {#if ch}<CharacterAvatar character={ch} clipId={clip.id} size={1.5} />{/if}
            <span class="small">
              <b>{take ? take.name || playerName(take.player) : 'Original'}</b> <span class="muted">as {ch?.name}</span><br />
              <span class="muted">{line.text}</span>
            </span>
          </span>
          {#if take?.score != null}<Score score={take.score} size={2.1} />{/if}
        </div>
      {/each}
    </div>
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
  .state {
    width: 6.5rem;
    text-align: center;
  }
  .said {
    flex-wrap: nowrap;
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
