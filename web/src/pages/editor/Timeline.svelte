<script lang="ts">
  // The editor's timeline: the voices' waveform, lines as bars you can drag
  // (the middle moves a line, the ends resize it), cuts, the in-out range
  // and the playhead. Ctrl + wheel or the buttons zoom; it scrolls sideways.
  // With `lanes`, each character has a row of its own, and dragging a line
  // up or down gives it to another character.
  import { onMount } from 'svelte'
  import type { Manifest } from '../../protocol/Manifest'
  import type { Line } from '../../protocol/Line'
  import { clock } from '../../lib/format'

  let {
    manifest = $bindable(),
    duration,
    now,
    playing,
    waveform,
    selected = $bindable(),
    range,
    seek,
    lanes = false,
  }: {
    manifest: Manifest
    duration: number
    now: number
    playing: boolean
    waveform: number[]
    selected: string | null
    range: { start: number | null; end: number | null }
    seek: (t: number) => void
    lanes?: boolean
  } = $props()

  // Heights, in pixels.
  const HEADER = 19
  const WAVE = 56
  const LANE = 40
  const height = $derived(lanes ? HEADER + WAVE + LANE * Math.max(1, manifest.characters.length) + 6 : 104)
  const laneOf = (line: Line) => Math.max(0, manifest.characters.findIndex((c) => c.id === line.character))
  const barTop = (line: Line) => (lanes ? HEADER + WAVE + laneOf(line) * LANE + 3 : 42)
  const barHeight = $derived(lanes ? LANE - 6 : 38)

  const WAVE_RATE = 100
  let scroller = $state<HTMLDivElement>()
  let inner = $state<HTMLDivElement>()
  let canvas = $state<HTMLCanvasElement>()
  let viewWidth = $state(800)
  let scrollLeft = $state(0)
  /** Pixels per second; 0 fits the whole clip. */
  let zoom = $state(0)

  const fit = $derived(viewWidth / Math.max(duration, 0.1))
  const pps = $derived(Math.max(fit, zoom))
  const width = $derived(duration * pps)
  const x = (t: number) => t * pps
  const round = (t: number) => Math.round(t * 100) / 100

  /** Shows the whole clip. */
  export function zoomFit() {
    zoom = 0
  }

  export function zoomBy(factor: number, at = now) {
    const before = x(at) - scrollLeft
    zoom = Math.min(400, Math.max(fit, pps * factor))
    if (zoom <= fit * 1.01) zoom = 0
    queueMicrotask(() => {
      if (scroller) scroller.scrollLeft = x(at) - before
    })
  }

  // Keep the playhead in view while playing.
  $effect(() => {
    if (!scroller || !playing) return
    const px = x(now)
    if (px < scrollLeft || px > scrollLeft + viewWidth - 40) scroller.scrollLeft = px - viewWidth * 0.2
  })

  // Draw the visible part of the waveform.
  $effect(() => {
    if (!canvas) return
    const dpr = devicePixelRatio || 1
    void height
    const h = canvas.clientHeight
    canvas.width = viewWidth * dpr
    canvas.height = h * dpr
    const g = canvas.getContext('2d')!
    g.scale(dpr, dpr)
    g.clearRect(0, 0, viewWidth, h)
    if (!waveform.length) return
    g.fillStyle = 'rgba(236, 233, 243, 0.28)'
    const mid = h / 2
    for (let px = 0; px < viewWidth; px++) {
      const a = Math.floor(((scrollLeft + px) / pps) * WAVE_RATE)
      const b = Math.max(a + 1, Math.floor(((scrollLeft + px + 1) / pps) * WAVE_RATE))
      let v = 0
      for (let i = a; i < b && i < waveform.length; i++) v = Math.max(v, waveform[i])
      const amp = v * v * (h / 2 - 2)
      if (amp > 0.5) g.fillRect(px, mid - amp, 1, amp * 2)
    }
  })

  onMount(() => {
    const observer = new ResizeObserver(() => {
      if (scroller) viewWidth = scroller.clientWidth
    })
    observer.observe(scroller!)
    return () => observer.disconnect()
  })

  function wheel(e: WheelEvent) {
    if (!(e.ctrlKey || e.metaKey)) return
    e.preventDefault()
    const r = scroller!.getBoundingClientRect()
    zoomBy(e.deltaY < 0 ? 1.25 : 0.8, (e.clientX - r.left + scrollLeft) / pps)
  }

  // Dragging a line: move it, or one of its ends.
  let drag: { line: Line; mode: 'move' | 'start' | 'end'; from: number; start: number; end: number } | null = null

  function grab(e: PointerEvent, line: Line) {
    e.stopPropagation()
    selected = line.id
    const bar = e.currentTarget as HTMLElement
    const r = bar.getBoundingClientRect()
    const edge = Math.min(8, r.width / 3)
    const mode = e.clientX - r.left < edge ? 'start' : r.right - e.clientX < edge ? 'end' : 'move'
    drag = { line, mode, from: e.clientX, start: line.start, end: line.end }
    bar.setPointerCapture(e.pointerId)
  }

  function move(e: PointerEvent) {
    if (!drag) return
    const dt = (e.clientX - drag.from) / pps
    const { line, mode, start, end } = drag
    if (mode === 'move') {
      const shift = Math.min(Math.max(dt, -start), duration - end)
      line.start = round(start + shift)
      line.end = round(end + shift)
      if (lanes && inner) {
        const lane = Math.floor((e.clientY - inner.getBoundingClientRect().top - HEADER - WAVE) / LANE)
        const character = manifest.characters[lane]
        if (character) line.character = character.id
      }
    } else if (mode === 'start') {
      line.start = round(Math.min(Math.max(0, start + dt), end - 0.1))
    } else {
      line.end = round(Math.max(Math.min(duration, end + dt), start + 0.1))
    }
  }

  function release(e: PointerEvent) {
    if (!drag) return
    // A click without a drag moves the playhead to the line.
    if (Math.abs(e.clientX - drag.from) < 3) seek(drag.line.start)
    drag = null
  }

  // Scrubbing: press anywhere off a line and drag to move the playhead. Near
  // the edges the view scrolls along.
  let scrubbing = $state(false)
  function timeAt(clientX: number) {
    const r = scroller!.getBoundingClientRect()
    return Math.min(duration, Math.max(0, (clientX - r.left + scroller!.scrollLeft) / pps))
  }
  function scrubStart(e: PointerEvent) {
    if (e.button !== 0) return
    const r = scroller!.getBoundingClientRect()
    // Leave the scroll bar to the browser.
    if (e.clientY - r.top > scroller!.clientHeight) return
    e.preventDefault()
    scrubbing = true
    scroller!.setPointerCapture(e.pointerId)
    seek(timeAt(e.clientX))
  }
  function scrubMove(e: PointerEvent) {
    if (!scrubbing) return
    const r = scroller!.getBoundingClientRect()
    const edge = 30
    if (e.clientX < r.left + edge) scroller!.scrollLeft -= Math.min(40, r.left + edge - e.clientX)
    else if (e.clientX > r.right - edge) scroller!.scrollLeft += Math.min(40, e.clientX - (r.right - edge))
    seek(timeAt(e.clientX))
  }
  function scrubEnd() {
    scrubbing = false
  }

  // Second marks that suit the zoom.
  const tickStep = $derived([0.5, 1, 2, 5, 10, 15, 30, 60, 120].find((s) => s * pps >= 70) ?? 300)
  const ticks = $derived.by(() => {
    const out: number[] = []
    const first = Math.floor(scrollLeft / pps / tickStep) * tickStep
    for (let t = first; t <= (scrollLeft + viewWidth) / pps && t <= duration; t += tickStep) out.push(t)
    return out
  })
