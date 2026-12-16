<script lang="ts">
  import { onMount } from 'svelte'

  // Connection to the host program. The page is served by the host program,
  // so the WebSocket goes back to the same address it came from.
  let connection = $state<'connecting' | 'connected' | 'closed'>('connecting')
  let hostVersion = $state('')

  onMount(() => {
    const ws = new WebSocket(`wss://${location.host}/ws`)
    ws.onopen = () => (connection = 'connected')
    ws.onclose = () => (connection = 'closed')
    ws.onmessage = (event) => {
      const message = JSON.parse(event.data)
      if (message.type === 'welcome') hostVersion = message.version
    }
    return () => ws.close()
  })

  // Browsers only allow the microphone on HTTPS pages (or localhost). This
  // checks both that and that the player has a microphone to give.
  let micStatus = $state('')

  async function testMicrophone() {
    if (!window.isSecureContext) {
      micStatus = 'This page is not on HTTPS, so the browser will not allow the microphone.'
      return
    }
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false },
      })
      const label = stream.getAudioTracks()[0]?.label || 'a microphone'
      stream.getTracks().forEach((track) => track.stop())
      micStatus = `Microphone works: ${label}.`
    } catch (error) {
      micStatus = `No microphone: ${(error as Error).message}`
    }
  }
</script>

<h1>OpenDubOnline</h1>

<p>
  Host program:
  {#if connection === 'connected'}
    connected{hostVersion ? ` (version ${hostVersion})` : ''}
  {:else if connection === 'connecting'}
    connecting…
  {:else}
    disconnected
  {/if}
</p>

<button onclick={testMicrophone}>Test microphone</button>
{#if micStatus}<p>{micStatus}</p>{/if}
