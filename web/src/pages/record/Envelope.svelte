<script lang="ts">
  /**
   * How loud a take is over time, drawn over the original line's loudness, so a player sees how their timing matched.
   */
  import type { Comparison } from '../../protocol/Comparison'

  let { comparison, color = 'var(--accent)' }: { comparison: Comparison; color?: string } = $props()
  let canvas: HTMLCanvasElement

  $effect(() => {
    const c = comparison
    const ctx = canvas.getContext('2d')!
    const scale = window.devicePixelRatio || 1
    const width = canvas.clientWidth
    const height = canvas.clientHeight
    canvas.width = width * scale
    canvas.height = height * scale
    ctx.scale(scale, scale)
    ctx.clearRect(0, 0, width, height)
    const n = Math.max(c.reference.length, c.take.length)
    if (n === 0) return
    const x = (i: number) => (i / (n - 1)) * width
    const y = (v: number) => height - v * (height - 2) - 1
    // The original, filled.
    ctx.beginPath()
    ctx.moveTo(0, height)
    c.reference.forEach((v, i) => ctx.lineTo(x(i), y(v)))
    ctx.lineTo(x(c.reference.length - 1), height)
    ctx.closePath()
    ctx.fillStyle = 'rgba(164, 158, 179, 0.35)'
    ctx.fill()
    // The take, as a line.
    ctx.beginPath()
    c.take.forEach((v, i) => (i ? ctx.lineTo(x(i), y(v)) : ctx.moveTo(x(i), y(v))))
    ctx.strokeStyle = getComputedStyle(canvas).getPropertyValue('--take-color') || '#ff5f7e'
    ctx.lineWidth = 1.5
    ctx.stroke()
  })
</script>

<canvas bind:this={canvas} style:--take-color={color} title="Grey: the original line. Coloured: your take."></canvas>

<style>
  canvas {
    width: 100%;
    height: 44px;
    display: block;
    background: var(--bg);
    border-radius: 6px;
  }
</style>
