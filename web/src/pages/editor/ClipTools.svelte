<script lang="ts">
  /** "More clip tools", folded away under the video: splitting the clip in two, and the list of scene cuts. */
  import { clock } from '../../lib/format'
  import type { EditorSession } from './session.svelte'

  let { s }: { s: EditorSession } = $props()
  const cuts = $derived(s.manifest?.cuts ?? [])
</script>

<details class="panel more">
  <summary><b>More clip tools</b> <span class="muted small">split the clip in two, scene cuts</span></summary>
  <div class="stack">
    <div class="row">
      <button class="small" onclick={() => s.splitClipHere()} title="Split the clip into two clips at the playhead">Split clip at playhead</button>
      <span class="muted small">To join clips, use "Join clips" in your clip list.</span>
    </div>
    <div class="stack">
      <span class="small"><b>Scene cuts</b> <span class="muted">· where the picture changes shot, shown on the timeline</span></span>
      {#if cuts.length === 0}
        <p class="muted small">None yet. Press C where the picture cuts to a new shot.</p>
      {/if}
      <div class="row">
        {#each cuts as cut (cut)}
          <span class="badge">
            <button class="link" onclick={() => s.seek(cut)}>{clock(cut, 2)}</button>
            <button class="link" title="Remove" onclick={() => s.removeCut(cut)}>×</button>
          </span>
        {/each}
      </div>
    </div>
  </div>
</details>

<style>
  .more summary {
    cursor: pointer;
  }
  .more[open] summary {
    margin-bottom: 0.6rem;
  }
  button.link {
    background: none;
    border: none;
    padding: 0 0.15em;
    color: inherit;
    font-weight: 600;
  }
</style>
