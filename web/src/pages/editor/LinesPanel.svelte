<script lang="ts">
  /**
   * The Lines tab: the speech tools (transcribe, find where people speak,
   * tell who is talking, the speech model) and the list of lines in time
   * order. Each line is a `LineItem`.
   */
  import type { EditorSession } from './session.svelte'
  import LineItem from './LineItem.svelte'

  let { s }: { s: EditorSession } = $props()
  const manifest = $derived(s.manifest!)
  /** The speech tools can't run while another job is going. */
  const blocked = $derived(!!s.busy || s.working)
</script>

<div class="stack pane">
  {#if manifest.has_audio}
    {#if manifest.lines.length === 0}
      <div class="start stack">
        <h3>Let the computer write the lines</h3>
        <p class="small muted">
          It listens to the clip, adds a line for each sentence and works out who says it. Grunts and other sounds become "(sound)" lines.
          {#if !s.summary?.separated}Voices are isolated first, which makes it far more accurate.{/if}
        </p>
        <label class="row small">How many people talk? {@render peopleCount()}</label>
        <button class="primary big" disabled={blocked} onclick={() => s.transcribe()}>✨ Transcribe</button>
        <p class="small muted">Or play the clip and press <kbd>A</kbd> wherever someone speaks.</p>
      </div>
    {:else}
      <div class="row">
        <button
          class="primary small"
          disabled={blocked}
          onclick={() => s.transcribe()}
          title="Fill in empty lines, and add lines for speech and sounds not covered yet. Lines with text are left alone."
        >
          ✨ Transcribe
        </button>
        <button class="small" disabled={blocked} onclick={() => s.findLines()} title="Add an empty line for each stretch of speech not covered yet">
          Only find where people speak
        </button>
      </div>
      <div class="row">
        <button
          class="small"
          disabled={blocked}
          onclick={() => s.whoIsTalking()}
          title="Listen to every line's voice, and give the lines of each voice to one character"
        >
          👥 Who's talking?
        </button>
        {@render peopleCount()}
      </div>
    {/if}
    <details class="small">
      <summary class="muted">Speech model: {s.modelInfo?.name ?? s.model}</summary>
      <div class="stack model">
        <select bind:value={s.model} title="Speech model">
          {#each s.models as m (m.id)}
            <option value={m.id}>
              {m.name} · {m.size_mb >= 1000 ? `${(m.size_mb / 1000).toFixed(1)} GB` : `${m.size_mb} MB`}{m.downloaded ? '' : ' (downloads first)'}
            </option>
          {/each}
        </select>
        {#if s.modelInfo}<span class="muted">{s.modelInfo.note}</span>{/if}
        {#if manifest.lines.length === 0}
          <button class="small" disabled={blocked} onclick={() => s.findLines()} title="Add an empty line for each stretch of speech">
            Only find where people speak
          </button>
        {/if}
      </div>
    </details>
  {:else if manifest.lines.length === 0}
    <p class="muted small">This clip has no sound. Play it and press <kbd>A</kbd> wherever someone should speak.</p>
  {/if}

  <div class="list">
    {#each s.sorted as line (line.id)}
      <LineItem {s} {line} />
    {/each}
  </div>
  {#if manifest.lines.length > 0}
    <p class="muted small">Click a line to edit it. ↑ ↓ move between lines.</p>
  {/if}
</div>

{#snippet peopleCount()}
  <select class="small" bind:value={s.voiceCount} title="How many people talk in this clip: lines are split into that many characters">
    <option value={0}>Work out how many</option>
    {#each [1, 2, 3, 4, 5, 6, 7, 8] as n (n)}<option value={n}>{n} {n === 1 ? 'person' : 'people'}</option>{/each}
  </select>
{/snippet}

<style>
  .pane {
    padding: 0.8rem 1rem;
    overflow: auto;
  }
  .start {
    text-align: center;
    align-items: center;
    padding: 1rem 0.5rem;
    border: 1px dashed var(--line);
    border-radius: 10px;
  }
  .start p {
    margin: 0;
  }
  .model {
    padding-top: 0.4rem;
  }
  details summary {
    cursor: pointer;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }
  select.small {
    font-size: 0.85rem;
    padding: 0.2em 0.4em;
  }
</style>
