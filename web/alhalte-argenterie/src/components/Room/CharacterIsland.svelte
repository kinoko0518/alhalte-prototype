<script lang="ts">
  import { tick } from 'svelte';
  import { Button, IconButton } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../lib/api';
  import { resolveCharacterIconUrl, resolveInitial } from '../../lib/resolvers';
  import { formatManifestId } from '../../lib/roomAuth';
  import { sortCharactersByInitiative } from '../../lib/roomParsers';
  import type { RoomStore } from '../../lib/roomStore.svelte';
  import type { CharacterStatusEntry, CharacterView } from '../../lib/types';
  import { usePortrait } from '../../utils/viewport.svelte';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';

  interface Props {
    store: RoomStore;
    api?: AlhalteApi;
    resolveAssetUrl?: (tinOrUrl: string) => string;
    isPortrait?: boolean;
    onUpdateStatus?: (char: CharacterView, key: string, nextVal: number) => void | Promise<void>;
    onEditCharacter?: (char: CharacterView) => void;
    onCreateCharacter?: () => void;
    onPasteCharacter?: () => void | Promise<void>;
    onOpenRoster?: () => void;
  }

  let {
    store,
    api,
    resolveAssetUrl,
    isPortrait,
    onUpdateStatus,
    onEditCharacter,
    onCreateCharacter,
    onPasteCharacter,
    onOpenRoster,
  }: Props = $props();

  const portraitState = usePortrait(() => isPortrait);
  const portrait = $derived(portraitState.current);

  const sceneCharIdSet = $derived(
    new Set(
      (store.activeScene?.pieces ?? [])
        .map((piece) => piece.linkedTo?.trim())
        .filter((id): id is string => Boolean(id))
        .map((id) => formatManifestId(id)),
    ),
  );

  // spec: argenterie/character-island 現在のシーンに配置された駒に紐づくキャラをイニシアチブ降順で表示
  const sceneCharacters = $derived(
    sortCharactersByInitiative(
      store.characters.filter((c) => sceneCharIdSet.has(c.manifestId)),
    ),
  );

  let selectedCharId = $state<string | null>(null);
  let menuOpen = $state(false);
  let anchorEl = $state<HTMLElement | undefined>(undefined);
  const anchorRefs = new Map<string, HTMLElement>();
  let wasOpenForSameCharOnDown = false;
  let editingStatusLabel = $state<string | null>(null);
  let statusDraft = $state('');
  let statusInputEl = $state<HTMLInputElement | undefined>(undefined);

  const selectedChar = $derived(
    selectedCharId ? sceneCharacters.find((c) => c.manifestId === selectedCharId) : undefined,
  );

  function chunkStatusesInPairs(statuses: CharacterStatusEntry[]): CharacterStatusEntry[][] {
    const rows: CharacterStatusEntry[][] = [];
    for (let i = 0; i < statuses.length; i += 2) {
      rows.push(statuses.slice(i, i + 2));
    }
    return rows;
  }

  function statusPercent(st: CharacterStatusEntry): number {
    if (st.max === undefined || st.max <= 0) return 0;
    return Math.min(100, Math.max(0, (st.value / st.max) * 100));
  }

  function startInlineStatusEdit(st: CharacterStatusEntry): void {
    editingStatusLabel = st.label;
    statusDraft = String(st.value);
    void tick().then(() => {
      statusInputEl?.focus();
      statusInputEl?.select();
    });
  }

  async function commitInlineStatusEdit(char: CharacterView, label: string): Promise<void> {
    if (editingStatusLabel !== label) return;
    const raw = statusDraft.trim();
    editingStatusLabel = null;
    if (raw === '') return;
    const parsed = Number(raw);
    if (Number.isFinite(parsed)) {
      await commitStatus(char, label, parsed);
    }
  }

  function handleCharPointerDown(char: CharacterView): void {
    wasOpenForSameCharOnDown = menuOpen && selectedCharId === char.manifestId;
  }

  function handleCharClick(char: CharacterView, el?: HTMLElement): void {
    if (!char.canReadStatus) {
      // spec: argenterie/character-island canReadStatus=false のキャラはクリックしても反応しない
      return;
    }
    if (wasOpenForSameCharOnDown) {
      wasOpenForSameCharOnDown = false;
      menuOpen = false;
      return;
    }
    wasOpenForSameCharOnDown = false;
    selectedCharId = char.manifestId;
    anchorEl = el ?? anchorRefs.get(char.manifestId);
    menuOpen = true;
  }

  async function commitStatus(char: CharacterView, key: string, nextVal: number): Promise<void> {
    if (!char.canWriteStatus || !Number.isFinite(nextVal)) return;
    if (onUpdateStatus) {
      await onUpdateStatus(char, key, nextVal);
    } else {
      await store.updateCharacterStatus(char.manifestId, {
        statuses: [{ label: key, value: nextVal }],
      });
    }
  }

  function initiativeBadgeText(char: CharacterView): string {
    if (!char.canReadStatus) return '??';
    return char.initiative !== null ? String(char.initiative) : '-';
  }

  function registerAnchor(manifestId: string, el: HTMLElement | undefined): void {
    if (el) {
      anchorRefs.set(manifestId, el);
    } else {
      anchorRefs.delete(manifestId);
    }
  }
