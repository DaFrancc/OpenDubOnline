<script lang="ts">
  /**
   * The clip editor, for the host: the video with its transport, the editing
   * area (toolbar and timeline), and a side panel with the lines and the
   * characters. Everything it edits and does lives in an `EditorSession`;
   * the parts here only show it.
   */
  import { onMount } from 'svelte'
  import { net, clipFile } from '../../lib/net.svelte'
  import Caption from '../../components/Caption.svelte'
  import Fullscreen from '../../components/Fullscreen.svelte'
  import Scrub from '../../components/Scrub.svelte'
  import { EditorSession } from './session.svelte'
  import { onKey } from './keys'
  import EditArea from './EditArea.svelte'
  import ClipTools from './ClipTools.svelte'
  import LinesPanel from './LinesPanel.svelte'
  import CharactersPanel from './CharactersPanel.svelte'
  import PictureCrop from './PictureCrop.svelte'

  let { clipId, close }: { clipId: string; close: () => void } = $props()

  // svelte-ignore state_referenced_locally
  const s = new EditorSession(clipId, close)
  s.attach()
  onMount(() => s.load())

  let stage = $state<HTMLDivElement>()
  let muted = $state(false)
  let level = $state(1)
  const croppingCharacter = $derived(s.manifest?.characters.find((c) => c.id === s.cropping))
</script>

<svelte:window onkeydown={(e) => onKey(e, s)} />

{#if !s.manifest}
  <p class="muted">Loading…</p>
{:else}
  {@const manifest = s.manifest}
  {@const summary = s.summary}
  <div class="stack">
    <div class="row spread">
      <div class="row">
        <button onclick={() => s.leave()}>← Back</button>
        <input class="title" bind:value={manifest.title} maxlength="100" title="Clip title" />
      </div>
      <div class="row">
        {#if summary?.status.state === 'working'}
          <span class="small muted">{summary.status.task}… {Math.round(summary.status.progress * 100)}%</span>
        {:else if s.busy}
          <span class="small muted">{s.busy}…</span>
        {:else if manifest.has_audio && !summary?.separated}
          <button
            onclick={() => net.send({ type: 'separate', clip: clipId })}
            title="Pull the voices away from the music and effects, so players' takes replace only the voices"
          >
            Isolate voices
          </button>
        {:else if summary?.separated}
          <span class="badge good" title="Players' takes replace only the voices; music and effects stay">✓ Voices isolated</span>
        {/if}
        <button title="Undo (Ctrl Z)" disabled={!s.history.canUndo} onclick={() => s.undo()}>↶</button>
        <button title="Redo (Ctrl Y)" disabled={!s.history.canRedo} onclick={() => s.redo()}>↷</button>
        <button class="primary" disabled={!s.dirty} onclick={() => s.save()} title="Ctrl S">{s.dirty ? 'Save' : 'Saved'}</button>
      </div>
    </div>
    {#if s.message}<p class="notice small">{s.message}</p>{/if}

    <div class="editor" class:big={s.big}>
      <section class="stack">
        <div class="video" bind:this={stage}>
          <!-- svelte-ignore a11y_media_has_caption, a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <video
            bind:this={s.video}
            bind:muted
            bind:volume={level}
            src={clipFile(clipId, 'video.mp4')}
            preload="auto"
            ontimeupdate={() => s.timeUpdate()}
            onseeked={() => s.timeUpdate()}
            onplay={() => (s.playing = true)}
            onpause={() => (s.playing = false)}
            onclick={() => s.togglePlay()}
          ></video>
          {#if s.speakingNow.length}
            <div class="captions">
              {#each s.speakingNow as line (line.id)}
                <Caption character={manifest.characters.find((c) => c.id === line.character)} text={line.text} {clipId} />
              {/each}
            </div>
          {/if}
        </div>
        <div class="transport">
          <button class="primary play" onclick={() => s.togglePlay()} title="Play or pause (Space)">{s.playing ? '❚❚ Pause' : '▶ Play'}</button>
          <Scrub duration={s.duration} now={s.now} lines={manifest.lines} characters={manifest.characters} onseek={(t) => s.seek(t)} live />
          <button class="icon" onclick={() => (muted = !muted)} title={muted ? 'Turn the sound on' : 'Mute'} aria-label="Mute">{muted ? '🔇' : '🔊'}</button>
          <input class="level" type="range" min="0" max="1" step="0.05" bind:value={level} aria-label="Volume" />
          <Fullscreen target={stage} />
        </div>

        {#if !s.big}<EditArea {s} />{/if}
        <ClipTools {s} />
      </section>

      <section class="panel side">
        <div class="tabs">
          <button class:on={s.tab === 'lines'} onclick={() => (s.tab = 'lines')}>Lines <span class="count">{manifest.lines.length}</span></button>
          <button class:on={s.tab === 'characters'} onclick={() => (s.tab = 'characters')}>
            Characters <span class="count">{manifest.characters.length}</span>
          </button>
        </div>
        {#if s.tab === 'characters'}<CharactersPanel {s} />{:else}<LinesPanel {s} />{/if}
      </section>
    </div>
    {#if s.big}
      <div class="stack wide"><EditArea {s} /></div>
    {/if}
  </div>
{/if}

{#if s.cropping && croppingCharacter && s.video}
  {@const id = s.cropping}
  <PictureCrop
    video={s.video}
    name={croppingCharacter.name}
    color={croppingCharacter.color}
    done={(picture) => s.savePicture(id, picture)}
    close={() => (s.cropping = null)}
  />
{/if}

<style>
  .editor {
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(22rem, 2fr);
    gap: 1.2rem;
    align-items: start;
  }
  @media (max-width: 900px) {
    .editor {
      grid-template-columns: 1fr;
    }
  }
  /* The big timeline: the video and lines shrink to leave it room. */
  .editor.big .video {
    aspect-ratio: auto;
    height: 40vh;
  }
  .editor.big .side {
    max-height: calc(40vh + 4.5rem);
  }
  .title {
    font-size: 1.1rem;
    font-weight: 700;
    min-width: 16rem;
  }
  .transport .level {
    width: 5rem;
  }
  .transport .icon {
    width: 2.4rem;
    padding-inline: 0;
  }
  .notice {
    margin: 0;
    padding: 0.4rem 0.7rem;
    border-radius: 8px;
    background: var(--panel-2);
    border: 1px solid var(--line);
  }
  .side {
    padding: 0;
    max-height: calc(100vh - 8rem);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .tabs {
    display: flex;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    flex: 1;
    justify-content: center;
    background: none;
    border: none;
    border-bottom: 2px solid transparent;
    border-radius: 0;
    padding: 0.7em;
    color: var(--muted);
  }
  .tabs button.on {
    color: var(--text);
    border-bottom-color: var(--accent);
  }
  .count {
    font-size: 0.75rem;
    background: var(--panel-2);
    border-radius: 999px;
    padding: 0 0.5em;
  }
</style>
