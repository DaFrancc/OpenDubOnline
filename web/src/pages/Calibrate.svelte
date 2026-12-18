<script lang="ts">
  /**
   * Measures this device's sound delay: plays beeps through the speakers and
   * hears them with the microphone. The delay is kept in this browser and used
   * to line up takes with the clip.
   */
  import { net } from '../lib/net.svelte'
  import { audio, unlockAudio, Recorder, OutputMeter, answerDelays, median, saveLatency, savedLatency } from '../lib/audio'

  let { close }: { close: () => void } = $props()

  const BEEPS = 8
  const GAP = 0.65
  let stage = $state<'intro' | 'running' | 'done' | 'failed'>('intro')
  let beat = $state(-1)
  let result = $state<number | null>(null)
  let message = $state('')

  async function run() {
    try {
      await unlockAudio()
      const recorder = await Recorder.shared()
      const meter = new OutputMeter()
      const ctx = audio()
      stage = 'running'
      recorder.start()
      const t0 = ctx.currentTime + 1.2
      const beeps = Array.from({ length: BEEPS }, (_, i) => t0 + i * GAP)
      for (const t of beeps) {
        const osc = ctx.createOscillator()
        const gain = ctx.createGain()
        osc.frequency.value = 1000
        gain.gain.setValueAtTime(0, t)
        gain.gain.linearRampToValueAtTime(0.6, t + 0.004)
        gain.gain.setValueAtTime(0.6, t + 0.04)
        gain.gain.linearRampToValueAtTime(0, t + 0.06)
        osc.connect(gain).connect(ctx.destination)
        osc.start(t)
        osc.stop(t + 0.07)
      }
      // Show the beat as it is heard.
      const show = () => {
        const i = Math.floor((ctx.currentTime - t0) / GAP + 0.2)
        beat = Math.min(i, BEEPS - 1)
        meter.sample()
        if (stage === 'running') requestAnimationFrame(show)
      }
      requestAnimationFrame(show)
      const end = beeps[BEEPS - 1] + 0.8
      await new Promise((r) => setTimeout(r, (end - ctx.currentTime) * 1000))
      const recording = await recorder.stop()
      const delays = answerDelays(recording, beeps)
      if (delays.length < 5) {
        stage = 'failed'
        message = `We only heard you on ${delays.length} of ${BEEPS} beeps. Say "ta" a bit louder, right on each beep.`
        return
      }
      const m = median(delays)
      const spread = median(delays.map((d) => Math.abs(d - m)))
      if (spread > 0.045) {
        stage = 'failed'
        message = 'Your timing was a bit uneven. Try to land each "ta" exactly on the beep.'
        return
      }
      result = Math.max(0, m)
      saveLatency(result, meter.average)
      net.send({ type: 'set_latency', ms: Math.round(result * 1000) })
      stage = 'done'
    } catch (error) {
      stage = 'failed'
      message = `The microphone did not start: ${(error as Error).message}`
    }
  }
</script>

<div class="modal-backdrop">
  <div class="panel modal stack">
    <h2>Sound check</h2>
    {#if stage === 'intro'}
      <p>A quick test so your voice lines up with the video. It takes ten seconds.</p>
      <ol>
        <li>Put on your headphones.</li>
        <li>You'll hear {BEEPS} beeps. Say <b>"ta"</b> right on each one, like clapping along.</li>
      </ol>
      {#if savedLatency() !== null}
        <p class="muted small">You've done this before on this device; doing it again is fine.</p>
      {/if}
      <div class="row">
        <button class="primary" onclick={run}>Start</button>
        <button onclick={close}>Cancel</button>
      </div>
    {:else if stage === 'running'}
      <p>Say <b>"ta"</b> on each beep…</p>
      <div class="beats">
        {#each Array(BEEPS) as _, i (i)}
          <span class:on={i === beat} class:past={i < beat}></span>
        {/each}
      </div>
    {:else if stage === 'done'}
      <p><b>All set!</b> Your voice will line up with the video.</p>
      <p class="muted small">Do it again if you change headphones or microphone. (Your delay: {Math.round((result ?? 0) * 1000)} ms.)</p>
      <div class="row"><button class="primary" onclick={close}>Done</button></div>
    {:else}
      <p>{message}</p>
      <div class="row">
        <button class="primary" onclick={run}>Try again</button>
        <button onclick={close}>Close</button>
      </div>
    {/if}
  </div>
</div>

<style>
  .beats {
    display: flex;
    gap: 0.6rem;
    justify-content: center;
    padding: 1rem 0;
  }
  .beats span {
    width: 1.4rem;
    height: 1.4rem;
    border-radius: 50%;
    background: var(--panel-2);
    border: 1px solid var(--line);
    transition: transform 0.05s;
  }
  .beats span.past {
    background: color-mix(in srgb, var(--accent) 40%, var(--panel-2));
  }
  .beats span.on {
    background: var(--accent);
    transform: scale(1.3);
  }
</style>
