<script lang="ts">
  import { tick } from 'svelte';
  import {
    ButtonGroup,
    Card,
    Divider,
    IconButton,
    List,
    ListItem,
    MenuItem,
    Slider,
    Switch,
    TextField,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../lib/api';
  import type { RoomStore } from '../../lib/roomStore.svelte';
  import type { BackgroundImage, TabletopTemplateView } from '../../lib/types';
  import { usePortrait } from '../../utils/viewport.svelte';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';
  import SceneMetroPopover from './SceneMetroPopover.svelte';

  export interface BackgroundPresetOption {
    id: string;
    label: string;
    mimetype: string;
    tin: string;
    size?: { x: number; y: number };
  }

  type PanelKind = 'bgm' | 'bgi' | 'templates' | 'account';

  interface Props {
    store: RoomStore;
    api?: AlhalteApi;
    resolveAssetUrl?: (tinOrUrl: string) => string;
    isPortrait?: boolean;
    bgmVolume?: number;
    bgmMuted?: boolean;
    backgroundPresets?: BackgroundPresetOption[];
    onOpenRoomSettings?: () => void;
    onOpenMetro?: () => void;
    onOpenSceneSplit?: () => void;
    onOpenAssetPicker?: (kind: 'audio' | 'image') => void;
    onSelectBackground?: (bgi: BackgroundImage | null) => void | Promise<void>;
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
    backgroundPresets: _backgroundPresets = [],
    onOpenRoomSettings: _onOpenRoomSettings,
    onOpenMetro,
    onOpenSceneSplit,
    onOpenAssetPicker,
    onSelectBackground,
    onStopBgm,
    onOpenAccountSettings,
    onSignIn,
    onSignOut,
    onFeedback,
  }: Props = $props();

  const portraitState = usePortrait(() => isPortrait);
  const portrait = $derived(portraitState.current);

  function resolveUrl(tinOrUrl: string | undefined): string {
    if (!tinOrUrl) return '';
    if (
      tinOrUrl.startsWith('http://') ||
      tinOrUrl.startsWith('https://') ||
      tinOrUrl.startsWith('/') ||
      tinOrUrl.startsWith('data:') ||
      tinOrUrl.startsWith('blob:')
    ) {
      return tinOrUrl;
    }
    if (resolveAssetUrl) return resolveAssetUrl(tinOrUrl);
    if (api) return api.downloadUrl(tinOrUrl);
    return `/cellar/${encodeURIComponent(tinOrUrl)}/download`;
  }

  let metroOpen = $state(false);
  let metroAnchorEl = $state<HTMLElement | undefined>(undefined);
  let wasMetroOpenOnDown = false;

  let bgmOpen = $state(false);
  let bgmMounted = $state(false);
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

  // Background image editor state
  let bgiWidthInput = $state<string | number | null>('1920');
  let bgiHeightInput = $state<string | number | null>('1080');
  let bgiKeepAspect = $state(true);
  let bgiAspectRatio = $state(1920 / 1080);
  let bgiSaveTimer: ReturnType<typeof setTimeout> | null = null;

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
    closeAllPanels('metro');
    if (onOpenMetro) {
      wasMetroOpenOnDown = false;
      metroOpen = false;
      onOpenMetro();
      return;
    }
    if (wasMetroOpenOnDown) {
      wasMetroOpenOnDown = false;
      metroOpen = false;
      return;
    }
    wasMetroOpenOnDown = false;
    metroOpen = true;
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

  async function handleStopBgm(): Promise<void> {
    if (onStopBgm) {
      await onStopBgm();
      return;
    }
    if (store.activeScene && store.canWriteRoom) {
      await store.setBgm(store.activeScene.manifestId, []);
    }
  }

  function syncBgiInputsFromStore(bgi: BackgroundImage | undefined): void {
    const w = Math.max(1, Math.round(bgi?.size.x ?? 1920));
    const h = Math.max(1, Math.round(bgi?.size.y ?? 1080));
    bgiWidthInput = String(w);
    bgiHeightInput = String(h);
    bgiAspectRatio = w > 0 && h > 0 ? w / h : 16 / 9;
  }

  $effect(() => {
    if (bgmOpen && !bgmMounted) {
      bgmMounted = true;
    }
  });

  $effect(() => {
    const bgi = store.activeBgi;
    if (bgiOpen) {
      syncBgiInputsFromStore(bgi);
    }
  });

  $effect(() => {
    if (!templatesOpen && editingTemplateId !== null) {
      editingTemplateId = null;
    }
  });

  $effect(() => {
    return () => {
      if (bgiSaveTimer !== null) {
        clearTimeout(bgiSaveTimer);
        bgiSaveTimer = null;
      }
    };
  });

  let prevBgiKeepAspect = true;
  $effect(() => {
    if (bgiKeepAspect && !prevBgiKeepAspect) {
      const w = Number(String(bgiWidthInput ?? '').trim());
      const h = Number(String(bgiHeightInput ?? '').trim());
      if (Number.isFinite(w) && Number.isFinite(h) && w > 0 && h > 0) {
        bgiAspectRatio = w / h;
      }
    }
    prevBgiKeepAspect = bgiKeepAspect;
  });

  async function commitBgiSize(): Promise<void> {
    if (bgiSaveTimer !== null) {
      clearTimeout(bgiSaveTimer);
      bgiSaveTimer = null;
    }
    const current = store.activeBgi;
    if (!current || !canWriteTabletop) return;
    const rawW = Number(String(bgiWidthInput ?? '').trim());
    const rawH = Number(String(bgiHeightInput ?? '').trim());
    const nextW =
      Number.isFinite(rawW) && rawW > 0 ? Math.max(1, Math.round(rawW)) : current.size.x;
    const nextH =
      Number.isFinite(rawH) && rawH > 0 ? Math.max(1, Math.round(rawH)) : current.size.y;
    if (nextW === current.size.x && nextH === current.size.y) return;
    const nextBgi: BackgroundImage = {
      mimetype: current.mimetype,
      tin: current.tin,
      size: { x: nextW, y: nextH },
    };
    if (onSelectBackground) {
      await onSelectBackground(nextBgi);
    } else if (store.activeScene) {
      await store.setBgi(store.activeScene.manifestId, nextBgi);
    }
  }

  function scheduleBgiSizeCommit(): void {
    if (bgiSaveTimer !== null) clearTimeout(bgiSaveTimer);
    bgiSaveTimer = setTimeout(() => {
      bgiSaveTimer = null;
      void commitBgiSize();
    }, 250);
  }

  function handleBgiHeightInput(): void {
    if (bgiKeepAspect && bgiAspectRatio > 0) {
      const h = Number(String(bgiHeightInput ?? '').trim());
      if (Number.isFinite(h) && h > 0) {
        bgiWidthInput = String(Math.max(1, Math.round(h * bgiAspectRatio)));
      }
    }
    scheduleBgiSizeCommit();
  }

  function handleBgiWidthInput(): void {
    if (bgiKeepAspect && bgiAspectRatio > 0) {
      const w = Number(String(bgiWidthInput ?? '').trim());
      if (Number.isFinite(w) && w > 0) {
        bgiHeightInput = String(Math.max(1, Math.round(w / bgiAspectRatio)));
      }
    }
    scheduleBgiSizeCommit();
  }

  async function handleClearBgi(event: MouseEvent): Promise<void> {
    event.stopPropagation();
    if (!canWriteTabletop) return;
    if (bgiSaveTimer !== null) {
      clearTimeout(bgiSaveTimer);
      bgiSaveTimer = null;
    }
    if (onSelectBackground) {
      await onSelectBackground(null);
    } else if (store.activeScene) {
      await store.setBgi(store.activeScene.manifestId, null);
    }
  }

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
    if (tpl.bgi) parts.push('背景');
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
    if (templateBusy || !tpl.canDelete) return;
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
  <div class="scene-main-pill">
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
        aria-label="背景画像"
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
      {#if store.currentUser?.icon}
        <img
          class="account-avatar"
          src={resolveUrl(store.currentUser.icon)}
          alt={store.currentUser.dispname}
        />
      {:else}
        <Icon>account_circle</Icon>
      {/if}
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

<AdaptiveMenu
  bind:open={bgmOpen}
  anchor={bgmAnchorEl}
  {portrait}
  headline="BGM コントロール"
  placement="bottom-end"
  options={{ offset: 6, estimatedWidth: 280, estimatedHeight: 190 }}
  role="dialog"
  ariaLabel="BGM コントロール"
  class="scene-popover scene-bgm-popover"
>
  {#if bgmMounted}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="scene-bgm-panel" onkeydown={(e) => e.stopPropagation()}>
      <ButtonGroup variant="connected" size="s">
        {#if canPickSceneAsset}
          <IconButton
            variant="tonal"
            aria-label="音声アセットを選択"
            onclick={() => {
              bgmOpen = false;
              onOpenAssetPicker?.('audio');
            }}
          >
            <Icon>attach_file</Icon>
          </IconButton>
        {/if}

        {#if canWriteTabletop}
          <IconButton
            variant="tonal"
            aria-label="BGMを停止"
            disabled={store.activeBgms.length === 0}
            onclick={handleStopBgm}
          >
            <Icon>stop</Icon>
          </IconButton>
        {/if}

        <IconButton
          variant="tonal"
          toggle
          selected={bgmMuted}
          aria-label={bgmMuted ? 'ミュート解除' : 'ミュート'}
          onclick={() => {
            bgmMuted = !bgmMuted;
          }}
        >
          <Icon>{bgmMuted ? 'volume_off' : 'volume_up'}</Icon>
        </IconButton>
      </ButtonGroup>

      <div class="bgm-slider-row">
        <Slider
          bind:value={bgmVolume}
          min={0}
          max={100}
          step={1}
          size="xs"
          labeled
          aria-label="BGM音量"
        />
      </div>

      <div class="bgm-track-line" title={trackName}>
        ♪ {trackName}
      </div>
    </div>
  {/if}
</AdaptiveMenu>

<AdaptiveMenu
  bind:open={bgiOpen}
  anchor={bgiAnchorEl}
  {portrait}
  headline="背景画像"
  placement="bottom-end"
  options={{ offset: 6, estimatedWidth: 280, estimatedHeight: 280 }}
  role="dialog"
  ariaLabel="背景画像"
  class="scene-popover scene-bgi-popover"
>
  {@const activeBgi = store.activeBgi}
  {@const bgiUrl = resolveUrl(activeBgi?.tin)}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="scene-bgi-panel" onkeydown={(e) => e.stopPropagation()}>
    <div class="bgi-preview-wrapper">
      <Card
        variant="outlined"
        class="bgi-preview-card"
        aria-label="背景画像を選択"
        onclick={() => {
          if (!canPickSceneAsset) return;
          bgiOpen = false;
          onOpenAssetPicker?.('image');
        }}
      >
        {#if bgiUrl}
          <img class="bgi-preview-img" src={bgiUrl} alt="現在の背景画像" />
        {:else}
          <div class="bgi-preview-placeholder">
            <Icon>add_photo_alternate</Icon>
            <span>背景画像を選択</span>
          </div>
        {/if}
      </Card>
      {#if activeBgi && canWriteTabletop}
        <button
          type="button"
          class="corner-clear-badge"
          aria-label="背景画像を削除"
          onclick={(e) => void handleClearBgi(e)}
        >
          <Icon>close</Icon>
        </button>
      {/if}
    </div>

    <div class="bgi-size-row">
      <TextField
        type="number"
        label="横幅"
        variant="outlined"
        min={1}
        step={1}
        disabled={!activeBgi || !canWriteTabletop}
        bind:value={bgiWidthInput}
        oninput={handleBgiWidthInput}
        onchange={() => void commitBgiSize()}
      />
      <TextField
        type="number"
        label="縦幅"
        variant="outlined"
        min={1}
        step={1}
        disabled={!activeBgi || !canWriteTabletop}
        bind:value={bgiHeightInput}
        oninput={handleBgiHeightInput}
        onchange={() => void commitBgiSize()}
      />
    </div>

    <div class="bgi-aspect-row">
      <span class="bgi-aspect-label">縦横比を固定</span>
      <Switch
        bind:selected={bgiKeepAspect}
        icons="selected"
        disabled={!activeBgi || !canWriteTabletop}
        aria-label="縦横比を固定"
      />
    </div>
  </div>
</AdaptiveMenu>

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
            {@const thumbUrl = resolveUrl(tpl.bgi?.tin)}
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
              {:else if tpl.canDelete}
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
                      class="template-delete-btn"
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
    background-color: var(--np-color-surface-container-high);
    color: var(--np-color-on-surface);
    border-radius: var(--np-shape-corner-full);
    box-shadow: var(--np-elevation-2);
  }

  .account-avatar {
    width: 1.5rem;
    height: 1.5rem;
    border-radius: var(--np-shape-corner-full);
    object-fit: cover;
    display: block;
  }

  :global(.scene-popover) {
    --np-menu-min-width: 14rem;
    --np-menu-max-width: 18rem;
  }

  :global(.scene-bgm-popover) {
    width: 17.5rem;
    max-width: min(17.5rem, calc(100vw - 1.5rem));
  }

  :global(.scene-bgi-popover) {
    width: 17.5rem;
    min-width: 17.5rem;
    max-width: min(17.5rem, calc(100vw - 1.5rem));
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

  :global(.template-delete-btn) {
    --np-icon-button-icon-color: var(--np-color-error);
  }

  .templates-footer {
    display: flex;
    justify-content: flex-end;
    padding-top: 0.25rem;
  }

  .scene-bgm-panel {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 0.5rem 1rem;
    width: 100%;
    box-sizing: border-box;
  }

  .scene-bgi-panel {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 0.625rem 0.875rem 0.75rem;
    width: 100%;
    max-width: 17.5rem;
    margin-inline: auto;
    box-sizing: border-box;
  }

  .bgi-preview-wrapper {
    position: relative;
    width: 15.75rem;
    max-width: 100%;
    margin-inline: auto;
    display: flex;
  }

  :global(.bgi-preview-card) {
    position: relative;
    width: 100%;
    aspect-ratio: 16 / 9;
    padding: 0;
    overflow: hidden;
    cursor: pointer;
    border-radius: var(--np-shape-corner-medium);
    background-color: var(--np-color-surface-container-low);
    --np-outlined-card-container-shape: var(--np-shape-corner-medium);
    --np-outlined-card-container-color: var(--np-color-surface-container-low);
  }

  :global(.bgi-preview-card .np-card-content) {
    position: relative;
    margin: 0;
    padding: 0;
    width: 100%;
    height: 100%;
    min-width: 0;
    overflow: hidden;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .bgi-preview-img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .bgi-preview-placeholder {
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.25rem;
    color: var(--np-color-on-surface-variant);
    font-size: 0.8125rem;
  }

  .corner-clear-badge {
    position: absolute;
    top: 0;
    right: 0;
    transform: translate(35%, -35%);
    z-index: 2;
    width: 1.5rem;
    height: 1.5rem;
    padding: 0;
    border-radius: var(--np-shape-corner-full);
    border: 2px solid var(--np-color-surface-container-high);
    background: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.22);
    transition:
      background-color var(--np-motion-expressive-fast-effects, 150ms ease),
      transform var(--np-motion-expressive-fast-spatial, 180ms ease);
  }

  .corner-clear-badge:hover {
    background: var(--np-color-error-container);
    color: var(--np-color-on-error-container);
    transform: translate(35%, -35%) scale(1.08);
  }

  .corner-clear-badge :global(.np-icon) {
    font-size: 0.9375rem;
    width: 0.9375rem;
    height: 0.9375rem;
  }

  .bgi-size-row {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.5rem;
  }

  .bgi-aspect-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }

  .bgi-aspect-label {
    font-size: 0.875rem;
    color: var(--np-color-on-surface);
  }

  .bgm-slider-row {
    padding-inline: 0.25rem;
  }

  .bgm-track-line {
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