</script>

<div class="character-islands-stack">
  {#if sceneCharacters.length > 0}
    <aside class="character-list-pill" aria-label="シーン内キャラクター">
      <div class="character-list">
        {#each sceneCharacters as char (char.manifestId)}
          {@const imgUrl = resolveCharacterIconUrl(char, api, resolveAssetUrl)}
          <div class="character-slot">
            <IconButton
              variant="text"
              size="s"
              aria-label={char.name}
              class={!char.canReadStatus ? 'character-btn-unreadable' : ''}
              onpointerdown={() => handleCharPointerDown(char)}
              onclick={(e) => handleCharClick(char, e.currentTarget as HTMLElement)}
              element={undefined}
            >
              <span
                class="character-avatar-wrap"
                {@attach (node) => {
                  const btn = node.closest('button');
                  if (btn) registerAnchor(char.manifestId, btn);
                  return () => registerAnchor(char.manifestId, undefined);
                }}
              >
                {#if imgUrl}
                  <img class="character-avatar" src={imgUrl} alt={char.name} />
                {:else}
                  <span class="character-avatar-fallback">{resolveInitial(char.name)}</span>
                {/if}
              </span>
            </IconButton>

            <span
              class={[
                'initiative-badge',
                !char.canReadStatus && 'initiative-badge-hidden',
              ]}
              aria-label={char.canReadStatus ? `イニシアチブ ${initiativeBadgeText(char)}` : 'ステータス非公開'}
            >
              {initiativeBadgeText(char)}
            </span>
          </div>
        {/each}
      </div>
    </aside>
  {/if}

  <aside class="character-actions-pill" aria-label="キャラクター操作">
    {#if store.canWriteRoom}
      <IconButton
        variant="text"
        size="s"
        aria-label="キャラクターを作成"
        onclick={() => onCreateCharacter?.()}
      >
        <Icon>add</Icon>
      </IconButton>

      <IconButton
        variant="text"
        size="s"
        aria-label="ccfolia駒を貼り付け"
        onclick={() => onPasteCharacter?.()}
      >
        <Icon>content_paste</Icon>
      </IconButton>
    {/if}

    <IconButton
      variant="text"
      size="s"
      aria-label="全キャラクター一覧"
      onclick={() => onOpenRoster?.()}
    >
      <Icon>groups</Icon>
    </IconButton>
  </aside>
</div>

{#snippet statusEditorContent(char: CharacterView)}
  {@const cardImgUrl = resolveCharacterIconUrl(char, api, resolveAssetUrl)}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="char-quick-card" onkeydown={(e) => e.stopPropagation()}>
    <div class="char-quick-top">
      <div class="char-quick-icon-wrap">
        {#if cardImgUrl}
          <img class="char-quick-icon" src={cardImgUrl} alt={char.name} />
        {:else}
          <span class="char-quick-icon-fallback">{resolveInitial(char.name)}</span>
        {/if}
        <span class="char-quick-init-badge" aria-label={`イニシアチブ ${initiativeBadgeText(char)}`}>
          {initiativeBadgeText(char)}
        </span>
      </div>

      <div class="char-quick-main">
        <div class="char-quick-name-row">
          <span class="char-quick-name" title={char.name}>{char.name}</span>
          {#if store.canEditCharacter ? store.canEditCharacter(char) : store.canWriteRoom}
            <IconButton
              variant="text"
              size="xs"
              aria-label="キャラクターを編集"
              onclick={() => {
                menuOpen = false;
                editingStatusLabel = null;
                onEditCharacter?.(char);
              }}
            >
              <Icon>edit</Icon>
            </IconButton>
          {/if}
        </div>

        {#if char.statuses.length === 0}
          <span class="status-empty">ステータスなし</span>
        {:else}
          <div class="status-bar-rows">
            {#each chunkStatusesInPairs(char.statuses) as pair, rowIdx (rowIdx)}
              <div class="status-pair-row">
                {#each pair as st (st.label)}
                  {@const pct = statusPercent(st)}
                  <div class={['status-item-bar', char.canWriteStatus && 'status-item-bar-editable']}>
                    {#if st.max !== undefined && st.max > 0}
                      <div class="status-progress-fill" style="width: {pct}%;"></div>
                    {/if}

                    {#if char.canWriteStatus && editingStatusLabel === st.label}
                      <input
                        bind:this={statusInputEl}
                        type="number"
                        class="status-inline-input"
                        bind:value={statusDraft}
                        aria-label={st.label}
                        onblur={() => void commitInlineStatusEdit(char, st.label)}
                        onkeydown={(e) => {
                          if (e.key === 'Enter') {
                            e.preventDefault();
                            void commitInlineStatusEdit(char, st.label);
                          } else if (e.key === 'Escape') {
                            e.preventDefault();
                            editingStatusLabel = null;
                          }
                        }}
                      />
                    {:else}
                      {#if char.canWriteStatus}
                        <IconButton
                          variant="text"
                          size="xs"
                          class="status-step-btn"
                          aria-label={`${st.label} を減らす`}
                          onclick={() => void commitStatus(char, st.label, st.value - 1)}
                        >
                          <Icon>remove</Icon>
                        </IconButton>
                      {/if}

                      {#if char.canWriteStatus}
                        <Button
                          variant="text"
                          size="xs"
                          class="status-value-trigger"
                          onclick={() => startInlineStatusEdit(st)}
                        >
                          {st.label} {st.value}{#if st.max !== undefined}/{st.max}{/if}
                        </Button>
                      {:else}
                        <span class="status-label-text">
                          {st.label} {st.value}{#if st.max !== undefined}/{st.max}{/if}
                        </span>
                      {/if}

                      {#if char.canWriteStatus}
                        <IconButton
                          variant="text"
                          size="xs"
                          class="status-step-btn"
                          aria-label={`${st.label} を増やす`}
                          onclick={() => void commitStatus(char, st.label, st.value + 1)}
                        >
                          <Icon>add</Icon>
                        </IconButton>
                      {/if}
                    {/if}
                  </div>
                {/each}
              </div>
            {/each}
          </div>
        {/if}
      </div>
    </div>
  </div>
{/snippet}

<AdaptiveMenu
  bind:open={menuOpen}
  anchor={anchorEl}
  {portrait}
  headline={selectedChar?.name ?? 'キャラクター'}
  placement="bottom-start"
  options={{ offset: 6, estimatedWidth: 320, estimatedHeight: 160 }}
  class="character-status-menu"
  onClose={() => {
    editingStatusLabel = null;
  }}
>
  {#if selectedChar}
    {@render statusEditorContent(selectedChar)}
  {/if}
</AdaptiveMenu>

<style>
  .character-islands-stack {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.5rem;
  }

  .character-list-pill {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.375rem;
    padding: 0.375rem;
    background-color: var(--np-color-surface-container-high);
    color: var(--np-color-on-surface);
    border-radius: var(--np-shape-corner-full);
    box-shadow: var(--np-elevation-2);
    max-height: calc(100dvh - 10rem);
    overflow-y: auto;
    scrollbar-width: none;
  }

  .character-actions-pill {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.25rem;
    padding: 0.375rem;
    background-color: var(--np-color-surface-container-high);
    color: var(--np-color-on-surface);
    border-radius: var(--np-shape-corner-full);
    box-shadow: var(--np-elevation-2);
  }

  .character-list {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.375rem;
  }

  .character-slot {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .character-avatar-wrap {
    width: 1.75rem;
    height: 1.75rem;
    border-radius: var(--np-shape-corner-full);
    overflow: hidden;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    background-color: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
    font-size: 0.75rem;
    font-weight: 600;
  }

  .character-avatar {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  :global(.character-btn-unreadable) {
    cursor: default;
  }

  .initiative-badge {
    position: absolute;
    right: -2px;
    bottom: -2px;
    min-width: 1.125rem;
    height: 1rem;
    padding: 0 0.25rem;
    border-radius: var(--np-shape-corner-full);
    background-color: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
    border: 1px solid var(--np-color-surface-container-high);
    font-size: 0.65rem;
    font-weight: 700;
    line-height: 1rem;
    text-align: center;
    pointer-events: none;
    box-sizing: border-box;
  }

  .initiative-badge-hidden {
    background-color: var(--np-color-surface-container-highest);
    color: var(--np-color-on-surface-variant);
  }

  :global(.character-status-menu) {
    --np-menu-min-width: 19rem;
    --np-menu-max-width: 24rem;
    --np-menu-container-shape: var(--np-shape-corner-large);
  }

  .char-quick-card {
    padding: 0.375rem 0.75rem;
    min-width: 17.5rem;
  }

  .char-quick-top {
    display: flex;
    align-items: flex-start;
    gap: 0.75rem;
  }

  .char-quick-icon-wrap {
    position: relative;
    width: 2.75rem;
    height: 2.75rem;
    flex-shrink: 0;
  }

  .char-quick-icon,
  .char-quick-icon-fallback {
    width: 100%;
    height: 100%;
    border-radius: var(--np-shape-corner-medium);
    object-fit: cover;
    display: flex;
    align-items: center;
    justify-content: center;
    background-color: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
    font-weight: 700;
    font-size: 1rem;
  }

  .char-quick-init-badge {
    position: absolute;
    right: -4px;
    bottom: -4px;
    min-width: 1.25rem;
    padding: 1px 5px;
    border-radius: var(--np-shape-corner-full);
    background-color: var(--np-color-primary);
    color: var(--np-color-on-primary);
    border: 1.5px solid var(--np-color-surface-container);
    font-size: 0.6875rem;
    font-weight: 700;
    line-height: 1.1;
    text-align: center;
    box-sizing: border-box;
  }

  .char-quick-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
  }

  .char-quick-name-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.25rem;
  }

  .char-quick-name {
    font-size: 0.9375rem;
    font-weight: 700;
    color: var(--np-color-on-surface);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .status-empty {
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .status-bar-rows {
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
  }

  .status-pair-row {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.375rem;
  }

  .status-item-bar {
    position: relative;
    min-height: 1.875rem;
    border-radius: var(--np-shape-corner-small);
    background-color: var(--np-color-surface-container-highest);
    overflow: hidden;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 0.125rem;
    padding: 0 0.25rem;
    box-sizing: border-box;
  }

  .status-progress-fill {
    position: absolute;
    inset-block: 0;
    left: 0;
    background-color: var(--np-color-primary-container);
    transition: width var(--np-motion-expressive-fast-effects);
    pointer-events: none;
  }

  .status-label-text {
    position: relative;
    z-index: 1;
    font-size: 0.75rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    padding: 0 0.25rem;
  }

  :global(.status-value-trigger) {
    position: relative;
    z-index: 1;
    flex: 1 1 auto;
    min-width: 0;
    --np-button-container-height: 1.75rem;
    --np-button-leading-space: 0.25rem;
    --np-button-trailing-space: 0.25rem;
    --np-button-label-text-color: var(--np-color-on-surface);
    font-size: 0.75rem;
    font-weight: 600;
  }

  :global(.status-step-btn) {
    position: relative;
    z-index: 1;
    flex: none;
    --np-icon-button-container-height: 1.5rem;
    --np-icon-button-container-width: 1.5rem;
    --np-icon-size: 0.95rem;
  }

  .status-inline-input {
    position: relative;
    z-index: 1;
    width: 100%;
    height: 1.625rem;
    border: none;
    outline: none;
    background: transparent;
    color: var(--np-color-on-surface);
    font: inherit;
    font-size: 0.8125rem;
    font-weight: 600;
    text-align: center;
  }
</style>
