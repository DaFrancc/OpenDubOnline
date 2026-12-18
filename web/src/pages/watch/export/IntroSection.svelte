<script lang="ts">
  /** The opening cast card: its settings, and a picture of it the host draws a moment after they change. */
  import { slide } from 'svelte/transition'
  import { ms } from '../../../lib/motion'
  import type { ExportOptions } from '../../../protocol/ExportOptions'
  import { onDestroy } from 'svelte'

  let { options = $bindable() }: { options: ExportOptions } = $props()

  let preview: string | null = $state(null)
  let previewing = $state(false)
  let previewError = $state('')
  let previewTimer: ReturnType<typeof setTimeout> | undefined
  /** Counts previews asked for, so only the latest one is shown. */
  let previewRun = 0

  $effect(() => {
    if (!options.intro) return
    // Only what the card shows, so typing credits does not redraw it.
    const { title, cast, intro_tagline, intro_background, intro_seconds, intro_transition, intro_crossfade, intro_site_credit } =
      $state.snapshot(options)
    const body = JSON.stringify({
      intro: true,
      title,
      cast,
      intro_tagline,
      intro_background,
      intro_seconds,
      intro_transition,
      intro_crossfade,
      intro_site_credit,
    })
    clearTimeout(previewTimer)
    previewTimer = setTimeout(() => loadPreview(body), 500)
  })

  async function loadPreview(body: string) {
    const run = ++previewRun
    previewing = true
    previewError = ''
    try {
      const r = await fetch('/api/export/intro-preview', { method: 'POST', headers: { 'content-type': 'application/json' }, body })
      if (!r.ok) throw new Error(await r.text())
      const url = URL.createObjectURL(await r.blob())
      if (run !== previewRun) return URL.revokeObjectURL(url)
      if (preview) URL.revokeObjectURL(preview)
      preview = url
    } catch (e) {
      if (run === previewRun) previewError = `No preview: ${e instanceof Error ? e.message : e}`
    } finally {
      if (run === previewRun) previewing = false
    }
  }

  onDestroy(() => {
    clearTimeout(previewTimer)
    if (preview) URL.revokeObjectURL(preview)
  })
</script>

<label class="option">
  <input type="checkbox" bind:checked={options.intro} />
  <span><b>Opening cast card</b><br /><span class="muted small">A card before the clip saying who plays which character.</span></span>
</label>

{#if options.intro}
  <div class="stack sub" transition:slide={{ duration: ms(200) }}>
    <div class="preview">
      {#if preview}<img src={preview} alt="How the opening card looks" />{/if}
      {#if previewing || !preview}<span class="loading"><span class="spinner"></span>{preview ? '' : ' Drawing the card…'}</span>{/if}
    </div>
    {#if previewError}<p class="error small">{previewError}</p>{/if}
    <label class="stack field">
      <span class="small">A line under the title <span class="muted">(optional)</span></span>
      <input type="text" maxlength="200" placeholder="A Friday night production" bind:value={options.intro_tagline} />
    </label>
    <fieldset class="row">
      <legend class="small">Behind the card</legend>
      <label class="row"><input type="radio" bind:group={options.intro_background} value="clip" /> A blurred frame from the clip</label>
      <label class="row"><input type="radio" bind:group={options.intro_background} value="plain" /> Plain dark</label>
    </fieldset>
    <label class="row slider">
      <span class="small">Shows for</span>
      <input type="range" min="3" max="12" step="0.5" bind:value={options.intro_seconds} />
      <span class="badge">{options.intro_seconds} s</span>
    </label>
    <fieldset class="stack">
      <legend class="small">Into the clip</legend>
      <label class="row"><input type="radio" bind:group={options.intro_transition} value="separate" /> A card of its own: it fades to black, then the clip starts</label>
      <label class="row"><input type="radio" bind:group={options.intro_transition} value="crossfade" /> Cross-fade: the card dissolves into the start of the clip</label>
      {#if options.intro_transition === 'crossfade'}
        <label class="row slider" transition:slide={{ duration: ms(160) }}>
          <span class="small">Cross-fade takes</span>
          <input type="range" min="0.5" max="3" step="0.25" bind:value={options.intro_crossfade} />
          <span class="badge">{options.intro_crossfade} s</span>
        </label>
      {/if}
    </fieldset>
    <label class="row"><input type="checkbox" bind:checked={options.intro_site_credit} /> Show "Made with OpenDubOnline" with a link and QR code</label>
  </div>
{/if}

<style>
  .preview {
    position: relative;
    aspect-ratio: 16 / 9;
    border-radius: 8px;
    overflow: hidden;
    background: var(--bg);
    outline: 1px solid var(--line);
  }
  .preview img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    display: block;
  }
  .preview .loading {
    position: absolute;
    top: 0.5rem;
    right: 0.6rem;
    color: var(--muted);
    font-size: 0.85rem;
  }
  .preview img + .loading {
    inset: auto 0.6rem 0.5rem auto;
  }
</style>
