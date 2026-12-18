<script lang="ts">
  import { slide } from 'svelte/transition'
  import type { ExportOptions } from '../protocol/ExportOptions'
  import { ms } from '../lib/motion'

  /** Download the finished dub, with optional extras: subtitles on the
   * picture, an opening cast card and end credits. */

  const KEY = 'opendub.export'
  const defaults: ExportOptions = {
    subtitles: false,
    intro: false,
    credits: false,
    credits_above: '',
    credits_below: '',
    credits_speed: 1,
  }

  function saved(): ExportOptions {
    try {
      return { ...defaults, ...JSON.parse(localStorage.getItem(KEY) ?? '{}') }
    } catch {
      return { ...defaults }
    }
  }

  let open = $state(false)
  let options: ExportOptions = $state(saved())
  let making = $state(false)
  let progress = $state(0)
  let ready: { url: string; name: string } | null = $state(null)
  let error = $state('')

  $effect(() => {
    localStorage.setItem(KEY, JSON.stringify(options))
    // A change of extras means a different video.
    ready = null
  })

  const plain = $derived(!options.subtitles && !options.intro && !options.credits)
  const speedLabel = $derived(
    options.credits_speed <= 0.6 ? 'Slow' : options.credits_speed >= 1.6 ? 'Fast' : options.credits_speed === 1 ? 'Normal' : '',
  )

  function download(url: string, name: string) {
    const a = document.createElement('a')
    a.href = url
    a.download = name
    document.body.append(a)
    a.click()
    a.remove()
  }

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

    <label class="option">
      <input type="checkbox" bind:checked={options.subtitles} />
      <span><b>Subtitles on the picture</b><br /><span class="muted small">Each line rises in and fades up as it's said, then sinks away.</span></span>
    </label>
    <label class="option">
      <input type="checkbox" bind:checked={options.intro} />
      <span><b>Opening cast card</b><br /><span class="muted small">A few seconds before the clip saying who voices which character.</span></span>
    </label>
    <label class="option">
      <input type="checkbox" bind:checked={options.credits} />
      <span><b>End credits</b><br /><span class="muted small">White text rolling up a black screen: the title and the cast.</span></span>
    </label>

    {#if options.credits}
      <div class="stack credits" transition:slide={{ duration: ms(200) }}>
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
      </div>
    {/if}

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
  .option {
    display: flex;
    gap: 0.6rem;
    align-items: flex-start;
    cursor: pointer;
  }
  .option input {
    margin-top: 0.25rem;
  }
  .credits {
    padding-left: 1.6rem;
  }
  .field textarea {
    width: 100%;
    resize: vertical;
  }
  .speed input {
    flex: 1;
    min-width: 6rem;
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
  .error {
    color: var(--bad, #ff6b6b);
    margin: 0;
  }
  .on {
    border-color: var(--accent);
  }
</style>
