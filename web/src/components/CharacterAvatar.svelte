<script lang="ts">
  /**
   * A character's round picture, or a circle in its colour with its initials when it has none.
   */
  import type { Character } from '../protocol/Character'
  import { clipFile } from '../lib/net.svelte'
  import { initials } from '../lib/format'

  let { character, clipId, size = 2.2 }: { character: Character; clipId: string; size?: number } = $props()
</script>

{#if character.still}
  <img
    class="avatar"
    style:width="{size}rem"
    style:height="{size}rem"
    style:box-shadow="0 0 0 2px {character.color}"
    src={clipFile(clipId, `stills/${character.still}`)}
    alt={character.name}
  />
{:else}
  <span class="avatar" style:width="{size}rem" style:height="{size}rem" style:background={character.color} style:font-size="{size * 0.45}rem">
    {initials(character.name)}
  </span>
{/if}
