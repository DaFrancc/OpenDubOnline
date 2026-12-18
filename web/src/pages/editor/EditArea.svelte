<script lang="ts">
  /**
   * The editing area under the video (or across the page, with the big
   * timeline): the toolbar, the timeline itself, the in/out bar with what
   * can be done to that part of the clip, zoom, and the shortcuts panel.
   */
  import { clock } from '../../lib/format'
  import type { EditorSession } from './session.svelte'
  import { SHORTCUTS } from './keys'
  import Timeline from './Timeline.svelte'

  let { s }: { s: EditorSession } = $props()
  const range = $derived(s.range)
</script>

<div class="toolbar">
  <span class="time" title="Playhead">{clock(s.now, 2)}</span>
  <div class="group">
    <button class="tool" onclick={() => s.addLine()} title="Add a line at the playhead (A)">＋ Line <kbd>A</kbd></button>
    <button class="tool" onclick={() => s.splitAtPlayhead()} title="Split the line under the playhead; its words go where they are spoken (S or Ctrl B)">
      ✂ Split <kbd>S</kbd>
    </button>
    <button
      class="tool"
      disabled={!s.selectedLine}
      onclick={() => s.selectedLine && s.mergeWithNext(s.selectedLine)}
      title="Merge the selected line with the next one (M)"
    >
      ⇣ Merge <kbd>M</kbd>
    </button>
  </div>
  <div class="group">
    <button class="tool" onclick={() => s.addCut()} title="Mark a scene cut: recording starts from the cut before a line (C)">Scene cut <kbd>C</kbd></button>
  </div>
  <div class="group">
    <button class="tool" onclick={() => s.markIn()} title="Mark in (I)">In <kbd>I</kbd></button>
    <button class="tool" onclick={() => s.markOut()} title="Mark out (O)">Out <kbd>O</kbd></button>
  </div>
</div>

{#if s.manifest}
  <Timeline
    bind:this={s.timeline}
    bind:manifest={s.manifest}
    bind:selected={s.selected}
    duration={s.duration}
    now={s.now}
    playing={s.playing}
    waveform={s.waveform}
    {range}
    seek={(t: number) => s.seek(t)}
    lanes={s.big}
  />
{/if}

<div class="row under">
  {#if range.start !== null || range.end !== null}
    <div class="rangebar row small">
      <b>In</b> {range.start === null ? '–' : clock(range.start, 2)}
      <b>Out</b> {range.end === null ? '–' : clock(range.end, 2)}
      {#if s.hasRange}<span class="muted">({(range.end! - range.start!).toFixed(1)} s)</span>{/if}
      <span class="grow"></span>
      <button class="small" disabled={!s.hasRange} onclick={() => s.newClipFromRange()} title="Copy the part between in and out to a new clip, with its lines">
        Extract to new clip
      </button>
      <button class="small" disabled={!s.hasRange} onclick={() => s.trimToRange()} title="Keep only the part between in and out">Trim clip to in–out</button>
      <button class="small" onclick={() => s.clearRange()} title="Clear in and out (X)">Clear</button>
    </div>
  {:else}
    <span class="muted small hint">
      {s.big
        ? "Drag a line's bar to move it, its ends to trim it, or up and down to give it to another character. Drag anywhere else to scrub."
        : "Drag a line's bar to move it, or its ends to trim it. Drag anywhere else to scrub."}
    </span>
  {/if}
  <div class="row zoom">
    <button class="tool" onclick={() => s.timeline?.zoomBy(1 / 1.5)} title="Zoom out (−)">−</button>
    <button class="tool" onclick={() => s.timeline?.zoomFit()} title="Fit the whole clip (\)">Fit</button>
    <button class="tool" onclick={() => s.timeline?.zoomBy(1.5)} title="Zoom in (+)">+</button>
    <button class="tool" class:active={s.big} onclick={() => (s.big = !s.big)} title="A bigger timeline across the page, with a row for each character (T)">
      {s.big ? '⤡ Smaller timeline' : '⤢ Bigger timeline'}
    </button>
    <button class="tool" class:active={s.showKeys} onclick={() => (s.showKeys = !s.showKeys)} title="Keyboard shortcuts (?)">⌨ Shortcuts</button>
  </div>
</div>

{#if s.showKeys}
  <div class="panel keys small">
    {#each SHORTCUTS as [group, list] (group)}
      <div class="stack">
        <b>{group}</b>
        {#each list as [k, what] (k)}<span class="row"><kbd>{k}</kbd> {what}</span>{/each}
      </div>
    {/each}
  </div>
{/if}

<style>
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.35rem;
    padding: 0.3rem 0.4rem;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 10px;
  }
  .time {
    min-width: 4.4rem;
    font: 600 0.95rem/1 ui-monospace, 'SF Mono', Menlo, monospace;
    color: var(--accent-2);
  }
  .group {
    display: flex;
    gap: 0.1rem;
    padding-left: 0.35rem;
    border-left: 1px solid var(--line);
  }
  .tool {
    font-size: 0.85rem;
    padding: 0.25em 0.45em;
    background: none;
    border-color: transparent;
  }
  .tool:hover:not(:disabled),
  .tool.active {
    background: var(--panel-2);
    border-color: var(--line);
  }
  .tool kbd {
    opacity: 0.6;
    font-size: 0.7rem;
  }
  .under {
    flex-wrap: nowrap;
    align-items: center;
  }
  .under > :first-child {
    flex: 1;
    min-width: 0;
  }
  .zoom {
    gap: 0.1rem;
    flex: none;
  }
  .rangebar {
    padding: 0.35rem 0.6rem;
    border: 1px solid var(--accent-2);
    border-radius: 8px;
    background: color-mix(in srgb, var(--accent-2) 8%, var(--bg));
  }
  .hint {
    margin: 0;
  }
  .keys {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(14rem, 1fr));
    gap: 0.6rem 1.2rem;
  }
  .keys .stack {
    gap: 0.25rem;
  }
</style>
