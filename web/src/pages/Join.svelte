<script lang="ts">
  /**
   * The first page: a player types their name and joins the game.
   */
  import { net } from '../lib/net.svelte'
  import { unlockAudio } from '../lib/audio'

  import { onMount } from 'svelte'
  import Logo from '../components/Logo.svelte'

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
    <div class="mark"><Logo size={3.4} /></div>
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
    padding: 2rem 1.6rem 1.4rem;
    animation: rise-in 0.5s var(--ease);
  }
  .mark {
    display: grid;
    place-items: center;
    filter: drop-shadow(0 10px 24px color-mix(in srgb, var(--accent) 45%, transparent));
    animation: float 4s ease-in-out infinite;
  }
  @keyframes float {
    50% {
      transform: translateY(-4px);
    }
  }
  h1 {
    font-size: 2rem;
    letter-spacing: -0.03em;
    margin-bottom: 0.2em;
  }
  h1 span {
    background: linear-gradient(90deg, var(--accent), var(--accent-2));
    -webkit-background-clip: text;
    background-clip: text;
    color: transparent;
  }
  input {
    text-align: center;
    font-size: 1.05rem;
    padding: 0.6em;
  }
</style>
