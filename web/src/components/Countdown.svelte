<script lang="ts">
  /** A film-leader countdown: the number, and a shaded wedge that sweeps away
   *  over each second. `left` is how much of the second is left, 0 to 1. */
  let { n, left }: { n: number; left: number } = $props()
</script>

<div class="dial" style:--sweep="{left * 360}deg">
  {#key n}<span>{n}</span>{/key}
</div>

<style>
  .dial {
    width: 9rem;
    height: 9rem;
    border-radius: 50%;
    display: grid;
    place-items: center;
    border: 4px solid rgb(255 255 255 / 0.85);
    background:
      linear-gradient(rgb(255 255 255 / 0.5), rgb(255 255 255 / 0.5)) center / 2px 100% no-repeat,
      linear-gradient(rgb(255 255 255 / 0.5), rgb(255 255 255 / 0.5)) center / 100% 2px no-repeat,
      conic-gradient(rgb(255 255 255 / 0.35) var(--sweep), rgb(10 8 14 / 0.35) 0);
    box-shadow: 0 2px 16px rgb(0 0 0 / 0.5);
    color: #fff;
    font-weight: 800;
  }
  .dial {
    grid-template-areas: 'n';
    animation: dial-in 0.3s cubic-bezier(0.3, 1.4, 0.5, 1);
  }
  .dial span {
    grid-area: n;
    font-size: 4.5rem;
    line-height: 1;
    text-shadow: 0 2px 10px rgb(0 0 0 / 0.8);
    animation: tick 0.35s cubic-bezier(0.3, 1.6, 0.5, 1);
  }
  @keyframes tick {
    from {
      transform: scale(1.35);
      opacity: 0.4;
    }
  }
  @keyframes dial-in {
    from {
      transform: scale(0.7);
      opacity: 0;
    }
  }
</style>
