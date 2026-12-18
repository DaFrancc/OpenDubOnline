<script lang="ts">
  import type { Snippet } from 'svelte'
  import type { Character } from '../protocol/Character'
  import CharacterAvatar from './CharacterAvatar.svelte'

  /** A subtitle over the video: who is talking and what they say. */
  let {
    character,
    text,
    clipId,
    children,
  }: { character?: Character; text: string; clipId: string; children?: Snippet } = $props()
</script>

<div class="caption" style:--color={character?.color}>
  <div class="words">
    {#if character}<CharacterAvatar {character} {clipId} size={1.5} />{/if}
    <span><b>{character?.name ?? 'Someone'}:</b> {text}</span>
  </div>
  {@render children?.()}
</div>

<style>
  .caption {
    background: rgb(10 8 14 / 0.8);
    border-left: 4px solid var(--color, var(--accent));
    padding: 0.6rem 0.8rem;
    border-radius: 6px;
    font-size: 1.15rem;
    color: #fff;
    pointer-events: none;
  }
  .words {
    display: flex;
    align-items: center;
    gap: 0.55rem;
  }
  b {
    color: var(--color, var(--accent));
  }
</style>
