<script lang="ts">
  /** End credits: the person's text above and below the cast, how fast they roll, and the site credit. */
  import { slide } from 'svelte/transition'
  import { ms } from '../../../lib/motion'
  import type { ExportOptions } from '../../../protocol/ExportOptions'

  let { options = $bindable() }: { options: ExportOptions } = $props()
  const speedLabel = $derived(
    options.credits_speed <= 0.6 ? 'Slow' : options.credits_speed >= 1.6 ? 'Fast' : options.credits_speed === 1 ? 'Normal' : '',
  )
</script>

<label class="option">
  <input type="checkbox" bind:checked={options.credits} />
  <span><b>End credits</b><br /><span class="muted small">White text rolling up a black screen: the title and the cast.</span></span>
</label>

{#if options.credits}
  <div class="stack sub" transition:slide={{ duration: ms(200) }}>
    <label class="stack field">
      <span class="small">Your text above the cast <span class="muted">(optional)</span></span>
      <textarea rows="2" maxlength="2000" placeholder="A Friday night production" bind:value={options.credits_above}></textarea>
    </label>
    <label class="stack field">
      <span class="small">Your text below the cast <span class="muted">(optional)</span></span>
      <textarea rows="2" maxlength="2000" placeholder="Thanks for watching!" bind:value={options.credits_below}></textarea>
    </label>
    <label class="row speed">
      <span class="small">Speed</span>
      <span class="muted small">Slower</span>
      <input type="range" min="0.5" max="2" step="0.25" bind:value={options.credits_speed} />
      <span class="muted small">Faster</span>
      <span class="badge">{options.credits_speed}× {speedLabel}</span>
    </label>
    <label class="row"><input type="checkbox" bind:checked={options.credits_site_credit} /> Show "Dubbed with OpenDubOnline" with a link and QR code</label>
  </div>
{/if}
