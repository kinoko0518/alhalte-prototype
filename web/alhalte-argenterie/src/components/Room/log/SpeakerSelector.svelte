<script lang="ts">
  import { Divider, MenuItem } from 'noph-ui';
  import { resolveCharacterIconUrl } from '../../../lib/resolvers';
  import type { CharacterView } from '../../../lib/types';
  import AdaptiveMenu from '../../ui/AdaptiveMenu.svelte';
  import EntityAvatar from '../../ui/EntityAvatar.svelte';

  const SPEAKER_MENU_MAX_VISIBLE_ROWS = 12;
  const SPEAKER_MENU_ROW_HEIGHT_PX = 48;

  interface Props {
    open?: boolean;
    anchor?: HTMLElement | null;
    isPortrait: boolean;
    characters: CharacterView[];
    prioritizedCharacters: CharacterView[];
    otherCharacters: CharacterView[];
    selectedCharacterId: string | null;
    downloadUrl: (tin: string) => string;
    onSelect: (charId: string | null) => void;
  }

  let {
    open = $bindable(false),
    anchor = null,
    isPortrait,
    characters,
    prioritizedCharacters,
    otherCharacters,
    selectedCharacterId,
    downloadUrl,
    onSelect,
  }: Props = $props();
</script>

{#snippet speakerMenuItem(ch: CharacterView)}
  {@const chAvatarUrl = resolveCharacterIconUrl(ch, undefined, downloadUrl)}
  <MenuItem
    role="menuitemradio"
    selected={selectedCharacterId === ch.manifestId}
    onclick={() => onSelect(ch.manifestId)}
  >
    {#snippet avatar()}
      <span class="char-menu-avatar-slot">
        <EntityAvatar src={chAvatarUrl} alt="" />
      </span>
    {/snippet}
    {ch.name}
  </MenuItem>
{/snippet}

<AdaptiveMenu
  bind:open
  {anchor}
  portrait={isPortrait}
  headline="キャラクターを選択"
  ariaLabel="キャラクターを選択"
  placement="top-start"
  class="composer-char-menu"
  sheetClass="composer-char-sheet"
  options={{
    offset: 6,
    estimatedWidth: 220,
    estimatedHeight:
      Math.min(SPEAKER_MENU_MAX_VISIBLE_ROWS, Math.max(1, characters.length)) *
        SPEAKER_MENU_ROW_HEIGHT_PX +
      16,
  }}
>
  {#if characters.length === 0}
    <MenuItem disabled>所有しているキャラクターがいません</MenuItem>
  {:else}
    {#each prioritizedCharacters as ch (ch.manifestId)}
      {@render speakerMenuItem(ch)}
    {/each}
    {#if prioritizedCharacters.length > 0 && otherCharacters.length > 0}
      <Divider />
    {/if}
    {#each otherCharacters as ch (ch.manifestId)}
      {@render speakerMenuItem(ch)}
    {/each}
  {/if}
</AdaptiveMenu>

<style>
  .char-menu-avatar-slot {
    width: 100%;
    height: 100%;
    border-radius: var(--np-shape-corner-full);
    display: inline-flex;
  }

  :global(.composer-char-menu > .np-menu) {
    max-height: calc(12 * var(--np-menu-item-container-height, 3rem) + 1rem);
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  :global(.composer-char-sheet > .np-sheet-content) {
    max-height: calc(12 * var(--np-menu-item-container-height, 3rem) + 2.5rem);
  }
</style>
