<script lang="ts">
  /**
   * The lobby: who is here, the clip chosen, who plays which character
   * (players drag themselves onto roles; the host can move anyone), the clip's
   * saved dubs, and for the host the clip library and the button to start.
   */
  import { net, clipFile, playerName } from '../../lib/net.svelte'
  import Library from './Library.svelte'
  import CharacterAvatar from '../../components/CharacterAvatar.svelte'
  import Dubs from './Dubs.svelte'
  import Steps from '../../components/Steps.svelte'
  import { fly, scale } from 'svelte/transition'
  import { flip } from 'svelte/animate'
  import { ms, rise } from '../../lib/motion'

  let { edit, calibrate }: { edit: (id: string) => void; calibrate: () => void } = $props()

  const game = $derived(net.state!)
  const clip = $derived(net.clip)
  const manifest = $derived(net.manifest)
  const ready = $derived(clip?.status.state === 'ready' && (manifest?.lines.length ?? 0) > 0)

  const mine = $derived(Object.entries(game.cast).filter(([, p]) => p === net.me).length)
  const calibrated = $derived(game.players.find((p) => p.id === net.me)?.latency_ms != null)

  // Casting by dragging a player onto a character, or by clicking a player
  // and then a character (for touch screens).
  let holding = $state<string | null>(null)
  let over = $state<string | null>(null)
  const canMove = (player: string) => net.host || player === net.me

  function assign(character: string, player: string | null) {
    net.send({ type: 'cast', character, player })
    holding = null
  }

  function drop(e: DragEvent, character: string) {
    e.preventDefault()
    over = null
    const player = e.dataTransfer?.getData('text/plain')
    if (player && game.players.some((p) => p.id === player)) assign(character, player)
  }

  function lineCount(character: string) {
    return manifest?.lines.filter((l) => l.character === character).length ?? 0
  }

  /** What the chosen dub already has for a character. */
  function recorded(character: string) {
    const takes = (manifest?.lines ?? []).filter((l) => l.character === character).map((l) => game.takes[l.id]).filter((t) => t)
    const names = [...new Set(takes.map((t) => t.name || playerName(t.player)))]
    return takes.length ? `${takes.length} recorded by ${names.join(', ')}` : ''
  }
  const dub = $derived(game.dubs.find((d) => d.id === game.dub))
</script>

<Steps at={1} />

