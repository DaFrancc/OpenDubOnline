<script lang="ts">
  import { net, clipFile, playerName } from '../lib/net.svelte'
  import Library from './Library.svelte'
  import CharacterAvatar from './CharacterAvatar.svelte'

  let { edit, calibrate }: { edit: (id: string) => void; calibrate: () => void } = $props()

  const game = $derived(net.state!)
  const clip = $derived(net.clip)
  const manifest = $derived(net.manifest)
  const ready = $derived(clip?.status.state === 'ready' && (manifest?.lines.length ?? 0) > 0)

  function lineCount(character: string) {
    return manifest?.lines.filter((l) => l.character === character).length ?? 0
  }
</script>

<div class="lobby" class:solo={!net.host}>
  <section class="stack">
    <div class="panel stack">
      <h2>Players</h2>
      {#each game.players as player (player.id)}
        <div class="row spread">
          <span class="row">
            <span class="dot" class:on={player.connected}></span>
            <b>{player.name}</b>
            {#if player.host}<span class="badge">host</span>{/if}
            {#if player.id === net.me}<span class="badge">you</span>{/if}
          </span>
          <span class="row">
            {#if player.latency_ms != null}
              <span class="badge good">calibrated · {Math.round(player.latency_ms)} ms</span>
            {:else}
              <span class="badge warn">not calibrated</span>
            {/if}
            {#if net.host && !player.connected}
              <button class="small" onclick={() => net.send({ type: 'remove_player', player: player.id })}>Remove</button>
            {/if}
          </span>
        </div>
      {/each}
      {#if !game.players.find((p) => p.id === net.me)?.latency_ms}
        <button onclick={calibrate}>Calibrate your microphone</button>
      {/if}
    </div>

    <div class="panel stack">
      {#if !clip}
        <h2>No clip yet</h2>
        <p class="muted">{net.host ? 'Choose or import a clip below.' : 'Waiting for the host to choose a clip.'}</p>
      {:else}
        <div class="row spread">
          <h2>{clip.title}</h2>
          {#if net.host}
            <button class="small" onclick={() => edit(clip.id)}>Edit</button>
          {/if}
        </div>
        <img class="poster" src={clipFile(clip.id, 'poster.jpg', clip.revision)} alt="" />
        {#if !clip.has_audio}
          <p class="badge warn">This video has no sound: you'll dub it from scratch.</p>
        {/if}
        {#if manifest && manifest.characters.length > 0}
          <h3>Characters</h3>
          {#each manifest.characters as character (character.id)}
            {@const cast = game.cast[character.id]}
            <div class="row spread character">
              <span class="row">
                <CharacterAvatar {character} clipId={clip.id} />
                <span>
                  <b>{character.name}</b><br />
                  <span class="muted small">{lineCount(character.id)} lines · {cast ? playerName(cast) : 'nobody yet'}</span>
                </span>
              </span>
              {#if net.host}
                <select
                  value={cast ?? ''}
                  onchange={(e) =>
                    net.send({ type: 'cast', character: character.id, player: (e.currentTarget as HTMLSelectElement).value || null })}
                >
                  <option value="">Nobody (keep the original)</option>
                  {#each game.players as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
                </select>
              {:else if cast === net.me}
                <button class="small" onclick={() => net.send({ type: 'cast', character: character.id, player: null })}>Give up</button>
              {:else if !cast}
                <button class="small primary" onclick={() => net.send({ type: 'cast', character: character.id, player: net.me })}>Play</button>
              {/if}
            </div>
          {/each}
          <p class="muted small">Characters nobody plays keep their original voice.</p>
        {:else if manifest}
          <p class="muted">This clip has no characters yet.{net.host ? ' Add them in the editor.' : ''}</p>
        {/if}
        {#if net.host}
          <button class="primary big" disabled={!ready} onclick={() => net.send({ type: 'start_recording' })}>Start recording</button>
        {:else}
          <p class="muted">Waiting for the host to start.</p>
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
    padding: 0.3rem 0;
  }
</style>
