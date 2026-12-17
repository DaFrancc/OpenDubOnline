<script lang="ts">
  // Picks a character's picture from the current video frame: a square to
  // move (drag it), resize (drag its corner, the slider or the mouse wheel)
  // or place (click elsewhere on the frame).
  import { onMount } from 'svelte'

  let {
    video,
    name,
    color,
    done,
    close,
  }: { video: HTMLVideoElement; name: string; color: string; done: (picture: Blob) => void; close: () => void } = $props()

  const OUT = 320
  const frame = document.createElement('canvas')
  let shown = $state<HTMLCanvasElement>()
  let preview = $state<HTMLCanvasElement>()
  let shownWidth = $state(1)
  // The frame's size, once: the picture is taken from a still copy.
  // svelte-ignore state_referenced_locally
  const W = video.videoWidth || 1
  // svelte-ignore state_referenced_locally
  const H = video.videoHeight || 1
  const MIN = Math.max(16, Math.min(W, H) / 20)
  // The square, in video pixels.
  let side = $state(Math.min(W, H) / 2)
  let left = $state((W - Math.min(W, H) / 2) / 2)
  let top = $state((H - Math.min(W, H) / 2) / 2)
  const scale = $derived(shownWidth / W)

  onMount(() => {
    frame.width = W
    frame.height = H
    frame.getContext('2d')!.drawImage(video, 0, 0, W, H)
    if (shown) {
      shown.width = W
      shown.height = H
      shown.getContext('2d')!.drawImage(frame, 0, 0)
    }
  })

  function clamp() {
    side = Math.max(MIN, Math.min(side, W, H))
    left = Math.max(0, Math.min(left, W - side))
    top = Math.max(0, Math.min(top, H - side))
  }

  /** Resizes about the square's centre. */
  function resize(to: number) {
    const cx = left + side / 2
    const cy = top + side / 2
    side = to
    left = cx - to / 2
    top = cy - to / 2
    clamp()
  }

  // The live preview, round as in the game.
  $effect(() => {
    void [side, left, top]
    if (!preview) return
    const g = preview.getContext('2d')!
    g.clearRect(0, 0, preview.width, preview.height)
    g.drawImage(frame, left, top, side, side, 0, 0, preview.width, preview.height)
  })

  let drag: { mode: 'move' | 'size'; x: number; y: number; left: number; top: number; side: number } | null = null

  function grab(e: PointerEvent, mode: 'move' | 'size') {
    e.stopPropagation()
    drag = { mode, x: e.clientX, y: e.clientY, left, top, side }
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
  }

  function move(e: PointerEvent) {
    if (!drag) return
    const dx = (e.clientX - drag.x) / scale
    const dy = (e.clientY - drag.y) / scale
    if (drag.mode === 'move') {
      left = drag.left + dx
      top = drag.top + dy
    } else {
      side = drag.side + Math.max(dx, dy)
      left = drag.left
      top = drag.top
    }
    clamp()
  }

  function place(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    left = (e.clientX - r.left) / scale - side / 2
    top = (e.clientY - r.top) / scale - side / 2
    clamp()
  }

  function wheel(e: WheelEvent) {
    e.preventDefault()
    resize(side * (e.deltaY < 0 ? 0.9 : 1.1))
  }

  async function use() {
    const out = document.createElement('canvas')
    out.width = out.height = Math.round(Math.min(OUT, side))
    out.getContext('2d')!.drawImage(frame, left, top, side, side, 0, 0, out.width, out.height)
    const blob = await new Promise<Blob | null>((r) => out.toBlob(r, 'image/jpeg', 0.88))
    if (blob) done(blob)
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') close()
    if (e.key === 'Enter') use()
    e.stopPropagation()
  }
</script>

<svelte:window onkeydowncapture={key} />

<div class="modal-backdrop">
  <div class="panel modal stack crop">
    <h2>Picture of {name}</h2>
    <p class="muted small">Drag the square onto their face. Drag its corner, scroll or use the slider to zoom in.</p>
    <div class="layout">
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="frame" bind:clientWidth={shownWidth} onclick={place} onwheel={wheel}>
        <canvas bind:this={shown}></canvas>
        <div
          class="square"
          style:left="{left * scale}px"
          style:top="{top * scale}px"
          style:width="{side * scale}px"
          style:height="{side * scale}px"
          onpointerdown={(e) => grab(e, 'move')}
          onpointermove={move}
          onpointerup={() => (drag = null)}
          onclick={(e) => e.stopPropagation()}
        >
          <span
            class="handle"
            title="Drag to resize"
            onpointerdown={(e) => grab(e, 'size')}
            onpointermove={move}
            onpointerup={() => (drag = null)}
          ></span>
        </div>
      </div>
      <div class="stack side">
        <canvas class="preview" width="160" height="160" bind:this={preview} style:box-shadow="0 0 0 3px {color}"></canvas>
        <label class="stack small">
          Zoom
          <input
            type="range"
            min="0"
            max="1"
            step="0.01"
            value={1 - (side - MIN) / (Math.min(W, H) - MIN)}
            oninput={(e) => resize(MIN + (1 - Number((e.currentTarget as HTMLInputElement).value)) * (Math.min(W, H) - MIN))}
          />
        </label>
      </div>
    </div>
    <div class="row">
      <button class="primary" onclick={use}>Use this picture</button>
      <button onclick={close}>Cancel</button>
    </div>
  </div>
</div>

<style>
  .crop {
    width: min(56rem, 96vw);
    max-width: none;
  }
  .layout {
    display: flex;
    gap: 1rem;
    align-items: flex-start;
  }
  .frame {
    position: relative;
    flex: 1;
    min-width: 0;
    overflow: hidden;
    border-radius: 8px;
    cursor: crosshair;
    user-select: none;
  }
  .frame canvas {
    display: block;
    width: 100%;
    height: auto;
  }
  .square {
    position: absolute;
    border: 2px solid #fff;
    box-shadow: 0 0 0 9999px rgb(0 0 0 / 0.55);
    cursor: move;
    touch-action: none;
  }
  .handle {
    position: absolute;
    right: -7px;
    bottom: -7px;
    width: 14px;
    height: 14px;
    background: #fff;
    border-radius: 3px;
    cursor: nwse-resize;
  }
  .side {
    width: 10rem;
    flex: none;
    align-items: center;
  }
  .preview {
    width: 8rem;
    height: 8rem;
    border-radius: 50%;
  }
  .side label {
    width: 100%;
  }
  @media (max-width: 700px) {
    .layout {
      flex-direction: column;
    }
  }
</style>