</script>

<div class="wrap">
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scroller" bind:this={scroller} onscroll={() => (scrollLeft = scroller!.scrollLeft)} onwheel={wheel}
    class:scrubbing
    onpointerdown={scrubStart}
    onpointermove={scrubMove}
    onpointerup={scrubEnd}
    onpointercancel={scrubEnd}
  >
    <div class="inner" bind:this={inner} style:width="{width}px" style:height="{height}px">
      {#if lanes}
        {#each manifest.characters as ch, i (ch.id)}
          <div class="lane" class:odd={i % 2 === 1} style:top="{HEADER + WAVE + i * LANE}px" style:height="{LANE}px"></div>
        {/each}
      {/if}
      <canvas
        bind:this={canvas}
        style:left="{scrollLeft}px"
        style:width="{viewWidth}px"
        style:top="{HEADER}px"
        style:height="{(lanes ? WAVE : height - HEADER) - 1}px"
      ></canvas>
      {#each ticks as t (t)}
        <div class="tick" style:left="{x(t)}px"><span>{clock(t, tickStep < 1 ? 1 : 0)}</span></div>
      {/each}
      {#if range.start !== null && range.end !== null && range.end > range.start}
        <div class="range" style:left="{x(range.start)}px" style:width="{x(range.end - range.start)}px"></div>
      {/if}
      {#if range.start !== null}<div class="mark in" style:left="{x(range.start)}px" title="In"></div>{/if}
      {#if range.end !== null}<div class="mark out" style:left="{x(range.end)}px" title="Out"></div>{/if}
      {#each manifest.cuts as cut (cut)}
        <div class="cut" style:left="{x(cut)}px"></div>
      {/each}
      {#each manifest.lines as line (line.id)}
        {@const ch = manifest.characters.find((c) => c.id === line.character)}
        <div
          class="bar"
          class:selected={selected === line.id}
          style:left="{x(line.start)}px"
          style:top="{barTop(line)}px"
          style:height="{barHeight}px"
          style:width="{Math.max(4, x(line.end - line.start))}px"
          style:--color={ch?.color ?? '#888'}
          title="{ch?.name ?? ''}: {line.text}"
          onpointerdown={(e) => grab(e, line)}
          onpointermove={move}
          onpointerup={release}
          onclick={(e) => e.stopPropagation()}
        >
          <span>{line.text}</span>
        </div>
      {/each}
      {#if lanes}
        {#each manifest.characters as ch, i (ch.id)}
          <span class="label" style:left="{scrollLeft + 4}px" style:top="{HEADER + WAVE + i * LANE + 2}px" style:--color={ch.color}>{ch.name}</span>
        {/each}
      {/if}
      <div class="playhead" style:left="{x(now)}px"><span></span></div>
    </div>
  </div>
</div>

<style>
  .wrap {
    position: relative;
  }
  .scroller {
    overflow-x: auto;
    overflow-y: hidden;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 8px;
    cursor: text;
    touch-action: pan-y;
    user-select: none;
  }
  .scroller.scrubbing {
    cursor: ew-resize;
  }
  .inner {
    position: relative;
    min-width: 100%;
  }
  canvas {
    position: absolute;
    pointer-events: none;
  }
  .lane {
    position: absolute;
    left: 0;
    right: 0;
    border-top: 1px solid rgba(255, 255, 255, 0.06);
    pointer-events: none;
  }
  .lane.odd {
    background: rgba(255, 255, 255, 0.025);
  }
  .label {
    position: absolute;
    z-index: 3;
    font-size: 0.7rem;
    font-weight: 600;
    padding: 0 0.4rem;
    border-radius: 4px;
    background: rgb(21 19 27 / 0.75);
    color: var(--color);
    pointer-events: none;
  }
  .tick {
    position: absolute;
    top: 0;
    bottom: 0;
    border-left: 1px solid rgba(255, 255, 255, 0.08);
    pointer-events: none;
  }
  .tick span {
    position: absolute;
    top: 0.1rem;
    left: 0.25rem;
    font-size: 0.7rem;
    color: var(--muted);
  }
  .bar {
    position: absolute;
    border-radius: 4px;
    background: color-mix(in srgb, var(--color) 55%, transparent);
    border: 1px solid var(--color);
    cursor: grab;
    overflow: hidden;
    touch-action: none;
  }
  .bar::before,
  .bar::after {
    content: '';
    position: absolute;
    top: 0;
    bottom: 0;
    width: 6px;
    cursor: ew-resize;
  }
  .bar::before {
    left: 0;
  }
  .bar::after {
    right: 0;
  }
  .bar span {
    display: block;
    padding: 0.15rem 0.4rem;
    font-size: 0.72rem;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    pointer-events: none;
  }
  .bar.selected {
    outline: 2px solid #fff;
    z-index: 1;
  }
  .cut {
    position: absolute;
    top: 19px;
    bottom: 0;
    width: 2px;
    background: var(--accent-2);
    pointer-events: none;
  }
  .range {
    position: absolute;
    top: 0;
    bottom: 0;
    background: rgba(79, 209, 139, 0.12);
    pointer-events: none;
  }
  .mark {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    background: var(--good);
    pointer-events: none;
  }
  .playhead {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    background: #fff;
    pointer-events: none;
    z-index: 2;
  }
  /* A grip at the top of the playhead, as in other editors. */
  .playhead span {
    position: absolute;
    top: 0;
    left: -5px;
    width: 12px;
    height: 12px;
    background: #fff;
    clip-path: polygon(0 0, 100% 0, 100% 55%, 50% 100%, 0 55%);
  }
</style>
