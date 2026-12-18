<script lang="ts">
  import { scoreLabel } from '../lib/format'

  /** A take's score out of 100, as a number in a ring that fills to it. */
  let { score, size = 2.4 }: { score: number; size?: number } = $props()
  const label = $derived(scoreLabel(score))
</script>

<span
  class="score {label.tone}"
  style:--fill="{score * 3.6}deg"
  style:--size="{size}rem"
  title="{score} out of 100: {label.text}. How closely your timing matches the original line."
  aria-label="Score {score} out of 100"
>
  <span>{score}</span>
</span>

<style>
  .score {
    --c: var(--muted);
    flex: none;
    width: var(--size);
    height: var(--size);
    border-radius: 50%;
    display: inline-grid;
    place-items: center;
    background: conic-gradient(var(--c) var(--fill), var(--line) 0);
  }
  .score.good {
    --c: var(--good);
  }
  .score.warn {
    --c: var(--accent-2);
  }
  .score.bad {
    --c: var(--bad);
  }
  .score span {
    width: calc(var(--size) - 0.5rem);
    height: calc(var(--size) - 0.5rem);
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--panel);
    color: var(--c);
    font-weight: 800;
    font-size: calc(var(--size) * 0.38);
    font-variant-numeric: tabular-nums;
  }
</style>
