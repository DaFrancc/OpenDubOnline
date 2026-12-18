<script lang="ts">
  /** Subtitles drawn on the picture: whose name goes first, the style, size, place and motion, with a sample line. */
  import { slide } from 'svelte/transition'
  import { ms } from '../../../lib/motion'
  import type { ExportOptions } from '../../../protocol/ExportOptions'

  let { options = $bindable() }: { options: ExportOptions } = $props()
</script>

<label class="option">
  <input type="checkbox" bind:checked={options.subtitles} />
  <span><b>Subtitles on the picture</b><br /><span class="muted small">Each line comes in as it's said and goes when it ends.</span></span>
</label>

{#if options.subtitles}
  <div class="stack sub captions" transition:slide={{ duration: ms(200) }}>
    <div class="sample" class:top={options.captions.position === 'top'}>
      <span
        class="line"
        class:outline={options.captions.look === 'outline'}
        style:font-size="{options.captions.size * 0.95}rem"
      >
        {#if options.captions.names !== 'none'}
          <b style:color={options.captions.colour_names ? 'var(--accent)' : undefined}>
            {options.captions.names === 'character' ? 'Alice' : options.captions.names === 'player' ? 'Sam' : 'Alice (Sam)'}
          </b>
        {/if}
        Who's at the door this late?
      </span>
    </div>
    <label class="row">
      <span class="small label">Name before each line</span>
      <select bind:value={options.captions.names}>
        <option value="character">The character</option>
        <option value="player">Who played it</option>
        <option value="both">Both</option>
        <option value="none">No name</option>
      </select>
    </label>
    {#if options.captions.names !== 'none'}
      <label class="row"><input type="checkbox" bind:checked={options.captions.colour_names} /> Names in their character's colour</label>
    {/if}
    <fieldset class="row">
      <legend class="small">Style</legend>
      <label class="row"><input type="radio" bind:group={options.captions.look} value="box" /> On a dark box</label>
      <label class="row"><input type="radio" bind:group={options.captions.look} value="outline" /> White with an outline</label>
    </fieldset>
    <label class="row slider">
      <span class="small label">Size</span>
      <input type="range" min="0.75" max="1.5" step="0.05" bind:value={options.captions.size} />
      <span class="badge">{Math.round(options.captions.size * 100)}%</span>
    </label>
    <fieldset class="row">
      <legend class="small">Where</legend>
      <label class="row"><input type="radio" bind:group={options.captions.position} value="bottom" /> Bottom</label>
      <label class="row"><input type="radio" bind:group={options.captions.position} value="top" /> Top</label>
    </fieldset>
    <fieldset class="row">
      <legend class="small">Coming and going</legend>
      <label class="row"><input type="radio" bind:group={options.captions.motion} value="rise" /> Rise and sink</label>
      <label class="row"><input type="radio" bind:group={options.captions.motion} value="fade" /> Fade</label>
      <label class="row"><input type="radio" bind:group={options.captions.motion} value="none" /> Cut</label>
    </fieldset>
    <label class="row"><input type="checkbox" bind:checked={options.captions.only_dubbed} /> Only lines someone recorded, not the original voices</label>
  </div>
{/if}

<style>
  .sample {
    display: flex;
    align-items: flex-end;
    justify-content: center;
    height: 5.5rem;
    padding: 0.6rem;
    border-radius: 8px;
    background: linear-gradient(160deg, #4a4f5e, #23252d);
    outline: 1px solid var(--line);
    overflow: hidden;
  }
  .sample.top {
    align-items: flex-start;
  }
  .sample .line {
    padding: 0.2rem 0.6rem;
    border-radius: 6px;
    background: rgb(10 8 14 / 0.8);
    color: #fff;
    transition: font-size 0.15s ease;
  }
  .sample .line.outline {
    background: none;
    text-shadow:
      0 0 3px #000,
      0 0 2px #000,
      0 1px 2px #000;
  }
</style>
