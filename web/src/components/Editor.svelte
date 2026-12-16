<script lang="ts">
  import { onMount } from 'svelte'
  import { net, clipFile, fetchManifest } from '../lib/net.svelte'
  import { clock, newId, nextColor } from '../lib/format'
  import type { Manifest } from '../protocol/Manifest'
  import type { Line } from '../protocol/Line'
  import type { Segment } from '../protocol/Segment'
  import CharacterAvatar from './CharacterAvatar.svelte'

  let { clipId, close }: { clipId: string; close: () => void } = $props()

  const summary = $derived(net.state!.clips.find((c) => c.id === clipId))
  let manifest = $state<Manifest | null>(null)
  let saved = $state('')
  let video = $state<HTMLVideoElement>()
  let now = $state(0)
  let selected = $state<string | null>(null)
  let stillFor = $state('')
  let stopAt: number | null = null
  let finding = $state(false)

  onMount(async () => {
    const m = await fetchManifest(clipId, summary?.revision ?? 0)
    manifest = m
    saved = JSON.stringify(m)
    stillFor = m.characters[0]?.id ?? ''
  })

  const dirty = $derived(manifest !== null && JSON.stringify(manifest) !== saved)
  const duration = $derived(manifest?.duration || summary?.duration || 1)
  const sorted = $derived([...(manifest?.lines ?? [])].sort((a, b) => a.start - b.start))

  // Keep the media flags up to date while editing (separation may finish).
  $effect(() => {
    if (manifest && summary) {
      manifest.separated = summary.separated
    }
  })

  function save() {
    if (!manifest) return
    net.send({ type: 'save_manifest', clip: clipId, manifest: $state.snapshot(manifest) as Manifest })
    saved = JSON.stringify(manifest)
  }

  function leave() {
    if (dirty && !confirm('Leave without saving your changes?')) return
    close()
  }

  function timeUpdate() {
    if (!video) return
    now = video.currentTime
    if (stopAt !== null && now >= stopAt) {
      video.pause()
      stopAt = null
    }
  }

  function seek(t: number) {
    if (video) video.currentTime = Math.max(0, Math.min(duration, t))
    now = t
  }

  function playLine(line: Line) {
    if (!video) return
    selected = line.id
    video.currentTime = Math.max(0, line.start - 0.3)
    stopAt = line.end + 0.3
    video.play()
  }

  function addCharacter() {
    if (!manifest) return
    const id = newId()
    manifest.characters.push({
      id,
      name: `Character ${manifest.characters.length + 1}`,
      color: nextColor(manifest.characters.map((c) => c.color)),
      still: null,
    })
    stillFor = id
    return id
  }

  function removeCharacter(id: string) {
    if (!manifest) return
    const used = manifest.lines.filter((l) => l.character === id).length
    if (used && !confirm(`This character has ${used} lines. Delete them too?`)) return
    manifest.lines = manifest.lines.filter((l) => l.character !== id)
    manifest.characters = manifest.characters.filter((c) => c.id !== id)
  }

  function addLine(start = now, end = now + 2) {
    if (!manifest) return
    const character = (manifest.lines.find((l) => l.id === selected)?.character ?? manifest.characters[0]?.id) || addCharacter()!
    const line: Line = { id: newId(), character, start: round(start), end: round(Math.min(duration, end)), text: '' }
    manifest.lines.push(line)
    selected = line.id
  }

  function removeLine(id: string) {
    if (!manifest) return
    manifest.lines = manifest.lines.filter((l) => l.id !== id)
  }

  function addCut() {
    if (!manifest) return
    if (!manifest.cuts.some((c) => Math.abs(c - now) < 0.1)) manifest.cuts = [...manifest.cuts, round(now)].sort((a, b) => a - b)
  }

  const round = (t: number) => Math.round(t * 100) / 100

  async function findLines() {
    if (!manifest) return
    finding = true
    try {
      const response = await fetch(`/api/clips/${clipId}/find-lines`)
      if (!response.ok) throw new Error(await response.text())
      const segments: Segment[] = await response.json()
      const free = segments.filter((s) => !manifest!.lines.some((l) => l.start < s.end && l.end > s.start))
      if (free.length === 0) net.showError('No new speech found outside the lines you have')
      for (const s of free) addLine(s.start, s.end)
    } catch (e) {
      net.showError(`Finding lines failed: ${(e as Error).message}`)
    } finally {
      finding = false
    }
  }

  async function captureStill() {
    if (!manifest || !video || !stillFor) return
    // A square from the middle of the frame.
    const side = Math.min(video.videoWidth, video.videoHeight)
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = Math.min(320, side)
    canvas.getContext('2d')!.drawImage(video, (video.videoWidth - side) / 2, (video.videoHeight - side) / 2, side, side, 0, 0, canvas.width, canvas.height)
    const blob = await new Promise<Blob | null>((r) => canvas.toBlob(r, 'image/jpeg', 0.85))
    if (!blob) return
    const response = await fetch(`/api/clips/${clipId}/stills`, { method: 'POST', headers: { 'content-type': 'image/jpeg' }, body: blob })
    if (!response.ok) {
      net.showError(await response.text())
      return
    }
    const { file } = await response.json()
    const character = manifest.characters.find((c) => c.id === stillFor)
    if (character) character.still = file
  }

  function onKey(e: KeyboardEvent) {
    if ((e.target as HTMLElement).closest('input, textarea, select')) return
    if (e.key === ' ' && video) {
      e.preventDefault()
      if (video.paused) video.play()
      else video.pause()
    }
  }
