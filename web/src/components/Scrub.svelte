<script lang="ts">
  import type { Line } from '../protocol/Line'
  import type { Character } from '../protocol/Character'

  /** The whole clip as a bar: each line in its character's colour, and the
   *  playhead. Drag or click to move it, unless it is read-only. Its size never
   *  depends on the time, so it stays still while playing. */
  let {
    duration,
    now,
    lines,
    characters,
    onseek,
    live = false,
  }: {
    duration: number
    now: number
    lines: Line[]
    characters: Character[]
    onseek?: (t: number) => void
    /** Seek all the way through a drag, not only where it ends. */
    live?: boolean
  } = $props()

  let bar = $state<HTMLDivElement>()
  let dragging = $state<number | null>(null)
  const shown = $derived(dragging ?? now)
  const pct = (t: number) => `${Math.min(100, Math.max(0, (t / Math.max(duration, 0.001)) * 100))}%`
  const color = (id: string) => characters.find((c) => c.id === id)?.color ?? 'var(--accent)'

  function timeAt(e: PointerEvent) {
    const r = bar!.getBoundingClientRect()
    return Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)) * duration
  }
  function down(e: PointerEvent) {
    if (!onseek || e.button !== 0) return
    bar!.setPointerCapture(e.pointerId)
    dragging = timeAt(e)
    if (live) onseek(dragging)
  }
  function move(e: PointerEvent) {
    if (dragging === null) return
    dragging = timeAt(e)
    if (live) onseek?.(dragging)
  }
  function up() {
    if (dragging === null) return
    const t = dragging
    dragging = null
    onseek?.(t)
  }
  function key(e: KeyboardEvent) {
    if (!onseek) return
    const step = e.key === 'ArrowRight' ? 5 : e.key === 'ArrowLeft' ? -5 : 0
    if (step) {
      e.preventDefault()
      onseek(Math.min(duration, Math.max(0, now + step)))
    }
  }
</script>

<div
  class="scrub"
  class:live={!!onseek}
  bind:this={bar}
  role="slider"
  tabindex={onseek ? 0 : -1}
  aria-label="Position in the clip"
  aria-valuemin={0}
  aria-valuemax={duration}
  aria-valuenow={Math.round(shown * 10) / 10}
  aria-readonly={!onseek}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={up}
  onpointercancel={() => (dragging = null)}
  onkeydown={key}
>
  <div class="track">
    <div class="done" style:width={pct(shown)}></div>
    {#each lines as line (line.id)}
      <div
        class="speak"
        class:past={line.end <= shown}
        style:left={pct(line.start)}
        style:width="calc({pct(line.end)} - {pct(line.start)})"
        style:--color={color(line.character)}
      ></div>
    {/each}
  </div>
  <div class="head" style:left={pct(shown)}></div>
</div>

<style>
  .scrub {
    position: relative;
    flex: 1 1 0;
    min-width: 0;
    height: 24px;
    display: flex;
    align-items: center;
    touch-action: none;
  }
  .scrub.live {
    cursor: pointer;
  }
  .track {
    position: relative;
    width: 100%;
    height: 10px;
    border-radius: 5px;
    background: rgb(255 255 255 / 0.12);
    overflow: hidden;
  }
  .done {
    position: absolute;
    inset: 0 auto 0 0;
    background: rgb(255 255 255 / 0.14);
  }
  .speak {
    position: absolute;
    top: 0;
    bottom: 0;
    min-width: 2px;
    border-radius: 3px;
    background: color-mix(in srgb, var(--color) 45%, transparent);
  }
  .speak.past {
    background: var(--color);
  }
  .head {
    position: absolute;
    top: 3px;
    bottom: 3px;
    width: 3px;
    margin-left: -1px;
    border-radius: 2px;
    background: #fff;
    box-shadow: 0 0 6px rgb(0 0 0 / 0.6);
    pointer-events: none;
  }
  .scrub:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
    border-radius: 6px;
  }
</style>
