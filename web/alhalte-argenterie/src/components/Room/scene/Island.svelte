<script lang="ts">
  import { tick } from 'svelte';
  import {
    Divider,
    IconButton,
    List,
    ListItem,
    MenuItem,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../../lib/api';
  import { resolveAssetUrl as resolveTinOrUrl } from '../../../lib/resolvers';
  import type { RoomStore } from '../../../lib/roomStore.svelte';
  import type { TabletopTemplateView } from '../../../lib/types';
  import { usePortrait } from '../../../utils/viewport.svelte';
  import AdaptiveMenu from '../../ui/AdaptiveMenu.svelte';
  import EntityAvatar from '../../ui/EntityAvatar.svelte';
  import SceneBgmPopover from './BgmPopover.svelte';
  import SceneMetroPopover from './MetroPopover.svelte';
  import SceneVisualPopover from './VisualPopover.svelte';

  type PanelKind = 'bgm' | 'bgi' | 'templates' | 'account';

  interface Props {
    store: RoomStore;
    api?: AlhalteApi;
    resolveAssetUrl?: (tinOrUrl: string) => string;
    isPortrait?: boolean;
    bgmVolume?: number;
    bgmMuted?: boolean;
    onOpenSceneSplit?: () => void;
    onOpenAssetPicker?: (kind: 'audio' | 'foreground' | 'background') => void;
    onStopBgm?: () => void | Promise<void>;
    onOpenAccountSettings?: () => void;
    onSignIn?: () => void;
    onSignOut?: () => void | Promise<void>;
    onFeedback?: (message: string) => void;
  }

  let {
    store,
    api,
    resolveAssetUrl,
    isPortrait,
    bgmVolume = $bindable(70),
    bgmMuted = $bindable(false),
    onOpenSceneSplit,
    onOpenAssetPicker,
    onStopBgm,
    onOpenAccountSettings,
    onSignIn,
    onSignOut,
    onFeedback,
  }: Props = $props();

  const portraitState = usePortrait(() => isPortrait);
  const portrait = $derived(portraitState.current);

  const resolveUrl = (tinOrUrl: string | undefined): string =>
    resolveTinOrUrl(tinOrUrl, api, resolveAssetUrl);

  let metroOpen = $state(false);
  let metroAnchorEl = $state<HTMLElement | undefined>(undefined);
  let wasMetroOpenOnDown = false;

  let bgmOpen = $state(false);
  let bgiOpen = $state(false);
  let templatesOpen = $state(false);
  let accountOpen = $state(false);

  let bgmAnchorEl = $state<HTMLElement | undefined>(undefined);
  let bgiAnchorEl = $state<HTMLElement | undefined>(undefined);
  let templatesAnchorEl = $state<HTMLElement | undefined>(undefined);
  let accountAnchorEl = $state<HTMLElement | undefined>(undefined);

  const wasOpenOnDown: Record<PanelKind, boolean> = {
    bgm: false,
    bgi: false,
    templates: false,
    account: false,
  };

  // Tabletop templates state
  let templateBusy = $state(false);
  let editingTemplateId = $state<string | null>(null);
  let editingTemplateDraft = $state('');
  let templateRenameInputEl = $state<HTMLInputElement | undefined>(undefined);

  function isPanelOpen(kind: PanelKind): boolean {
    switch (kind) {
      case 'bgm':
        return bgmOpen;
      case 'bgi':
        return bgiOpen;
      case 'templates':
        return templatesOpen;
      case 'account':
        return accountOpen;
    }
  }

  function closeAllPanels(except?: PanelKind | 'metro'): void {
    if (except !== 'metro') metroOpen = false;
    if (except !== 'bgm') bgmOpen = false;
    if (except !== 'bgi') bgiOpen = false;
    if (except !== 'templates') templatesOpen = false;
    if (except !== 'account') accountOpen = false;
  }

  function handleMetroPointerDown(): void {
    wasMetroOpenOnDown = metroOpen;
  }

  function handleMetroClick(): void {
    const next = !wasMetroOpenOnDown;
    wasMetroOpenOnDown = false;
    closeAllPanels('metro');
    metroOpen = next;
  }

  function handleAnchorPointerDown(kind: PanelKind): void {
    wasOpenOnDown[kind] = isPanelOpen(kind);
  }

  function togglePanel(kind: PanelKind): void {
    const wasOpen = wasOpenOnDown[kind];
    wasOpenOnDown[kind] = false;
    closeAllPanels(kind);
    const nextOpen = !wasOpen;
    switch (kind) {
      case 'bgm':
        bgmOpen = nextOpen;
        break;
      case 'bgi':
        bgiOpen = nextOpen;
        break;
      case 'templates':
        templatesOpen = nextOpen;
        break;
      case 'account':
        accountOpen = nextOpen;
        break;
    }
  }

  $effect(() => {
    if (metroOpen) {
      void store.ensureSceneTabletopsLoaded();
    }
  });

  $effect(() => {
    if (templatesOpen) {
      void store.ensureTemplatesLoaded();
    }
  });

  $effect(() => {
    if (!templatesOpen && editingTemplateId !== null) {
      editingTemplateId = null;
    }
  });

  async function handleSignOut(): Promise<void> {
    accountOpen = false;
    if (onSignOut) {
      await onSignOut();
    } else if (api) {
      await api.logout();
    }
  }

  function formatTemplateSummary(tpl: TabletopTemplateView): string {
    const parts: string[] = [];
    if (tpl.bgi) parts.push('前景');
    if (tpl.bg) parts.push('背景');
    if (tpl.panels.length > 0) parts.push(`パネル ${tpl.panels.length}`);
    if (tpl.pieces.length > 0) parts.push(`駒 ${tpl.pieces.length}`);
    if (tpl.bgms.length > 0) parts.push(`BGM ${tpl.bgms.length}`);
    return parts.length > 0 ? parts.join('・') : '空の盤面';
  }

  async function handleCreateTemplate(): Promise<void> {
    if (templateBusy || !store.canWriteRoom || !store.activeScene) return;
    const name = '新しいテンプレート';
    templateBusy = true;
    try {
      await store.saveTabletopTemplate(name);
      onFeedback?.(`テンプレート「${name}」を保存しました`);
    } catch (err) {
      onFeedback?.(err instanceof Error ? err.message : String(err));
    } finally {
      templateBusy = false;
    }
  }

  function startRenamingTemplate(event: MouseEvent, tpl: TabletopTemplateView): void {
    event.stopPropagation();
    if (templateBusy || !tpl.canWrite) return;
    editingTemplateId = tpl.manifestId;
    editingTemplateDraft = tpl.name;
    void tick().then(() => {
      templateRenameInputEl?.focus();
      templateRenameInputEl?.select();
    });
  }

  async function commitTemplateRename(tpl: TabletopTemplateView): Promise<void> {
    if (editingTemplateId !== tpl.manifestId) return;
    const trimmed = editingTemplateDraft.trim();
    editingTemplateId = null;
    if (!trimmed || trimmed === tpl.name) return;
    templateBusy = true;
    try {
      await store.renameTabletopTemplate(tpl.manifestId, trimmed);
      onFeedback?.(`テンプレート名を「${trimmed}」に変更しました`);
    } catch (err) {
      onFeedback?.(err instanceof Error ? err.message : String(err));
    } finally {
      templateBusy = false;
    }
  }

  function handleTemplateRenameKeydown(event: KeyboardEvent, tpl: TabletopTemplateView): void {
    event.stopPropagation();
    if (event.key === 'Enter' && !event.isComposing) {
      event.preventDefault();
      void commitTemplateRename(tpl);
    } else if (event.key === 'Escape') {
      event.preventDefault();
      editingTemplateId = null;
    }
  }

  async function handleApplyTemplate(tpl: TabletopTemplateView): Promise<void> {
    if (templateBusy || !canWriteTabletop || editingTemplateId === tpl.manifestId) return;
    templateBusy = true;
    try {
      await store.applyTabletopTemplate(tpl.manifestId);
      templatesOpen = false;
      onFeedback?.(`テンプレート「${tpl.name}」を適用しました`);
    } catch (err) {
      onFeedback?.(err instanceof Error ? err.message : String(err));
    } finally {
      templateBusy = false;
    }
  }

  async function handleOverwriteTemplate(tpl: TabletopTemplateView): Promise<void> {
    if (templateBusy || !tpl.canWrite) return;
    templateBusy = true;
    try {
      await store.overwriteTabletopTemplate(tpl.manifestId);
      onFeedback?.(`テンプレート「${tpl.name}」を上書き保存しました`);
    } catch (err) {
      onFeedback?.(err instanceof Error ? err.message : String(err));
    } finally {
      templateBusy = false;
    }
  }

  async function handleDeleteTemplate(tpl: TabletopTemplateView): Promise<void> {
    if (templateBusy || !tpl.canDelete) return;
    if (editingTemplateId === tpl.manifestId) {
      editingTemplateId = null;
    }
    templateBusy = true;
    try {
      await store.deleteTabletopTemplate(tpl.manifestId);
      onFeedback?.(`テンプレート「${tpl.name}」を削除しました`);
    } catch (err) {
      onFeedback?.(err instanceof Error ? err.message : String(err));
    } finally {
      templateBusy = false;
    }
  }

  const canWriteTabletop = $derived(store.canWriteTabletop ?? store.canWriteRoom);
  const canUseAssets = $derived(store.canUseAssets ?? Boolean(store.currentUser));
  const canPickSceneAsset = $derived(canWriteTabletop && canUseAssets);

  const trackName = $derived.by(() => {
    const track = store.activeBgms[0];
    if (!track) return '再生中のBGMなし';
    return track.name || `${track.tin.slice(0, 12)}...`;
  });
</script>

<aside class="scene-island-group" aria-label="シーン・ルーム操作">
  <!-- Main horizontal pill with 4 IconButtons -->
  <div class="scene-main-pill alht-island-pill">
    <IconButton
      bind:element={metroAnchorEl}
      variant="text"
      size="s"
      aria-label="シーンメトロ"
      onpointerdown={handleMetroPointerDown}
      onclick={handleMetroClick}
    >
      <Icon>account_tree</Icon>
    </IconButton>

    <IconButton
      bind:element={bgmAnchorEl}
      variant="text"
      size="s"
      aria-label="BGM"
      onpointerdown={() => handleAnchorPointerDown('bgm')}
      onclick={() => togglePanel('bgm')}
    >
      <Icon>music_note</Icon>
    </IconButton>

    {#if canWriteTabletop}
      <IconButton
        bind:element={bgiAnchorEl}
        variant="text"
        size="s"
        aria-label="前景・背景画像"
        onpointerdown={() => handleAnchorPointerDown('bgi')}
        onclick={() => {
          bgiKeepAspect = true;
          syncBgiInputsFromStore(store.activeBgi);
          togglePanel('bgi');
        }}
      >
        <Icon>image</Icon>
      </IconButton>

      <IconButton
        bind:element={templatesAnchorEl}
        variant="text"
        size="s"
        aria-label="テンプレート"
        onpointerdown={() => handleAnchorPointerDown('templates')}
        onclick={() => togglePanel('templates')}
      >
        <Icon>dashboard</Icon>
      </IconButton>
    {/if}

    <IconButton
      bind:element={accountAnchorEl}
      variant="text"
      size="s"
      aria-label="アカウント"
      onpointerdown={() => handleAnchorPointerDown('account')}
      onclick={() => togglePanel('account')}
    >
      <span class="account-avatar">
        <EntityAvatar
          src={store.currentUser?.icon ? resolveUrl(store.currentUser.icon) : ''}
          alt={store.currentUser?.dispname ?? 'アカウント'}
        />
      </span>
    </IconButton>
  </div>
</aside>

<SceneMetroPopover
  bind:open={metroOpen}
  anchor={metroAnchorEl}
  isPortrait={portrait}
  placement="bottom-end"
  {store}
  {onOpenSceneSplit}
/>

<SceneBgmPopover
  bind:open={bgmOpen}
  anchor={bgmAnchorEl}
  {portrait}
  {store}
  bind:bgmVolume
  bind:bgmMuted
  {canPickSceneAsset}
  {canWriteTabletop}
  {trackName}
  {onOpenAssetPicker}
  {onStopBgm}
/>

<SceneVisualPopover
  bind:open={bgiOpen}
  anchor={bgiAnchorEl}
  {portrait}
  {store}
  {canPickSceneAsset}
  {canWriteTabletop}
  {resolveUrl}
  {onOpenAssetPicker}
/>

<AdaptiveMenu
  bind:open={templatesOpen}
  anchor={templatesAnchorEl}
  {portrait}
  headline="テンプレート"
  placement="bottom-end"
  options={{
    offset: 6,
    estimatedWidth: 320,
    estimatedHeight: Math.min(380, Math.max(140, store.templates.length * 64 + 84)),
  }}
  role="dialog"
  ariaLabel="テンプレート"
  class="scene-popover scene-templates-popover"
>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="scene-templates-panel" onkeydown={(e) => e.stopPropagation()}>
    {#if store.templates.length === 0}
      <p class="templates-empty">
        テンプレートがありません。＋ボタンで現在の盤面を保存できます。
      </p>
    {:else}
      <div class="templates-list-scroll">
        <List class="templates-list">
          {#each store.templates as tpl (tpl.manifestId)}
            {@const thumbUrl = resolveUrl(tpl.bgi?.tin ?? tpl.bg?.tin)}
            {@const summary = formatTemplateSummary(tpl)}
            {@const isEditing = editingTemplateId === tpl.manifestId}
            <ListItem
              type="text"
              role="button"
              tabindex={0}
              class="template-list-item"
              supportingText={summary}
              onclick={() => {
                if (!templateBusy && canWriteTabletop && !isEditing) {
                  void handleApplyTemplate(tpl);
                }
              }}
              onkeydown={(e) => {
                if ((e.key === 'Enter' || e.key === ' ') && e.target === e.currentTarget) {
                  e.preventDefault();
                  if (!templateBusy && canWriteTabletop && !isEditing) {
                    void handleApplyTemplate(tpl);
                  }
                }
              }}
            >
              {#snippet start()}
                <div class="template-thumb" aria-hidden="true">
                  {#if thumbUrl}
                    <img class="template-thumb-img" src={thumbUrl} alt="" />
                  {:else}
                    <Icon>dashboard</Icon>
                  {/if}
                </div>
              {/snippet}
              {#if isEditing}
                <input
                  bind:this={templateRenameInputEl}
                  type="text"
                  class="template-rename-input"
                  aria-label="テンプレート名を変更"
                  bind:value={editingTemplateDraft}
                  onclick={(e) => e.stopPropagation()}
                  onblur={() => void commitTemplateRename(tpl)}
                  onkeydown={(e) => handleTemplateRenameKeydown(e, tpl)}
                />
              {:else if tpl.canWrite}
                <button
                  type="button"
                  class="template-name-btn"
                  title="クリックして名前を変更"
                  onclick={(e) => startRenamingTemplate(e, tpl)}
                >
                  <span class="template-item-name">{tpl.name}</span>
                </button>
              {:else}
                <span class="template-item-name">{tpl.name}</span>
              {/if}
              {#snippet end()}
                <div class="template-row-actions">
                  {#if tpl.canWrite}
                    <IconButton
                      variant="text"
                      size="s"
                      aria-label={`${tpl.name} を上書き保存`}
                      disabled={templateBusy}
                      onclick={(e) => {
                        e.stopPropagation();
                        void handleOverwriteTemplate(tpl);
                      }}
                    >
                      <Icon>save</Icon>
                    </IconButton>
                  {/if}
                  {#if tpl.canDelete}
                    <IconButton
                      variant="text"
                      size="s"
                      class="alht-destructive-icon-btn"
                      aria-label={`${tpl.name} を削除`}
                      disabled={templateBusy}
                      onclick={(e) => {
                        e.stopPropagation();
                        void handleDeleteTemplate(tpl);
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
      </div>
    {/if}

    {#if store.canWriteRoom}
      <div class="templates-footer">
        <IconButton
          variant="tonal"
          size="s"
          aria-label="現在の盤面をテンプレート保存"
          disabled={templateBusy || !store.activeScene}
          onclick={() => void handleCreateTemplate()}
        >
          <Icon>add</Icon>
        </IconButton>
      </div>
    {/if}
  </div>
</AdaptiveMenu>

<AdaptiveMenu
  bind:open={accountOpen}
  anchor={accountAnchorEl}
  {portrait}
  headline="アカウント"
  placement="bottom-end"
  options={{ offset: 6, estimatedWidth: 220, estimatedHeight: 180 }}
  role="menu"
  ariaLabel="アカウント"
  class="scene-popover scene-account-popover"
>
  {#if store.currentUser}
    <div class="account-profile-header">
      <span class="account-dispname">{store.currentUser.dispname}</span>
      <span class="account-username">@{store.currentUser.username}</span>
    </div>
    <Divider />
    <MenuItem
      onclick={() => {
        accountOpen = false;
        onOpenAccountSettings?.();
      }}
    >
      {#snippet start()}
        <Icon>manage_accounts</Icon>
      {/snippet}
      アカウント設定
    </MenuItem>
    <MenuItem onclick={handleSignOut}>
      {#snippet start()}
        <Icon>logout</Icon>
      {/snippet}
      ログアウト
    </MenuItem>
  {:else}
    <MenuItem
      onclick={() => {
        accountOpen = false;
        onSignIn?.();
      }}
    >
      {#snippet start()}
        <Icon>login</Icon>
      {/snippet}
      サインイン
    </MenuItem>
  {/if}
</AdaptiveMenu>

<style>
  .scene-island-group {
    position: relative;
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .scene-main-pill {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    padding: 0.25rem 0.375rem;
  }

  .account-avatar {
    width: 1.5rem;
    height: 1.5rem;
    border-radius: var(--np-shape-corner-full);
    display: inline-flex;
  }

  :global(.scene-popover) {
    --np-menu-min-width: 14rem;
    --np-menu-max-width: 18rem;
  }

  :global(.scene-templates-popover) {
    width: 21rem;
    min-width: 18.5rem;
    max-width: min(22rem, calc(100vw - 1.5rem));
  }

  :global(.scene-account-popover) {
    --np-menu-min-width: 13.5rem;
    --np-menu-max-width: 17rem;
  }

  .scene-templates-panel {
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
    padding: 0.375rem 0.625rem 0.5rem;
    width: 100%;
    box-sizing: border-box;
  }

  .templates-empty {
    margin: 0.375rem 0.375rem 0.25rem;
    font-size: 0.8125rem;
    line-height: 1.45;
    color: var(--np-color-on-surface-variant);
  }

  .templates-list-scroll {
    max-height: 18rem;
    overflow-y: auto;
    margin-inline: -0.25rem;
    padding-inline: 0.25rem;
  }

  :global(.templates-list) {
    padding-block: 0;
  }

  :global(.template-list-item) {
    cursor: pointer;
    border-radius: var(--np-shape-corner-medium);
    --np-list-item-leading-space: 0.5rem;
    --np-list-item-trailing-space: 0.25rem;
    transition: background-color var(--np-motion-expressive-fast-effects, 150ms ease);
  }

  :global(.template-list-item:hover) {
    background-color: color-mix(in srgb, var(--np-color-on-surface) 8%, transparent);
  }

  .template-thumb {
    position: relative;
    width: 2.75rem;
    height: 2rem;
    border-radius: var(--np-shape-corner-small);
    overflow: hidden;
    background-color: var(--np-color-surface-container-low);
    color: var(--np-color-on-surface-variant);
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    border: 1px solid var(--np-color-outline-variant);
  }

  .template-thumb-img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .template-name-btn {
    display: inline-flex;
    align-items: center;
    max-width: 100%;
    margin: 0;
    padding: 0.0625rem 0.25rem;
    margin-left: -0.25rem;
    border: none;
    border-radius: var(--np-shape-corner-extra-small);
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: text;
    transition: background-color var(--np-motion-expressive-fast-effects, 150ms ease);
  }

  .template-name-btn:hover {
    background-color: color-mix(in srgb, var(--np-color-primary) 12%, transparent);
  }

  .template-item-name {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
  }

  .template-rename-input {
    width: 100%;
    min-width: 0;
    padding: 0.125rem 0.375rem;
    border: 1px solid var(--np-color-primary);
    border-radius: var(--np-shape-corner-extra-small);
    background-color: var(--np-color-surface-container-lowest);
    color: var(--np-color-on-surface);
    font: inherit;
    font-size: 0.9375rem;
    font-weight: 500;
    outline: none;
    box-sizing: border-box;
  }

  .template-row-actions {
    display: inline-flex;
    align-items: center;
    gap: 0.125rem;
    flex-shrink: 0;
  }

  .templates-footer {
    display: flex;
    justify-content: flex-end;
    padding-top: 0.25rem;
  }

  .account-profile-header {
    display: flex;
    flex-direction: column;
    padding: 0.5rem 1rem;
    gap: 0.125rem;
  }

  .account-dispname {
    font-size: 0.9375rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .account-username {
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
  }
</style>
