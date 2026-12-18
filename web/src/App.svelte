<script lang="ts">
  /**
   * The whole web app: shows the page for where the game is. Before joining,
   * Join; then the lobby, recording or watching, following the host's phase
   * (net.state.phase). The host can also open the clip editor or the sound
   * delay check from the lobby. Also shows connection trouble and errors.
   */
  import { onMount } from 'svelte'
  import { net, me } from './lib/net.svelte'
  import { audio, unlockAudio, savedLatency } from './lib/audio'
  import Join from './pages/Join.svelte'
  import Lobby from './pages/lobby/Lobby.svelte'
  import Record from './pages/record/Record.svelte'
  import Watch from './pages/watch/Watch.svelte'
  import Editor from './pages/editor/Editor.svelte'
  import Calibrate from './pages/Calibrate.svelte'
  import Logo from './components/Logo.svelte'
  import { fly, slide } from 'svelte/transition'
  import { ms, rise } from './lib/motion'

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
  /** Which screen is showing, so moving between them can be animated. */
  const screen = $derived(!net.state || !me() ? 'connecting' : editing && net.host ? `edit:${editing}` : phase)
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
      <span class="logo row"><Logo /><span>OpenDub<b>Online</b></span></span>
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
    <div class="notice" transition:slide={{ duration: ms(200) }}>🔈 Click anywhere to turn on sound.</div>
  {/if}
  {#if net.state?.notice}
    <div class="notice bad" transition:slide={{ duration: ms(200) }}>{net.state.notice}</div>
  {/if}

  <main class:wide={editing && net.host}>
    {#key screen}
    <div in:fly={rise(14, 320)}>
    {#if !net.state || !player}
      <p class="muted connecting"><span class="spinner"></span> Connecting to the host…</p>
    {:else if editing && net.host}
      <Editor clipId={editing} close={() => (editing = null)} />
    {:else if phase === 'lobby'}
      <Lobby edit={(id) => (editing = id)} calibrate={() => (calibrating = true)} />
    {:else if phase === 'recording'}
      <Record calibrate={() => (calibrating = true)} />
    {:else if phase === 'mixing'}
      <div class="panel center mixing">
        <div class="bars" aria-hidden="true">
          {#each Array.from({ length: 9 }, (_, i) => i) as i (i)}<span style:animation-delay="{i * 0.09}s"></span>{/each}
        </div>
        <h2>Putting the dub together…</h2>
        <p class="muted">Mixing everyone's voices into the clip. It only takes a moment.</p>
      </div>
    {:else if phase === 'watching'}
      <Watch />
    {/if}
    </div>
    {/key}
  </main>

  {#if calibrating}
    <Calibrate close={() => (calibrating = false)} />
  {/if}
{/if}

{#if net.error}
  <div class="toast" transition:fly={{ y: 24, duration: ms(260) }}>{net.error}</div>
{/if}

<style>
  header {
    padding: 0.6rem 1.2rem;
    border-bottom: 1px solid color-mix(in srgb, var(--line) 70%, transparent);
    background: color-mix(in srgb, var(--panel) 70%, transparent);
  }
  .logo {
    gap: 0.5rem;
    font-weight: 800;
    font-size: 1.1rem;
    letter-spacing: -0.02em;
  }
  .connecting {
    text-align: center;
    padding: 3rem 0;
  }
  .mixing .bars {
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 5px;
    height: 3.5rem;
    margin-bottom: 1rem;
  }
  .mixing .bars span {
    width: 6px;
    height: 100%;
    border-radius: 3px;
    background: linear-gradient(var(--accent-2), var(--accent));
    animation: level 0.9s ease-in-out infinite alternate;
    transform-origin: center;
  }
  @keyframes level {
    from {
      transform: scaleY(0.2);
    }
    to {
      transform: scaleY(1);
    }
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
    border-radius: 10px;
    z-index: 20;
    max-width: 90vw;
    box-shadow: 0 12px 30px -10px rgb(0 0 0 / 0.7);
  }
</style>
