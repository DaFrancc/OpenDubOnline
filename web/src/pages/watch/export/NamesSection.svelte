<script lang="ts">
  /** "Title and names": the video's title, each character's name and who played it, for this video only. */
  import { slide } from 'svelte/transition'
  import { ms } from '../../../lib/motion'
  import type { ExportOptions } from '../../../protocol/ExportOptions'
  import { renamed, type Role } from './options'

  let { options = $bindable(), title, roles }: { options: ExportOptions; title: string; roles: Role[] } = $props()
  let open = $state(false)
  const changed = $derived(renamed(options))

  function reset() {
    options.title = ''
    for (const role of roles) options.cast[role.id] = { name: '', players: '' }
  }
</script>

<div class="stack names">
  <button class="link" onclick={() => (open = !open)} aria-expanded={open}>
    {open ? '▾' : '▸'} Title and names{changed ? ' (changed)' : ''}
  </button>
  {#if open}
    <div class="stack sub" transition:slide={{ duration: ms(200) }}>
      <p class="muted small">For this video only: the clip and the dub keep their names. Leave a box empty to keep what it shows.</p>
      <label class="stack field">
        <span class="small">Title</span>
        <input type="text" maxlength="200" placeholder={title} bind:value={options.title} />
      </label>
      {#if roles.length}
        <div class="cast">
          <span class="small muted">Character</span>
          <span class="small muted">Played by</span>
          {#each roles as role (role.id)}
            {#if options.cast[role.id]}
              <label class="row who">
                <span class="dot" style:background={role.color}></span>
                <input type="text" maxlength="100" placeholder={role.name} aria-label="Name for {role.name}" bind:value={options.cast[role.id].name} />
              </label>
              <input
                type="text"
                maxlength="100"
                placeholder={role.players || 'Original voice'}
                aria-label="Who played {role.name}"
                bind:value={options.cast[role.id].players}
              />
            {/if}
          {/each}
        </div>
      {/if}
      {#if changed}
        <div><button class="small" onclick={reset}>Use the original names</button></div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .link {
    align-self: flex-start;
    background: none;
    border: 0;
    padding: 0;
    color: var(--text);
    font-weight: 600;
    text-align: left;
    cursor: pointer;
  }
  .link:hover {
    color: var(--accent);
  }
  .cast {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.4rem 0.6rem;
    align-items: center;
  }
  .cast input {
    width: 100%;
    min-width: 0;
  }
  .who {
    gap: 0.5rem;
    flex-wrap: nowrap;
  }
  .dot {
    flex: none;
    width: 0.8rem;
    height: 0.8rem;
    border-radius: 50%;
  }
</style>