<div class="lobby" class:solo={!net.host}>
  <section class="stack">
    <div class="panel stack">
      <h2>Players</h2>
      {#each game.players as player (player.id)}
        <div class="row spread" in:fly={rise(8)} animate:flip={{ duration: ms(250) }}>
          <span class="row">
            <span class="dot" class:on={player.connected}></span>
            {#if canMove(player.id) && manifest?.characters.length}
              <button
                class="chip"
                class:held={holding === player.id}
                draggable="true"
                title="Drag onto a character, or click and then click a character"
                ondragstart={(e) => {
                  e.dataTransfer?.setData('text/plain', player.id)
                  holding = null
                }}
                onclick={() => (holding = holding === player.id ? null : player.id)}
              >
                ⠿ {player.name}
              </button>
            {:else}
              <b>{player.name}</b>
            {/if}
            {#if player.host}<span class="badge">host</span>{/if}
            {#if player.id === net.me}<span class="badge">you</span>{/if}
          </span>
          <span class="row">
            {#if player.latency_ms != null}
              <span class="badge good" title="Their voice will line up with the video">✓ sound checked</span>
            {:else}
              <span class="badge warn" title="They haven't done the sound check yet">no sound check</span>
            {/if}
            {#if net.host && !player.connected}
              <button class="small" onclick={() => net.send({ type: 'remove_player', player: player.id })}>Remove</button>
            {/if}
          </span>
        </div>
      {/each}
      {#if !calibrated}
        <div class="tip stack">
          <span><b>🎧 Do a quick sound check</b> so your voice lines up with the video. It takes ten seconds.</span>
          <button class="primary" onclick={calibrate}>Do the sound check</button>
        </div>
      {/if}
      {#if net.host}
        <p class="muted small">Friends join by opening the same address you did.</p>
      {/if}
    </div>

    <div class="panel stack">
      {#if !clip}
        <h2>No clip yet</h2>
        <p class="muted">{net.host ? 'Import a video, or press "Play this clip" on one of your clips.' : 'Waiting for the host to choose a clip.'}</p>
      {:else}
        <div class="row spread">
          <h2>{clip.title}</h2>
          {#if net.host}
            <button class="small" onclick={() => edit(clip.id)}>Edit clip</button>
          {/if}
        </div>
        <img class="poster" src={clipFile(clip.id, 'poster.jpg', clip.revision)} alt="" />
        {#if !clip.has_audio}
          <p class="badge warn">This video has no sound: you'll dub it from scratch.</p>
        {/if}
        {#if manifest && manifest.characters.length > 0}
          <h3>Characters</h3>
          {#if !net.host && mine === 0}
            <p class="small">Pick who you want to voice. You can play more than one.</p>
          {/if}
          {#each manifest.characters as character (character.id)}
            {@const cast = game.cast[character.id]}
            {@const castable = net.host || !cast || cast === net.me}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div
              class="row spread character"
              class:mine={cast === net.me}
              class:target={(holding || over === character.id) && castable}
              class:over={over === character.id}
              ondragover={(e) => {
                if (!castable) return
                e.preventDefault()
                over = character.id
              }}
              ondragleave={() => over === character.id && (over = null)}
              ondrop={(e) => drop(e, character.id)}
              onclick={() => holding && castable && assign(character.id, holding)}
            >
              <span class="row">
                <CharacterAvatar {character} clipId={clip.id} />
                <span>
                  <b>{character.name}</b><br />
                  <span class="muted small"
                    >{lineCount(character.id)} lines{recorded(character.id) ? ` · ${recorded(character.id)}` : cast ? '' : ' · original voice'}</span
                  >
                </span>
              </span>
              {#if cast && (net.host || cast === net.me)}
                <span class="row">
                  <span class="cast" in:scale={{ start: 0.7, duration: ms(220) }}>{playerName(cast)}</span>
                  <button
                    class="small"
                    title="Back to the original voice"
                    onclick={(e) => {
                      e.stopPropagation()
                      assign(character.id, null)
                    }}>{cast === net.me && !net.host ? 'Let someone else' : '✕'}</button
                  >
                </span>
              {:else if cast}
                <span class="cast" in:scale={{ start: 0.7, duration: ms(220) }}>{playerName(cast)}</span>
              {:else if net.host}
                <span class="drop muted small">Drop a player here</span>
              {:else}
                <button
                  class="small primary"
                  onclick={(e) => {
                    e.stopPropagation()
                    assign(character.id, net.me)
                  }}>I'll voice this</button
                >
              {/if}
            </div>
          {/each}
          <p class="muted small">
            {#if holding}
              <b>Now click the character {playerName(holding)} should voice.</b>
            {:else if net.host}
              Drag players onto the characters they'll voice (or click a player, then a character). Characters nobody plays keep their
              original voice.
            {:else}
              Characters nobody plays keep their original voice.
            {/if}
          </p>
        {:else if manifest}
          <p class="muted">This clip has no characters yet.{net.host ? ' Open "Edit clip" to add its lines and characters.' : ''}</p>
        {/if}
        {#if manifest && manifest.characters.length > 0}<Dubs />{/if}
        {#if net.host}
          <button class="primary big" disabled={!ready} onclick={() => net.send({ type: 'start_recording' })}
            >{dub ? `Record into ${dub.name}` : 'Start recording a new dub'}</button
          >
          {#if !ready && clip.status.state === 'ready'}
            <p class="muted small">Add some lines in the editor first.</p>
          {:else if ready}
            <p class="muted small">Everyone records their lines at the same time, each on their own device.</p>
          {/if}
        {:else}
          <p class="muted">The host starts recording when everyone has picked.</p>
        {/if}
      {/if}
    </div>
  </section>

  {#if net.host}
    <section>
      <Library {edit} />
    </section>
  {/if}
</div>

<style>
  .lobby {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 1.2rem;
    align-items: start;
  }
  .lobby.solo {
    grid-template-columns: minmax(0, 1fr);
    max-width: 40rem;
    margin: 0 auto;
  }
  @media (max-width: 800px) {
    .lobby {
      grid-template-columns: 1fr;
    }
  }
  .dot {
    width: 0.6rem;
    height: 0.6rem;
    border-radius: 50%;
    background: var(--line);
  }
  .dot.on {
    background: var(--good);
  }
  .poster {
    width: 100%;
    border-radius: 8px;
    aspect-ratio: 16 / 9;
    object-fit: cover;
    background: #000;
  }
  .character {
    padding: 0.4rem 0.5rem;
    border-radius: 8px;
  }
  .character {
    border: 1px dashed transparent;
    transition:
      background 0.2s,
      border-color 0.2s,
      transform 0.2s var(--ease);
  }
  .character.target {
    border-color: var(--line);
    cursor: pointer;
  }
  .character.over,
  .character.target:hover {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 10%, transparent);
    transform: scale(1.01);
  }
  .chip:active {
    cursor: grabbing;
  }
  .chip {
    font-size: 0.9rem;
    padding: 0.15em 0.7em 0.15em 0.5em;
    border-radius: 999px;
    cursor: grab;
  }
  .chip.held {
    background: var(--accent);
    border-color: var(--accent);
    color: #1b0d12;
  }
  .cast {
    font-weight: 600;
    padding: 0.15em 0.7em;
    border-radius: 999px;
    background: var(--panel-2);
    border: 1px solid var(--line);
    display: inline-block;
  }
  .drop {
    padding: 0.2em 0.7em;
    border: 1px dashed var(--line);
    border-radius: 999px;
  }
  .character.mine {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  .tip {
    padding: 0.7rem;
    border: 1px solid var(--accent-2);
    border-radius: 10px;
    background: color-mix(in srgb, var(--accent-2) 8%, var(--bg));
    gap: 0.5rem;
  }
</style>
