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
    </div>
  </div>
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
  .info {
    flex: 1;
    gap: 0.4rem;
    min-width: 0;
  }
</style>
