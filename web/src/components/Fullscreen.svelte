<script lang="ts">
  /** Shows `target` (the video with its subtitles) on the whole screen. */
  let { target }: { target?: HTMLElement } = $props()
  let full = $state(false)
  $effect(() => {
    const change = () => (full = !!document.fullscreenElement)
    document.addEventListener('fullscreenchange', change)
    return () => document.removeEventListener('fullscreenchange', change)
  })
  function toggle() {
    if (document.fullscreenElement) document.exitFullscreen()
    else target?.requestFullscreen?.().catch(() => {})
  }
</script>

{#if document.fullscreenEnabled}
  <button class="icon" onclick={toggle} title={full ? 'Leave full screen' : 'Full screen'} aria-label="Full screen">{full ? '⤡' : '⛶'}</button>
{/if}

<style>
  .icon {
    flex: none;
    width: 2.4rem;
    padding-inline: 0;
  }
</style>
