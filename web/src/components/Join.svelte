<script lang="ts">
  import { net } from '../lib/net.svelte'
  import { unlockAudio } from '../lib/audio'

  import { onMount } from 'svelte'

  let name = $state(net.name)
  let input: HTMLInputElement
  onMount(() => input.focus())

  function join(event: Event) {
    event.preventDefault()
    if (!name.trim()) return
    unlockAudio()
    net.join(name)
  }
</script>

<div class="join">
  <form class="panel stack" onsubmit={join}>
    <h1>OpenDub<span>Online</span></h1>
    <p class="muted">Voice the characters in a clip with your friends, then watch it back together.</p>
    {#if !window.isSecureContext}
      <p class="badge bad">This page is not on HTTPS, so your browser will not let you record.</p>
    {/if}
    <input placeholder="Your name" maxlength="24" bind:value={name} bind:this={input} />
    <button class="primary big" disabled={!name.trim()}>Join</button>
    <p class="muted small">🎧 Wear headphones, so your microphone only hears you.</p>
  </form>
</div>

<style>
  .join {
    min-height: 100vh;
    display: grid;
    place-items: center;
    padding: 1rem;
  }
  form {
    width: min(24rem, 100%);
    text-align: center;
  }
  h1 span {
    color: var(--accent);
  }
</style>
