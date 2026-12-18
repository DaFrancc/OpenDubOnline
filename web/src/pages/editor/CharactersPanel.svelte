<script lang="ts">
  /**
   * The Characters tab: each character's number key, picture, name and
   * colour, picking a picture from the paused frame, merging two characters
   * into one, and adding or deleting characters.
   */
  import CharacterAvatar from '../../components/CharacterAvatar.svelte'
  import type { EditorSession } from './session.svelte'

  let { s }: { s: EditorSession } = $props()
  const manifest = $derived(s.manifest!)
</script>

<div class="stack pane">
  {#each manifest.characters as ch, i (ch.id)}
    <div class="character">
      <div class="row top">
        <kbd title="Press {i + 1} to give the selected line to {ch.name}">{i + 1}</kbd>
        <button class="face" onclick={() => s.pickPicture(ch.id)} title="Pick {ch.name}'s picture from the paused frame">
          <CharacterAvatar character={ch} clipId={s.clipId} />
        </button>
        <input class="grow" bind:value={ch.name} maxlength="40" aria-label="Character name" />
        <input type="color" bind:value={ch.color} title="Colour" />
        <button class="small danger" onclick={() => s.removeCharacter(ch.id)} title="Delete {ch.name}">✕</button>
      </div>
      <div class="row small tools">
        <span class="muted small">{manifest.lines.filter((l) => l.character === ch.id).length} lines</span>
        <button class="small" onclick={() => s.pickPicture(ch.id)} title="Pause on a good shot of {ch.name}, then pick their face from the frame">
          📷 Picture from frame
        </button>
        {#if manifest.characters.length > 1}
          <select
            class="small merge"
            value=""
            title="Same person as another character? Give all {ch.name}'s lines to them"
            onchange={(e) => {
              const into = e.currentTarget.value
              e.currentTarget.value = ''
              if (into) s.mergeCharacter(ch.id, into)
            }}
          >
            <option value="">Merge into…</option>
            {#each manifest.characters.filter((c) => c.id !== ch.id) as other (other.id)}<option value={other.id}>{other.name}</option>{/each}
          </select>
        {/if}
      </div>
    </div>
  {/each}
  <button onclick={() => s.addCharacter()}>＋ Add a character</button>
  <p class="muted small">
    Players pick a character in the lobby. Pause on a good shot of someone and press 📷 to pick their face from the frame. If one person
    ended up as two characters, use "Merge into…" to make them one. Press 1–9 to give the selected line to a character.
  </p>
</div>

<style>
  .pane {
    padding: 0.8rem 1rem;
    overflow: auto;
  }
  .character {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    padding: 0.5rem;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel-2);
  }
  .character .top {
    flex-wrap: nowrap;
  }
  .character input.grow {
    min-width: 4rem;
  }
  .character .tools {
    padding-left: 2.2rem;
  }
  .face {
    padding: 0;
    border: none;
    background: none;
    border-radius: 50%;
  }
  select.merge {
    width: 7.5rem;
  }
  select.small {
    font-size: 0.85rem;
    padding: 0.2em 0.4em;
  }
</style>
