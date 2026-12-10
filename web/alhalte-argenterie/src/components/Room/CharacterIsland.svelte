<script lang="ts">
  import { Button, Divider, IconButton, Menu, Sheet, TextField } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../lib/api';
  import { resolveCharacterIconUrl, resolveInitial } from '../../lib/resolvers';
  import {
    formatManifestId,
    sortCharactersByInitiative,
    type RoomStore,
  } from '../../lib/roomStore.svelte';
  import type { CharacterView } from '../../lib/types';
  import {
    applyMenuPosition,
    getMenuPositionStyle,
    type MenuPositionOptions,
  } from '../../utils/menuPosition';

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

  let mediaPortrait = $state(false);
  const portrait = $derived(isPortrait ?? mediaPortrait);

  $effect(() => {
    if (typeof window === 'undefined') return;
    const mq = window.matchMedia('(orientation: portrait)');
    const sync = () => {
      mediaPortrait = mq.matches || window.innerWidth < window.innerHeight;
    };
    sync();
    mq.addEventListener('change', sync);
    window.addEventListener('resize', sync);
    return () => {
      mq.removeEventListener('change', sync);
      window.removeEventListener('resize', sync);
    };
  });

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
  let menuEl = $state<HTMLDivElement | undefined>(undefined);
  let anchorEl = $state<HTMLElement | undefined>(undefined);
  let menuStyle = $state('');
  const anchorRefs = new Map<string, HTMLElement>();
  let wasOpenForSameCharOnDown = false;

  const selectedChar = $derived(
    selectedCharId ? sceneCharacters.find((c) => c.manifestId === selectedCharId) : undefined,
  );

  const menuOptions: MenuPositionOptions = {
    placement: 'bottom-start',
    offset: 6,
    estimatedWidth: 296,
    estimatedHeight: 240,
  };

  $effect(() => {
    if (!portrait && menuOpen && anchorEl) {
      menuStyle = getMenuPositionStyle(anchorEl, menuOptions);
    }
  });

  $effect(() => {
    if (!portrait && menuOpen && menuEl && anchorEl) {
      let cleanup = applyMenuPosition(menuEl, anchorEl, menuOptions);
      const raf = requestAnimationFrame(() => {
        if (menuOpen && menuEl && anchorEl) {
          cleanup();
          cleanup = applyMenuPosition(menuEl, anchorEl, menuOptions);
        }
      });
      return () => {
        cancelAnimationFrame(raf);
        cleanup();
      };
    }
  });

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
    const nextAnchor = el ?? anchorRefs.get(char.manifestId);
    anchorEl = nextAnchor;
    if (!portrait && nextAnchor) {
      menuStyle = getMenuPositionStyle(nextAnchor, menuOptions);
    }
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
    <IconButton
      variant="text"
      size="s"
      aria-label="キャラクターを作成"
      disabled={!store.canWriteRoom}
      onclick={() => onCreateCharacter?.()}
    >
      <Icon>add</Icon>
    </IconButton>

    <IconButton
      variant="text"
      size="s"
      aria-label="ccfolia駒を貼り付け"
      disabled={!store.canWriteRoom}
      onclick={() => onPasteCharacter?.()}
    >
      <Icon>content_paste</Icon>
    </IconButton>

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
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="status-editor" onkeydown={(e) => e.stopPropagation()}>
    <div class="status-editor-header">
      <div class="status-editor-title">
        <span class="status-editor-name">{char.name}</span>
        <span class="status-editor-init">
          イニシアチブ: {char.initiative !== null ? char.initiative : '-'}
        </span>
      </div>
      <Button
        variant="tonal"
        size="xs"
        onclick={() => {
          menuOpen = false;
          onEditCharacter?.(char);
        }}
      >
        {#snippet start()}
          <Icon>edit</Icon>
        {/snippet}
        編集
      </Button>
    </div>

    <Divider />

    {#if char.statuses.length === 0}
      <p class="status-empty">ステータスが設定されていません</p>
    {:else}
      <div class="status-rows">
        {#each char.statuses as st (st.label)}
          <div class="status-row">
            <span class="status-label">{st.label}</span>
            <div class="status-stepper">
              <IconButton
                variant="outlined"
                size="xs"
                aria-label={`${st.label} を減らす`}
                disabled={!char.canWriteStatus}
                onclick={() => commitStatus(char, st.label, st.value - 1)}
              >
                <Icon>remove</Icon>
              </IconButton>

              <div class="status-input-wrap">
                <TextField
                  type="number"
                  variant="outlined"
                  value={String(st.value)}
                  suffixText={st.max !== undefined ? `/${st.max}` : undefined}
                  disabled={!char.canWriteStatus}
                  readonly={!char.canWriteStatus}
                  aria-label={st.label}
                  onchange={(e) => {
                    const input = e.currentTarget as HTMLInputElement;
                    const parsed = Number(input.value);
                    if (Number.isFinite(parsed)) {
                      void commitStatus(char, st.label, parsed);
                    }
                  }}
                />
              </div>

              <IconButton
                variant="outlined"
                size="xs"
                aria-label={`${st.label} を増やす`}
                disabled={!char.canWriteStatus}
                onclick={() => commitStatus(char, st.label, st.value + 1)}
              >
                <Icon>add</Icon>
              </IconButton>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </div>
{/snippet}

{#if !portrait}
  <Menu
    bind:open={menuOpen}
    bind:element={menuEl}
    anchor={anchorEl}
    class="character-status-menu"
    style={menuStyle || undefined}
  >
    {#if selectedChar}
      {@render statusEditorContent(selectedChar)}
    {/if}
  </Menu>
{:else}
  <Sheet
    bind:open={menuOpen}
    placement="bottom"
    headline={selectedChar?.name ?? 'キャラクター'}
  >
    {#if selectedChar}
      {@render statusEditorContent(selectedChar)}
    {/if}
  </Sheet>
{/if}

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
    --np-menu-min-width: 17.5rem;
    --np-menu-max-width: 22rem;
  }

  .status-editor {
    display: flex;
    flex-direction: column;
    gap: 0.625rem;
    padding: 0.5rem 0.875rem;
    min-width: 16rem;
  }

  .status-editor-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }

  .status-editor-title {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .status-editor-name {
    font-size: 0.95rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .status-editor-init {
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
  }

  .status-empty {
    margin: 0.25rem 0;
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .status-rows {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .status-row {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .status-label {
    font-size: 0.75rem;
    font-weight: 600;
    color: var(--np-color-on-surface-variant);
  }

  .status-stepper {
    display: flex;
    align-items: center;
    gap: 0.375rem;
  }

  .status-input-wrap {
    flex: 1;
    min-width: 5.5rem;
  }
</style>
