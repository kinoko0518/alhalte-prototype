<script lang="ts">
  import { List, ListItem } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { ParsedAttachment } from './LogMessageItem.svelte';

  interface Props {
    mentionCandidates: ParsedAttachment[] | null;
    paletteCandidates: string[] | null;
    paletteActiveIdx: number;
    onSelectMention: (name: string) => void;
    onSelectPalette: (line: string) => void;
    onTouchStart: (event: TouchEvent) => void;
    onTouchMove: (event: TouchEvent) => void;
    onTouchEnd: (event: TouchEvent, action: () => void) => void;
    onTouchCancel: () => void;
    onSuggestionClick: (action: () => void) => void;
  }

  let {
    mentionCandidates,
    paletteCandidates,
    paletteActiveIdx,
    onSelectMention,
    onSelectPalette,
    onTouchStart,
    onTouchMove,
    onTouchEnd,
    onTouchCancel,
    onSuggestionClick,
  }: Props = $props();
</script>

{#if mentionCandidates && mentionCandidates.length > 0}
  <div class="mention-suggestions" role="listbox" aria-label="添付ファイル候補">
    <List>
      {#each mentionCandidates as candidate (candidate.key)}
        <ListItem
          type="button"
          onmousedown={(e) => e.preventDefault()}
          ontouchstart={onTouchStart}
          ontouchmove={onTouchMove}
          ontouchend={(e) => onTouchEnd(e, () => onSelectMention(candidate.name))}
          ontouchcancel={onTouchCancel}
          onclick={() => onSuggestionClick(() => onSelectMention(candidate.name))}
        >
          {#snippet start()}<Icon>attach_file</Icon>{/snippet}
          @{candidate.name}
        </ListItem>
      {/each}
    </List>
  </div>
{:else if paletteCandidates && paletteCandidates.length > 0}
  <div class="mention-suggestions" role="listbox" aria-label="チャットパレット候補">
    <List>
      {#each paletteCandidates as line, idx (line)}
        <ListItem
          type="button"
          selected={idx === paletteActiveIdx}
          onmousedown={(e) => e.preventDefault()}
          ontouchstart={onTouchStart}
          ontouchmove={onTouchMove}
          ontouchend={(e) => onTouchEnd(e, () => onSelectPalette(line))}
          ontouchcancel={onTouchCancel}
          onclick={() => onSuggestionClick(() => onSelectPalette(line))}
        >
          {#snippet start()}<Icon>casino</Icon>{/snippet}
          {line}
        </ListItem>
      {/each}
    </List>
  </div>
{/if}

<style>
  .mention-suggestions {
    position: absolute;
    inset-inline: 0.625rem;
    bottom: 100%;
    margin-bottom: 0.25rem;
    max-height: 11rem;
    overflow-y: auto;
    border-radius: var(--np-shape-corner-medium);
    background-color: var(--np-color-surface-container-high);
    box-shadow: var(--np-elevation-2);
    z-index: 4;
  }
</style>