</script>

<svelte:window onkeydown={onKey} />

{#if !manifest}
  <p class="muted">Loading…</p>
{:else}
  <div class="stack">
    <div class="row spread">
      <div class="row">
        <button onclick={leave}>← Back</button>
        <input class="title" bind:value={manifest.title} maxlength="100" />
      </div>
      <div class="row">
        {#if summary?.status.state === 'working'}
          <span class="small muted">{summary.status.task}… {Math.round(summary.status.progress * 100)}%</span>
        {:else if manifest.has_audio && !summary?.separated}
          <button onclick={() => net.send({ type: 'separate', clip: clipId })} title="Split the voices from the music and effects, so takes replace only the voices">
            Separate voices
          </button>
        {:else if summary?.separated}
          <span class="badge good">voices separated</span>
        {/if}
        <button class="primary" disabled={!dirty} onclick={save}>{dirty ? 'Save' : 'Saved'}</button>
      </div>
    </div>

    <div class="editor">
      <section class="stack">
        <div class="video">
          <!-- svelte-ignore a11y_media_has_caption -->
          <video bind:this={video} src={clipFile(clipId, 'video.mp4', summary?.revision)} controls preload="auto" ontimeupdate={timeUpdate} onseeked={timeUpdate}></video>
        </div>

        <!-- The timeline: lines as bars, cuts as marks. Click to move there. -->
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div
          class="timeline"
          onclick={(e) => {
            const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
            seek(((e.clientX - r.left) / r.width) * duration)
          }}
        >
          {#each manifest.cuts as cut (cut)}
            <div class="cut" style:left="{(cut / duration) * 100}%"></div>
          {/each}
          {#each manifest.lines as line (line.id)}
            {@const ch = manifest.characters.find((c) => c.id === line.character)}
            <div
              class="bar"
              class:selected={selected === line.id}
              style:left="{(line.start / duration) * 100}%"
              style:width="{Math.max(0.3, ((line.end - line.start) / duration) * 100)}%"
              style:background={ch?.color}
              title={line.text}
              onclick={(e) => {
                e.stopPropagation()
                selected = line.id
                seek(line.start)
              }}
            ></div>
          {/each}
          <div class="playhead" style:left="{(now / duration) * 100}%"></div>
        </div>
        <div class="row">
          <span class="muted small">{clock(now, 2)}</span>
          <button class="small" onclick={() => addLine()}>Add a line here</button>
          <button class="small" onclick={addCut}>Mark a cut here</button>
          {#if manifest.has_audio}
            <button class="small" disabled={finding} onclick={findLines} title="Add a line for each stretch of speech not covered yet">
              {finding ? 'Finding…' : 'Find lines automatically'}
            </button>
          {/if}
        </div>
        {#if manifest.has_audio && !summary?.separated}
          <p class="muted small">Finding lines works much better once voices are separated.</p>
        {/if}

        <div class="panel stack">
          <div class="row spread">
            <h3>Characters</h3>
            <button class="small" onclick={addCharacter}>Add a character</button>
          </div>
          {#each manifest.characters as ch (ch.id)}
            <div class="row">
              <CharacterAvatar character={ch} {clipId} />
              <input type="color" bind:value={ch.color} />
              <input class="grow" bind:value={ch.name} maxlength="40" />
              <button class="small danger" onclick={() => removeCharacter(ch.id)}>Delete</button>
            </div>
          {/each}
          {#if manifest.characters.length}
            <div class="row small">
              <span>Use the current frame as the picture of</span>
              <select bind:value={stillFor}>
                {#each manifest.characters as ch (ch.id)}<option value={ch.id}>{ch.name}</option>{/each}
              </select>
              <button class="small" onclick={captureStill}>Take picture</button>
            </div>
          {/if}
        </div>

        <div class="panel stack">
          <h3>Cuts</h3>
          {#if manifest.cuts.length === 0}
            <p class="muted small">Mark where the picture cuts to a new shot. Recording starts at the cut before a line, which feels more natural.</p>
          {/if}
          <div class="row">
            {#each manifest.cuts as cut (cut)}
              <span class="badge">
                <button class="link" onclick={() => seek(cut)}>{clock(cut, 2)}</button>
                <button class="link" title="Remove" onclick={() => (manifest!.cuts = manifest!.cuts.filter((c) => c !== cut))}>×</button>
              </span>
            {/each}
          </div>
        </div>
      </section>

      <section class="panel stack lines">
        <h3>Lines ({manifest.lines.length})</h3>
        {#if manifest.lines.length === 0}
          <p class="muted small">Play the clip and press "Add a line here" where someone speaks, or let the editor find the speech for you.</p>
        {/if}
        {#each sorted as line (line.id)}
          {@const ch = manifest.characters.find((c) => c.id === line.character)}
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div class="line" class:selected={selected === line.id} style:--color={ch?.color} onclick={() => (selected = line.id)}>
            <div class="row">
              <select bind:value={line.character}>
                {#each manifest.characters as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
              </select>
              <button class="small" onclick={() => playLine(line)}>Play</button>
              <button class="small danger" onclick={() => removeLine(line.id)}>Delete</button>
            </div>
            <textarea rows="2" placeholder="What they say" bind:value={line.text}></textarea>
            <div class="row small">
              <span>From</span>
              <input type="number" step="0.05" min="0" bind:value={line.start} />
              <button class="small" title="Start at the playhead" onclick={() => (line.start = round(now))}>Now</button>
              <span>to</span>
              <input type="number" step="0.05" min="0" bind:value={line.end} />
              <button class="small" title="End at the playhead" onclick={() => (line.end = round(now))}>Now</button>
            </div>
            {#if line.end <= line.start}<span class="badge bad">Ends before it starts</span>{/if}
          </div>
        {/each}
      </section>
    </div>
  </div>
{/if}

<style>
  .editor {
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(18rem, 2fr);
    gap: 1.2rem;
    align-items: start;
  }
  @media (max-width: 900px) {
    .editor {
      grid-template-columns: 1fr;
    }
  }
  .title {
    font-size: 1.1rem;
    font-weight: 700;
    min-width: 16rem;
  }
  .grow {
    flex: 1;
    min-width: 6rem;
  }
  .timeline {
    position: relative;
    height: 2.4rem;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    cursor: pointer;
    overflow: hidden;
  }
  .timeline .bar {
    position: absolute;
    top: 0.5rem;
    bottom: 0.5rem;
    border-radius: 3px;
    opacity: 0.8;
  }
  .timeline .bar.selected {
    opacity: 1;
    outline: 2px solid #fff;
  }
  .cut {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    background: var(--accent-2);
  }
  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    background: #fff;
    pointer-events: none;
  }
  .lines {
    max-height: calc(100vh - 8rem);
    overflow: auto;
  }
  .line {
    border: 1px solid var(--line);
    border-left: 4px solid var(--color, var(--line));
    border-radius: 8px;
    padding: 0.5rem;
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    background: var(--panel-2);
  }
  .line.selected {
    border-color: var(--accent);
    border-left-color: var(--color, var(--accent));
  }
  .line input[type='number'] {
    width: 5.5rem;
  }
  textarea {
    resize: vertical;
    width: 100%;
  }
  button.link {
    background: none;
    border: none;
    padding: 0 0.15em;
    color: inherit;
    font-weight: 600;
  }
</style>
