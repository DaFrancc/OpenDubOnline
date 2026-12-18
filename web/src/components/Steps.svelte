<script lang="ts">
  /** Where the game is: pick, record, watch. */
  let { at }: { at: 1 | 2 | 3 } = $props()
  const steps = ['Pick a character', 'Record your lines', 'Watch the dub together']
</script>

<ol class="steps">
  {#each steps as step, i (step)}
    {@const n = i + 1}
    {#if i > 0}<li class="joint" class:done={n <= at} aria-hidden="true"></li>{/if}
    <li class:on={n === at} class:done={n < at}><b>{n < at ? '✓' : n}</b> {step}</li>
  {/each}
</ol>

<style>
  .steps {
    list-style: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem 0.8rem;
    justify-content: center;
    padding: 0;
    margin: 0 0 1.2rem;
    color: var(--muted);
    font-size: 0.92rem;
  }
  li {
    display: flex;
    align-items: center;
    transition: color 0.3s;
  }
  b {
    display: inline-grid;
    place-items: center;
    width: 1.6rem;
    height: 1.6rem;
    margin-right: 0.45rem;
    border-radius: 50%;
    background: var(--panel-2);
    border: 1px solid var(--line);
    font-size: 0.8rem;
    transition:
      background 0.3s,
      box-shadow 0.3s;
  }
  .on {
    color: var(--text);
    font-weight: 600;
  }
  .on b {
    background: linear-gradient(135deg, #ff7a93, var(--accent));
    border-color: transparent;
    color: #1b0d12;
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--accent) 22%, transparent);
  }
  .done b {
    background: color-mix(in srgb, var(--good) 22%, var(--panel-2));
    border-color: color-mix(in srgb, var(--good) 45%, transparent);
    color: var(--good);
  }
  .joint {
    width: 2.2rem;
    height: 2px;
    border-radius: 1px;
    background: var(--line);
  }
  .joint.done {
    background: linear-gradient(90deg, var(--good), var(--accent));
  }
  @media (max-width: 640px) {
    .joint {
      display: none;
    }
  }
</style>
