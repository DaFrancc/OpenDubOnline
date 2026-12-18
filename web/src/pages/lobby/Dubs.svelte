<script lang="ts">
  import { net } from '../../lib/net.svelte'
  import type { DubSummary } from '../../protocol/DubSummary'
  import { fly, slide } from 'svelte/transition'
  import { flip } from 'svelte/animate'
  import { ms, rise } from '../../lib/motion'

  /** A clip's saved dubs: start a new one, continue one, redo some of its
   *  characters in a new one, watch, rename or delete. Only the host chooses;
   *  everyone sees which. */
  const game = $derived(net.state!)
  const manifest = $derived(net.manifest)
  const current = $derived(game.dubs.find((d) => d.id === game.dub))

  /** The dub whose characters are being picked for a new dub. */
  let redoing = $state<string | null>(null)
  let keep = $state<string[]>([])
  let renaming = $state<string | null>(null)
  let newName = $state('')

  function name(character: string) {
    return manifest?.characters.find((c) => c.id === character)?.name ?? '?'
  }
  function when(ms: number) {
    return new Date(ms).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })
  }
  function startRedo(dub: DubSummary) {
    redoing = redoing === dub.id ? null : dub.id
    keep = dub.voices.map((v) => v.character)
  }
  function makeDub(from: string) {
    net.send({ type: 'new_dub', from, keep })
    redoing = null
  }
  function rename(dub: DubSummary) {
    if (newName.trim() && newName.trim() !== dub.name) net.send({ type: 'rename_dub', dub: dub.id, name: newName.trim() })
    renaming = null
  }
</script>

<div class="dubs stack">
  <h3>Dubs</h3>
  {#if net.host}
    <button class="dub new" class:on={!game.dub} onclick={() => net.send({ type: 'select_dub', dub: null })}>
      <b>✨ New dub</b>
      <span class="muted small">Start fresh: every character has its original voice until someone records it.</span>
    </button>
  {:else}
    <p class="small">
      Recording into: <b>{current ? `${current.name} (adding to it)` : 'a new dub'}</b>
    </p>
  {/if}
  {#each game.dubs as dub (dub.id)}
    {@const on = game.dub === dub.id}
    <div class="dub" class:on in:fly={rise(10)} out:slide={{ duration: ms(200) }} animate:flip={{ duration: ms(250) }}>
      <div class="row spread">
        {#if renaming === dub.id}
          <form class="row" onsubmit={(e) => (e.preventDefault(), rename(dub))}>
            <!-- svelte-ignore a11y_autofocus -->
            <input bind:value={newName} maxlength="60" autofocus aria-label="Dub name" onblur={() => rename(dub)} />
          </form>
        {:else}
          <span>
            <b>{dub.name}</b>
            {#if net.host}<button class="link small" title="Rename" onclick={() => ((renaming = dub.id), (newName = dub.name))}>✎</button>{/if}
            <span class="muted small">· {when(dub.created)}</span>
          </span>
        {/if}
        {#if on}<span class="badge good">{net.host ? 'Recording into this' : 'Chosen'}</span>{/if}
      </div>
      <span class="muted small">
        {dub.takes} of {manifest?.lines.length ?? 0} lines recorded{dub.voices.length ? ':' : ''}
        {dub.voices.map((v) => `${name(v.character)} by ${v.names}`).join(' · ')}
      </span>
      {#if net.host}
        <div class="row">
          {#if !on}<button class="small" onclick={() => net.send({ type: 'select_dub', dub: dub.id })} title="Record more lines into this dub">Add to it</button>{/if}
          {#if dub.takes > 0}
            <button class="small" onclick={() => net.send({ type: 'watch_dub', dub: dub.id })}>▶ Watch</button>
            <button class="small" class:primary={redoing === dub.id} onclick={() => startRedo(dub)} title="A new dub that keeps some characters' takes from this one">
              Redo some characters…
            </button>
          {/if}
          <button
            class="small danger"
            onclick={() => confirm(`Delete "${dub.name}" and all its takes?`) && net.send({ type: 'delete_dub', dub: dub.id })}>Delete</button
          >
        </div>
        {#if redoing === dub.id}
          <div class="redo stack" transition:slide={{ duration: ms(220) }}>
            <span class="small">Keep these characters' takes. The others are recorded again in a new dub; "{dub.name}" stays as it is.</span>
            {#each dub.voices as v (v.character)}
              <label class="row small"><input type="checkbox" bind:group={keep} value={v.character} /> Keep {name(v.character)} <span class="muted">({v.names}, {v.lines} lines)</span></label>
            {/each}
            <div class="row">
              <button class="small primary" onclick={() => makeDub(dub.id)}>Make the new dub</button>
              <button class="small" onclick={() => (redoing = null)}>Cancel</button>
            </div>
          </div>
        {/if}
      {/if}
    </div>
  {/each}
</div>

<style>
  .dub {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    padding: 0.6rem 0.75rem;
    border-radius: 10px;
    border: 1px solid var(--line);
    background: var(--panel-2);
    text-align: left;
    transition:
      border-color 0.2s,
      box-shadow 0.25s,
      background-color 0.2s;
  }
  .dub:hover {
    border-color: color-mix(in srgb, var(--line) 50%, var(--muted));
  }
  .dub.on {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }
  button.dub {
    font-weight: normal;
    cursor: pointer;
  }
  .redo {
    padding: 0.5rem 0.6rem;
    border-radius: 8px;
    background: var(--panel);
    gap: 0.4rem;
  }
  .link {
    background: none;
    border: none;
    padding: 0 0.2rem;
    color: var(--muted);
  }
  h3 {
    margin: 0.3rem 0 0;
  }
</style>
