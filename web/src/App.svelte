<script lang="ts">
  import { onMount } from 'svelte'
  import { net, me } from './lib/net.svelte'
  import { audio, unlockAudio, savedLatency } from './lib/audio'
  import Join from './components/Join.svelte'
  import Lobby from './components/Lobby.svelte'
  import Record from './components/Record.svelte'
  import Watch from './components/Watch.svelte'
  import Editor from './components/Editor.svelte'
  import Calibrate from './components/Calibrate.svelte'

  let editing = $state<string | null>(null)
  let calibrating = $state(false)
  let soundLocked = $state(false)

  onMount(() => {
    if (net.name) net.join(net.name)
    // Browsers keep sound off until the person clicks something.
    const check = () => (soundLocked = audio().state !== 'running')
    check()
    const unlock = () => unlockAudio().then(check)
    document.addEventListener('pointerdown', unlock)
    const timer = setInterval(check, 1000)
    return () => {
      document.removeEventListener('pointerdown', unlock)
      clearInterval(timer)
    }
  })

  const phase = $derived(net.state?.phase)
  const player = $derived(me())
  const calibrated = $derived(player?.latency_ms != null || savedLatency() !== null)

  // Tell the host program about a calibration saved on an earlier visit.
  $effect(() => {
    const saved = savedLatency()
    if (net.me && player && player.latency_ms == null && saved !== null) {
      net.send({ type: 'set_latency', ms: Math.round(saved * 1000) })
    }
  })
</script>

{#if net.status === 'idle'}
  <Join />
{:else}
  <header class="row spread">
    <div class="row">
      <span class="logo">OpenDub<b>Online</b></span>
      {#if net.clip}<span class="muted">· {net.clip.title}</span>{/if}
    </div>
    <div class="row">
      {#if net.status !== 'open'}<span class="badge warn">Reconnecting…</span>{/if}
      {#if player}
        <span class="muted">{player.name}{net.host ? ' (host)' : ''}</span>
        <button class="small" class:warn={!calibrated} onclick={() => (calibrating = true)} title="Lines your voice up with the video">
          {calibrated ? '✓ Sound check' : 'Sound check'}
        </button>
      {/if}
    </div>
  </header>

  {#if soundLocked}
    <div class="notice">Click anywhere to turn on sound.</div>
  {/if}
  {#if net.state?.notice}
    <div class="notice bad">{net.state.notice}</div>
  {/if}

  <main class:wide={editing && net.host}>
    {#if !net.state || !player}
      <p class="muted">Connecting to the host…</p>
    {:else if editing && net.host}
      <Editor clipId={editing} close={() => (editing = null)} />
    {:else if phase === 'lobby'}
      <Lobby edit={(id) => (editing = id)} calibrate={() => (calibrating = true)} />
    {:else if phase === 'recording'}
      <Record calibrate={() => (calibrating = true)} />
    {:else if phase === 'mixing'}
      <div class="panel center">
        <h2>Putting the dub together…</h2>
        <p class="muted">Mixing everyone's voices into the clip. It only takes a moment.</p>
      </div>
    {:else if phase === 'watching'}
      <Watch />
    {/if}
  </main>

  {#if calibrating}
    <Calibrate close={() => (calibrating = false)} />
  {/if}
{/if}

{#if net.error}
  <div class="toast">{net.error}</div>
{/if}

<style>
  header {
    padding: 0.7rem 1.2rem;
    border-bottom: 1px solid var(--line);
    background: var(--panel);
  }
  .logo {
    font-weight: 800;
    font-size: 1.1rem;
    letter-spacing: -0.01em;
  }
  .logo b {
    color: var(--accent);
  }
  main {
    max-width: 72rem;
    margin: 0 auto;
    padding: 1.2rem;
  }
  main.wide {
    max-width: 110rem;
  }
  .notice {
    text-align: center;
    padding: 0.5rem;
    background: color-mix(in srgb, var(--accent-2) 18%, var(--bg));
    color: var(--accent-2);
    font-weight: 600;
  }
  .notice.bad {
    background: color-mix(in srgb, var(--bad) 18%, var(--bg));
    color: var(--bad);
  }
  button.warn {
    border-color: var(--accent-2);
    color: var(--accent-2);
  }
  .center {
    text-align: center;
    padding: 3rem 1rem;
  }
  .toast {
    position: fixed;
    bottom: 1.2rem;
    left: 50%;
    transform: translateX(-50%);
    background: var(--bad);
    color: #1b0d12;
    font-weight: 600;
    padding: 0.6rem 1rem;
    border-radius: 8px;
    z-index: 20;
    max-width: 90vw;
  }
</style>
