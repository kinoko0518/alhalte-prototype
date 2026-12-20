<script lang="ts">
  import { Button, Dialog, IconButton, List, ListItem, SegmentedButton } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../../lib/api';
  import { resolveCharacterIconUrl } from '../../../lib/resolvers';
  import type { RoomStore } from '../../../lib/roomStore.svelte';
  import type { CharacterView } from '../../../lib/types';
  import EntityAvatar from '../../ui/EntityAvatar.svelte';

  interface Props {
    open?: boolean;
    filter?: 'mine' | 'all';
    store: RoomStore;
    api: AlhalteApi;
    placedCharIdSet: ReadonlySet<string>;
    onPlacePiece: (characterManifestId: string) => void | Promise<void>;
    onEditCharacter: (char: CharacterView) => void;
    onRequestDelete: (char: CharacterView) => void;
    onCreateCharacter: () => void;
  }

  let {
    open = $bindable(false),
    filter = $bindable<'mine' | 'all'>('mine'),
    store,
    api,
    placedCharIdSet,
    onPlacePiece,
    onEditCharacter,
    onRequestDelete,
    onCreateCharacter,
  }: Props = $props();

  const canViewAll = $derived(store.isRoomOwner);
  const effectiveFilter = $derived(canViewAll ? filter : 'mine');
  const rosterCharacters = $derived(
    effectiveFilter === 'mine' ? store.ownedCharacters : store.characters,
  );
</script>

<Dialog bind:open headline="キャラクター一覧">
  <div class="roster-dialog-content">
    {#if canViewAll}
      <div class="roster-filter-bar">
        <SegmentedButton
          name="character-roster-filter"
          class="roster-filter-segmented"
          bind:group={filter}
          options={[
            { value: 'mine', label: '自分のキャラ' },
            { value: 'all', label: 'すべてのキャラ' },
          ]}
        />
      </div>
    {/if}
    <div class="piece-picker-body">
      {#if canViewAll && store.characters.length === 0}
        <p class="empty-hint">まだキャラクターが登録されていません。</p>
      {:else if rosterCharacters.length === 0}
        <p class="empty-hint">自分が所有しているキャラクターはまだありません。</p>
      {:else}
        <List>
          {#each rosterCharacters as char (char.manifestId)}
            {@const isPlaced = placedCharIdSet.has(char.manifestId)}
            {@const iconUrl = resolveCharacterIconUrl(char, api)}
            <ListItem
              supportingText={isPlaced ? '現在の盤面に駒を配置済み' : '現在の盤面には未配置'}
            >
              {#snippet avatar()}
                <span class="roster-avatar-slot">
                  <EntityAvatar src={iconUrl} alt={char.name} />
                </span>
              {/snippet}
              {char.name}
              {#snippet end()}
                <div class="roster-item-actions">
                  {#if store.canWriteTabletop}
                    <IconButton
                      variant="text"
                      size="s"
                      aria-label="盤面に駒を配置"
                      onclick={() => {
                        void onPlacePiece(char.manifestId);
                        open = false;
                      }}
                    >
                      <Icon>add_location_alt</Icon>
                    </IconButton>
                  {/if}
                  {#if store.canEditCharacter(char)}
                    <IconButton
                      variant="text"
                      size="s"
                      aria-label="キャラクターを編集"
                      onclick={() => {
                        open = false;
                        onEditCharacter(char);
                      }}
                    >
                      <Icon>edit</Icon>
                    </IconButton>
                  {/if}
                  {#if store.canDeleteCharacter(char)}
                    <IconButton
                      variant="text"
                      size="s"
                      class="alht-destructive-icon-btn"
                      aria-label="キャラクターを削除"
                      onclick={() => {
                        onRequestDelete(char);
                      }}
                    >
                      <Icon>delete</Icon>
                    </IconButton>
                  {/if}
                </div>
              {/snippet}
            </ListItem>
          {/each}
        </List>
      {/if}
    </div>
  </div>
  {#snippet actions()}
    {#if store.canWriteRoom}
      <Button
        variant="tonal"
        onclick={() => {
          open = false;
          onCreateCharacter();
        }}
      >
        {#snippet start()}<Icon>add</Icon>{/snippet}
        新規作成
      </Button>
    {/if}
    <Button
      variant="outlined"
      onclick={() => {
        open = false;
      }}
    >
      閉じる
    </Button>
  {/snippet}
</Dialog>

<style>
  .roster-dialog-content {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    min-width: 280px;
  }

  .roster-filter-bar {
    display: flex;
    width: 100%;
  }

  :global(.roster-filter-segmented) {
    display: grid;
    width: 100%;
  }

  .piece-picker-body {
    min-width: 280px;
    max-height: 55vh;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .roster-item-actions {
    display: flex;
    align-items: center;
    gap: 0.25rem;
  }

  .roster-avatar-slot {
    width: 100%;
    height: 100%;
    border-radius: var(--np-shape-corner-full);
    display: inline-flex;
  }

  .empty-hint {
    margin: 0;
    color: var(--np-color-on-surface-variant);
  }
</style>
