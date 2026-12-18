<script lang="ts">
  /**
   * "Download the video": the finished dub as a video, with optional extras
   * (subtitles on the picture, an opening cast card, end credits) and the
   * title and names changed for this video. Each section is its own part;
   * this one keeps the options, makes the video and downloads it.
   */
  import { slide } from 'svelte/transition'
  import { ms } from '../../../lib/motion'
  import type { ExportOptions } from '../../../protocol/ExportOptions'
  import { load, store, type Role } from './options'
  import NamesSection from './NamesSection.svelte'
  import CaptionsSection from './CaptionsSection.svelte'
  import IntroSection from './IntroSection.svelte'
  import CreditsSection from './CreditsSection.svelte'
  import './form.css'

  let { title = '', clipId = '', roles = [] }: { title?: string; clipId?: string; roles?: Role[] } = $props()

  let open = $state(false)
  // svelte-ignore state_referenced_locally
  let options: ExportOptions = $state(load(clipId))
  let making = $state(false)
  let progress = $state(0)
  let ready: { url: string; name: string } | null = $state(null)
  let error = $state('')

  // Every character has a place to type its names, empty for the defaults.
  $effect(() => {
    for (const role of roles) options.cast[role.id] ??= { name: '', players: '' }
  })

  $effect(() => {
    store(clipId, $state.snapshot(options))
    // A change of extras means a different video.
    ready = null
  })

  // New names alone change nothing in a video without extras, except its name.
  const plain = $derived(!options.subtitles && !options.intro && !options.credits)

  function download(url: string, name: string) {
    const a = document.createElement('a')
    a.href = url
    a.download = name
    document.body.append(a)
    a.click()
    a.remove()
  }

  /** Asks the host for the video, showing how far along it is, then downloads it. */
  async function make() {
    if (plain) {
      download('/api/export', '')
      return
    }
    making = true
    progress = 0
    error = ''
    const poll = setInterval(async () => {
      try {
        const r = await fetch('/api/export/progress')
        const { progress: p } = await r.json()
        if (typeof p === 'number') progress = p
      } catch {
        // The next try will do.
      }
    }, 600)
    try {
      const r = await fetch('/api/export', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify($state.snapshot(options)),
      })
      if (!r.ok) throw new Error(await r.text())
      const result = await r.json()
      ready = result
      download(result.url, result.name)
    } catch (e) {
      error = `The video couldn't be made: ${e instanceof Error ? e.message : e}`
    } finally {
      clearInterval(poll)
      making = false
    }
  }
</script>

<button class="small" class:on={open} onclick={() => (open = !open)} aria-expanded={open}>⬇ Download the video…</button>

{#if open}
  <div class="panel stack export" transition:slide={{ duration: ms(220) }}>
    <h2>Download the video</h2>
    <p class="muted small">Add any extras you like. With none, you get the video as it is, with subtitles you can turn on in your player.</p>

    <NamesSection bind:options {title} {roles} />
    <CaptionsSection bind:options />
    <IntroSection bind:options />
    <CreditsSection bind:options />

    {#if making}
      <div class="stack" transition:slide={{ duration: ms(200) }}>
        <div class="bar"><div style:width="{Math.round(progress * 100)}%"></div></div>
        <span class="muted small"><span class="spinner"></span> Making the video… {Math.round(progress * 100)}%. Extras take a little while.</span>
      </div>
    {/if}
    {#if error}<p class="error small">{error}</p>{/if}

    <div class="row">
      <button class="primary" disabled={making} onclick={make}>{plain ? 'Download' : making ? 'Making…' : 'Make and download'}</button>
      {#if ready && !making}
        <a class="button small" href={ready.url} download={ready.name}>Download again</a>
      {/if}
    </div>
  </div>
{/if}

<style>
  .export {
    width: 100%;
    margin-top: 0.4rem;
  }
  .export h2 {
    margin: 0;
  }
  .bar {
    height: 6px;
    border-radius: 3px;
    background: rgb(255 255 255 / 0.1);
    overflow: hidden;
  }
  .bar div {
    height: 100%;
    background: var(--accent);
    transition: width 0.5s ease;
  }
  .on {
    border-color: var(--accent);
  }
</style>
