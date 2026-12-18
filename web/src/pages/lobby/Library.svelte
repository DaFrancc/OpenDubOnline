<script lang="ts">
  /**
   * The host's clip library: import a video or an .odub package, pick a clip
   * to play, open one in the editor, delete one, or join clips into one.
   */
  import { net, clipFile } from '../../lib/net.svelte'
  import { clock } from '../../lib/format'

  let { edit }: { edit: (id: string) => void } = $props()

  let uploading = $state<{ name: string; progress: number } | null>(null)
  let videoInput: HTMLInputElement
  let packageInput: HTMLInputElement

  function upload(url: string, file: File, headers: Record<string, string> = {}) {
    uploading = { name: file.name, progress: 0 }
    const xhr = new XMLHttpRequest()
    xhr.open('POST', url)
    for (const [k, v] of Object.entries(headers)) xhr.setRequestHeader(k, v)
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable && uploading) uploading.progress = e.loaded / e.total
    }
    xhr.onloadend = () => {
      uploading = null
      if (xhr.status !== 200) net.showError(xhr.responseText || 'The upload failed')
    }
    xhr.send(file)
  }

  function importVideo() {
    const file = videoInput.files?.[0]
    if (file) upload('/api/clips', file, { 'x-file-name': encodeURIComponent(file.name) })
    videoInput.value = ''
  }

  function openPackage() {
    const file = packageInput.files?.[0]
    if (file) upload('/api/packages', file)
    packageInput.value = ''
  }

  /** A file dropped on the list: a shared clip or a video. */
  let dragging = $state(false)
  function drop(e: DragEvent) {
    e.preventDefault()
    dragging = false
    const file = e.dataTransfer?.files[0]
    if (!file || uploading) return
    if (file.name.toLowerCase().endsWith('.odub')) upload('/api/packages', file)
    else upload('/api/clips', file, { 'x-file-name': encodeURIComponent(file.name) })
  }

  function details(clip: { characters: number; lines: number; separated: boolean }) {
    const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`
    return [plural(clip.characters, 'character'), plural(clip.lines, 'line'), clip.separated ? 'voices isolated' : ''].filter(Boolean).join(' · ')
  }

  // Joining: clips picked in order, then joined into a new clip.
  let joining = $state(false)
  let picked = $state<string[]>([])
  let joinTitle = $state('')

  function pick(id: string) {
    picked = picked.includes(id) ? picked.filter((p) => p !== id) : [...picked, id]
  }

  async function join() {
    const response = await fetch('/api/join', {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ clips: picked, title: joinTitle }),
    })
    if (!response.ok) {
      net.showError(await response.text())
      return
    }
    joining = false
    picked = []
    joinTitle = ''
  }

  function remove(id: string, title: string) {
    if (confirm(`Delete "${title}" and its takes?`)) net.send({ type: 'delete_clip', clip: id })
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="panel stack"
  class:dragging
  ondragover={(e) => {
    e.preventDefault()
    dragging = true
  }}
  ondragleave={() => (dragging = false)}
  ondrop={drop}
>
  <div class="row spread">
    <h2>Your clips</h2>
    <div class="row">
      <button class="primary" onclick={() => videoInput.click()}>Import video</button>
      <button onclick={() => packageInput.click()} title="Open a clip someone exported from OpenDubOnline (an .odub file), with its lines and characters">
        Open a shared clip
      </button>
      {#if net.state!.clips.length > 1}
        <button class:active={joining} onclick={() => ((joining = !joining), (picked = []))}>Join clips</button>
      {/if}
    </div>
  </div>
  {#if joining}
    <div class="panel-2 stack join">
      <p class="small">Click the clips in the order they should play. Their lines, scene cuts and characters come along; characters with the same name become one.</p>
      <div class="row">
        <input class="grow" placeholder="Title (optional)" maxlength="100" bind:value={joinTitle} />
        <button class="primary" disabled={picked.length < 2} onclick={join}>Join {picked.length || ''} clips</button>
        <button onclick={() => ((joining = false), (picked = []))}>Cancel</button>
      </div>
    </div>
  {/if}
  <input type="file" accept="video/*,.mkv,.mov,.avi,.webm" hidden bind:this={videoInput} onchange={importVideo} />
  <input type="file" accept=".odub,application/zip" hidden bind:this={packageInput} onchange={openPackage} />

  {#if uploading}
    <div>
      <span class="small">Uploading {uploading.name}…</span>
      <div class="progress"><div style:width="{uploading.progress * 100}%"></div></div>
    </div>
  {/if}

  {#if net.state!.clips.length === 0 && !uploading}
    <button class="dropzone" onclick={() => videoInput.click()}>
      <b>Drop a video here</b>
      <span class="muted small">or click to pick one. Any common format works: MP4, MKV, MOV, WebM…</span>
    </button>
  {:else}
    <p class="muted small">Tip: drop a video or a shared clip anywhere here to import it.</p>
  {/if}

  {#each net.state!.clips as clip (clip.id)}
    {@const chosen = net.state!.clip === clip.id}
    <div class="clip" class:chosen>
      {#if joining && clip.status.state === 'ready'}
        <button class="pick" class:on={picked.includes(clip.id)} onclick={() => pick(clip.id)} title="Pick for joining">
          {picked.includes(clip.id) ? picked.indexOf(clip.id) + 1 : ''}
        </button>
      {/if}
      {#if clip.status.state === 'ready'}
        <img src={clipFile(clip.id, 'poster.jpg', clip.revision)} alt="" />
      {:else}
        <div class="placeholder"></div>
      {/if}
      <div class="stack info">
        <div class="row spread">
          <b>{clip.title}</b>
          <span class="muted small">{clock(clip.duration, 0)}</span>
        </div>
        <span class="muted small">
          {details(clip)}
          {#if !clip.has_audio && clip.status.state === 'ready'}<span class="badge warn">no sound</span>{/if}
        </span>
        {#if clip.status.state === 'working'}
          <div>
            <span class="small muted">{clip.status.task}…</span>
            <div class="progress"><div style:width="{clip.status.progress * 100}%"></div></div>
          </div>
        {:else if clip.status.state === 'failed'}
          <p class="small" style:color="var(--bad)">{clip.status.message}</p>
          <div class="row"><button class="small danger" onclick={() => remove(clip.id, clip.title)}>Delete</button></div>
        {:else}
          <div class="row">
            {#if chosen}
              <span class="badge good">✓ Playing this</span>
            {:else}
              <button class="small primary" onclick={() => net.send({ type: 'select_clip', clip: clip.id })}>Play this clip</button>
            {/if}
            <button class="small" onclick={() => edit(clip.id)}>Edit</button>
            <details class="menu">
              <summary class="button small" title="More">⋯</summary>
              <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
              <div class="menu-items panel" onclick={(e) => ((e.currentTarget.closest('details') as HTMLDetailsElement).open = false)}>
                {#if clip.has_audio && !clip.separated}
                  <button class="small" onclick={() => net.send({ type: 'separate', clip: clip.id })} title="Pull the voices away from the music and effects">
                    Isolate voices
                  </button>
                {/if}
                <a class="button small" href="/api/clips/{clip.id}/package" download title="Save the clip with its lines and characters, to share or keep">Export to share</a>
                <button class="small danger" onclick={() => remove(clip.id, clip.title)}>Delete</button>
              </div>
            </details>
          </div>
        {/if}
      </div>
    </div>
  {/each}
</div>

<style>
  .clip {
    display: flex;
    gap: 0.8rem;
    padding: 0.6rem;
    border-radius: 10px;
    border: 1px solid var(--line);
    background: var(--panel-2);
    transition:
      border-color 0.2s,
      box-shadow 0.25s,
      transform 0.2s var(--ease);
  }
  .clip:hover {
    border-color: color-mix(in srgb, var(--line) 50%, var(--muted));
    transform: translateY(-1px);
    box-shadow: 0 10px 24px -14px rgb(0 0 0 / 0.8);
  }
  .clip.chosen {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent), 0 10px 30px -14px color-mix(in srgb, var(--accent) 70%, transparent);
  }
  .clip img,
  .placeholder {
    width: 8rem;
    aspect-ratio: 16 / 9;
    object-fit: cover;
    border-radius: 6px;
    background: #000;
    flex: none;
  }
  .pick {
    flex: none;
    align-self: center;
    width: 2rem;
    height: 2rem;
    padding: 0;
    justify-content: center;
    border-radius: 50%;
  }
  .pick.on {
    background: var(--accent);
    border-color: var(--accent);
  }
  .join {
    padding: 0.6rem;
    border-radius: 10px;
    border: 1px solid var(--accent);
  }
  .grow {
    flex: 1;
    min-width: 8rem;
  }
  button.active {
    border-color: var(--accent);
  }
  .dragging {
    outline: 2px dashed var(--accent);
    outline-offset: -6px;
  }
  .dropzone {
    flex-direction: column;
    padding: 2.5rem 1rem;
    border: 2px dashed var(--line);
    background: none;
    white-space: normal;
    text-align: center;
  }
  .menu {
    position: relative;
  }
  .menu summary {
    list-style: none;
  }
  .menu summary::-webkit-details-marker {
    display: none;
  }
  .menu-items {
    position: absolute;
    right: 0;
    top: calc(100% + 0.3rem);
    z-index: 5;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 0.3rem;
    padding: 0.4rem;
    min-width: 10rem;
  }
  .info {
    flex: 1;
    gap: 0.4rem;
    min-width: 0;
  }
</style>
