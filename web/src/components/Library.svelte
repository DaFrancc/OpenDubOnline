<script lang="ts">
  import { net, clipFile } from '../lib/net.svelte'
  import { clock } from '../lib/format'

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

<div class="panel stack">
  <div class="row spread">
    <h2>Clips</h2>
    <div class="row">
      <button class="primary" onclick={() => videoInput.click()}>Import video</button>
      <button onclick={() => packageInput.click()}>Open .odub</button>
      {#if net.state!.clips.length > 1}
        <button class:active={joining} onclick={() => ((joining = !joining), (picked = []))}>Join clips</button>
      {/if}
    </div>
  </div>
  {#if joining}
    <div class="panel-2 stack join">
      <p class="small">Pick the clips in the order they should play. Their lines, cuts and characters come along; characters with the same name become one.</p>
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
    <p class="muted">Import a video to start. Any format ffmpeg reads works; it is converted for every browser.</p>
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
        <div class="row">
          {#if !clip.has_audio && clip.status.state === 'ready'}<span class="badge warn">no sound</span>{/if}
          {#if clip.separated}<span class="badge good">voices separated</span>{/if}
          <span class="badge">{clip.characters} characters</span>
          <span class="badge">{clip.lines} lines</span>
        </div>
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
              <span class="badge good">chosen</span>
            {:else}
              <button class="small primary" onclick={() => net.send({ type: 'select_clip', clip: clip.id })}>Choose</button>
            {/if}
            <button class="small" onclick={() => edit(clip.id)}>Edit</button>
            {#if clip.has_audio && !clip.separated}
              <button class="small" onclick={() => net.send({ type: 'separate', clip: clip.id })} title="Split the voices from the music and effects">
                Separate voices
              </button>
            {/if}
            <a class="button small" href="/api/clips/{clip.id}/package" download>Save .odub</a>
            <button class="small danger" onclick={() => remove(clip.id, clip.title)}>Delete</button>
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
  }
  .clip.chosen {
    border-color: var(--accent);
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
  .info {
    flex: 1;
    gap: 0.4rem;
    min-width: 0;
  }
</style>
