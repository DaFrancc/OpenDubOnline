<script lang="ts">
  import { slide } from 'svelte/transition'
  import type { ExportOptions } from '../protocol/ExportOptions'
  import { ms } from '../lib/motion'
  import { onDestroy } from 'svelte'

  type Role = { id: string; name: string; color: string; players: string }
  let { title = '', clipId = '', roles = [] }: { title?: string; clipId?: string; roles?: Role[] } = $props()

  /** Download the finished dub, with optional extras: subtitles on the
   * picture, an opening cast card and end credits. The title and names can
   * be changed for the video without touching the clip. */

  // The look is kept for every clip; the names only for the clip they are for.
  const KEY = 'opendub.export'
  const namesKey = $derived(`opendub.export.names.${clipId}`)
  const defaults: ExportOptions = {
    title: '',
    cast: {},
    subtitles: false,
    captions: { names: 'character', colour_names: true, look: 'box', size: 1, position: 'bottom', motion: 'rise', only_dubbed: false },
    intro: false,
    intro_tagline: '',
    intro_background: 'clip',
    intro_seconds: 5,
    intro_transition: 'separate',
    intro_crossfade: 1,
    intro_site_credit: true,
    credits: false,
    credits_above: '',
    credits_below: '',
    credits_speed: 1,
    credits_site_credit: true,
  }

  function read(key: string): Record<string, any> {
    try {
      return JSON.parse(localStorage.getItem(key) ?? '{}') ?? {}
    } catch {
      return {}
    }
  }

  function saved(): ExportOptions {
    const look = read(KEY)
    const names = read(`opendub.export.names.${clipId}`)
    return {
      ...defaults,
      ...look,
      captions: { ...defaults.captions, ...(look.captions ?? {}) },
      title: typeof names.title === 'string' ? names.title : '',
      cast: names.cast && typeof names.cast === 'object' ? names.cast : {},
    }
  }

  let open = $state(false)
  let options: ExportOptions = $state(saved())
  let making = $state(false)
  let progress = $state(0)
  let ready: { url: string; name: string } | null = $state(null)
  let error = $state('')

  // Every character has a place to type its names, empty for the defaults.
  $effect(() => {
    for (const role of roles) options.cast[role.id] ??= { name: '', players: '' }
  })

  $effect(() => {
    const { title, cast, ...look } = $state.snapshot(options)
    localStorage.setItem(KEY, JSON.stringify(look))
    localStorage.setItem(namesKey, JSON.stringify({ title, cast }))
    // A change of extras means a different video.
    ready = null
  })

  // A picture of the opening card, made again a moment after its settings change.
  let preview: string | null = $state(null)
  let previewing = $state(false)
  let previewError = $state('')
  let previewTimer: ReturnType<typeof setTimeout> | undefined
  let previewRun = 0

  $effect(() => {
    if (!open || !options.intro) return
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

  // New names alone change nothing in a video without extras, except its name.
  const plain = $derived(!options.subtitles && !options.intro && !options.credits)
  const renamed = $derived(
    options.title.trim() !== '' || Object.values(options.cast).some((c) => c.name.trim() || c.players.trim()),
  )
  let names = $state(false)

  function reset() {
    options.title = ''
    for (const role of roles) options.cast[role.id] = { name: '', players: '' }
  }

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

    <div class="stack names">
      <button class="link" onclick={() => (names = !names)} aria-expanded={names}>
        {names ? '▾' : '▸'} Title and names{renamed ? ' (changed)' : ''}
      </button>
      {#if names}
        <div class="stack sub" transition:slide={{ duration: ms(200) }}>
          <p class="muted small">
            For this video only: the clip and the dub keep their names. Leave a box empty to keep what it shows.
          </p>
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
          {#if renamed}
            <div><button class="small" onclick={reset}>Use the original names</button></div>
          {/if}
        </div>
      {/if}
    </div>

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
  .sub {
    padding-left: 1.6rem;
  }
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    gap: 0.3rem 1rem;
  }
  legend {
    padding: 0;
    margin-bottom: 0.3rem;
  }
  .field input {
    width: 100%;
  }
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
  .field textarea {
    width: 100%;
    resize: vertical;
  }
  .slider input,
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
  .label {
    min-width: 5.5rem;
  }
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
