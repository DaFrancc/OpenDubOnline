<script lang="ts">
  /**
   * One line in the Lines tab. Closed, it is a row: who says it, when, and
   * the start of its words. Selected, it opens: who says it (a chip per
   * character), the words, start and end, and play, split, merge and delete.
   * "Split at a word" shows the line's words as the speech model heard them,
   * with ✂ between each two.
   */
  import { clock } from '../../lib/format'
  import type { Line } from '../../protocol/Line'
  import CharacterAvatar from '../../components/CharacterAvatar.svelte'
  import { round, type EditorSession } from './session.svelte'

  let { s, line }: { s: EditorSession; line: Line } = $props()
  const manifest = $derived(s.manifest!)
  const ch = $derived(manifest.characters.find((c) => c.id === line.character))
  const timed = $derived(s.timedWords(line))
  const open = $derived(s.selected === line.id)
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div
  class="line"
  class:selected={open}
  style:--color={ch?.color}
  data-line={line.id}
  data-text={line.text}
  data-start={line.start}
  data-character={ch?.name}
  onclick={() => !open && s.goTo(line)}
>
  {#if !open}
    <div class="row compact">
      {#if ch}<CharacterAvatar character={ch} clipId={s.clipId} size={1.5} />{/if}
      <span class="muted small at">{clock(line.start)}</span>
      <span class="preview" class:empty={!line.text.trim()}>{line.text.trim() || 'No text yet'}</span>
      {#if line.end <= line.start}<span class="badge bad">!</span>{/if}
    </div>
  {:else}
    <div class="chips">
      {#each manifest.characters as c, i (c.id)}
        <button class="chip" class:on={line.character === c.id} style:--color={c.color} title="{c.name} says this ({i + 1})" onclick={() => (line.character = c.id)}>
          <span class="dot"></span>{c.name}
        </button>
      {/each}
      <button class="chip" onclick={() => s.newCharacterFor(line)} title="Add a character and give them this line">＋</button>
    </div>
    {#if timed}
      <div class="words">
        {#each timed as w, i (i)}
          {#if i > 0}
            <button
              class="splitter"
              title="Split here, at {clock(w.start, 2)}"
              onclick={(e) => {
                e.stopPropagation()
                s.splitAtWord(line, timed, i)
              }}>✂</button
            >
          {/if}
          <button
            class="word"
            title="{clock(w.start, 2)}–{clock(w.end, 2)}: play"
            onclick={(e) => {
              e.stopPropagation()
              s.playFrom(w.start - 0.05, w.end + 0.1)
            }}>{w.text}</button
          >
        {/each}
      </div>
      <p class="muted small">Click ✂ between two words to split the line there. Click a word to hear it.</p>
    {/if}
    <textarea rows="2" placeholder="What they say" bind:value={line.text}></textarea>
    {#if line.text.trim() === '(sound)'}
      <p class="muted small">A sound, not words: players make it however they like.</p>
    {/if}
    <div class="row small times">
      <span>Start</span>
      <input type="number" step="0.05" min="0" bind:value={line.start} aria-label="Start (seconds)" />
      <button class="small" title="Set to the playhead ([)" onclick={() => (line.start = round(s.now))}>Now</button>
      <span>End</span>
      <input type="number" step="0.05" min="0" bind:value={line.end} aria-label="End (seconds)" />
      <button class="small" title="Set to the playhead (])" onclick={() => (line.end = round(s.now))}>Now</button>
    </div>
    {#if line.end <= line.start}<span class="badge bad">Ends before it starts</span>{/if}
    <div class="row">
      <button class="small" onclick={() => s.playLine(line)} title="P">▶ Play</button>
      {#if manifest.has_audio && line.text.trim()}
        <button
          class="small"
          class:active={!!timed}
          disabled={s.loadingWords === line.id}
          onclick={() => s.toggleWords(line)}
          title="Pick a word to split the line at: the program finds when it is spoken"
        >
          {s.loadingWords === line.id ? 'Timing words…' : '✂ Split at a word'}
        </button>
      {/if}
      <button class="small" onclick={() => s.mergeWithNext(line)} title="Merge with the next line (M)">Merge ↓</button>
      <span class="grow"></span>
      <button class="small danger" onclick={() => s.removeLine(line.id)} title="Delete">Delete</button>
    </div>
  {/if}
</div>

<style>
  .line {
    border: 1px solid var(--line);
    border-left: 4px solid var(--color, var(--line));
    border-radius: 8px;
    padding: 0.35rem 0.5rem;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    background: var(--panel-2);
    cursor: pointer;
  }
  .line:hover:not(.selected) {
    border-color: var(--muted);
    border-left-color: var(--color, var(--muted));
  }
  .line.selected {
    border-color: var(--accent);
    border-left-color: var(--color, var(--accent));
    padding: 0.6rem;
    cursor: default;
  }
  .compact {
    flex-wrap: nowrap;
    gap: 0.5rem;
  }
  .at {
    font-variant-numeric: tabular-nums;
    min-width: 2.6rem;
  }
  .preview {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .preview.empty {
    color: var(--muted);
    font-style: italic;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.3rem;
  }
  .chip {
    font-size: 0.85rem;
    padding: 0.2em 0.7em;
    border-radius: 999px;
    background: var(--bg);
  }
  .chip .dot {
    width: 0.6rem;
    height: 0.6rem;
    border-radius: 50%;
    background: var(--color);
  }
  .chip.on {
    background: var(--color);
    border-color: var(--color);
    color: #15131b;
  }
  .chip.on .dot {
    background: #15131b;
  }
  .times {
    flex-wrap: nowrap;
  }
  .times input[type='number'] {
    width: 4.6rem;
  }
  button.active {
    border-color: var(--accent);
  }
  .words {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.15rem;
    padding: 0.3rem;
    background: var(--panel);
    border-radius: 6px;
  }
  .word {
    padding: 0.1em 0.35em;
    font-weight: 500;
    background: none;
    border-color: transparent;
  }
  .word:hover {
    border-color: var(--line);
  }
  .splitter {
    padding: 0 0.2em;
    font-size: 0.75rem;
    background: none;
    border: none;
    color: var(--muted);
    opacity: 0.5;
  }
  .splitter:hover {
    opacity: 1;
    color: var(--accent);
  }
  textarea {
    resize: vertical;
    width: 100%;
  }
</style>
