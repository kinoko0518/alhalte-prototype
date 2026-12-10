<script lang="ts">
  import {
    Button,
    ButtonGroup,
    Divider,
    IconButton,
    Menu,
    MenuItem,
    Sheet,
    Slider,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../lib/api';
  import type { RoomStore } from '../../lib/roomStore.svelte';
  import type { BackgroundImage } from '../../lib/types';
  import {
    applyMenuPosition,
    getMenuPositionStyle,
    type MenuPositionOptions,
  } from '../../utils/menuPosition';
  import SceneMetroPopover from './SceneMetroPopover.svelte';

  export interface BackgroundPresetOption {
    id: string;
    label: string;
    mimetype: string;
    tin: string;
    size?: { x: number; y: number };
  }

  type PanelKind = 'bgm' | 'account';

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
    onSignIn?: () => void;
    onSignOut?: () => void | Promise<void>;
  }

  let {
    store,
    api,
    resolveAssetUrl,
    isPortrait,
    bgmVolume = $bindable(70),
    bgmMuted = $bindable(false),
    backgroundPresets: _backgroundPresets = [],
    onOpenRoomSettings,
    onOpenMetro,
    onOpenSceneSplit,
    onOpenAssetPicker,
    onSelectBackground: _onSelectBackground,
    onStopBgm,
    onSignIn,
    onSignOut,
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

  let activePanel = $state<PanelKind | null>(null);
  let popoverOpen = $state(false);
  let menuEl = $state<HTMLDivElement | undefined>(undefined);
  let menuStyle = $state('');

  let bgmAnchorEl = $state<HTMLElement | undefined>(undefined);
  let accountAnchorEl = $state<HTMLElement | undefined>(undefined);
  let wasOpenSameOnDown = false;

  const currentAnchor = $derived.by<HTMLElement | undefined>(() => {
    switch (activePanel) {
      case 'bgm':
        return bgmAnchorEl;
      case 'account':
        return accountAnchorEl;
      default:
        return undefined;
    }
  });

  function getOptionsForPanel(kind: PanelKind | null): MenuPositionOptions {
    return {
      placement: 'bottom-end',
      offset: 6,
      estimatedWidth: kind === 'bgm' ? 260 : 220,
      estimatedHeight: 200,
    };
  }

  const menuOptions = $derived<MenuPositionOptions>(getOptionsForPanel(activePanel));

  $effect(() => {
    if (!portrait && popoverOpen && currentAnchor) {
      menuStyle = getMenuPositionStyle(currentAnchor, menuOptions);
    }
  });

  $effect(() => {
    if (!portrait && popoverOpen && menuEl && currentAnchor) {
      let cleanup = applyMenuPosition(menuEl, currentAnchor, menuOptions);
      const raf = requestAnimationFrame(() => {
        if (popoverOpen && menuEl && currentAnchor) {
          cleanup();
          cleanup = applyMenuPosition(menuEl, currentAnchor, menuOptions);
        }
      });
      return () => {
        cancelAnimationFrame(raf);
        cleanup();
      };
    }
  });

  function handleMetroPointerDown(): void {
    wasMetroOpenOnDown = metroOpen;
  }

  function handleMetroClick(): void {
    popoverOpen = false;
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
    wasOpenSameOnDown = popoverOpen && activePanel === kind;
  }

  function togglePanel(kind: PanelKind): void {
    metroOpen = false;
    if (wasOpenSameOnDown) {
      wasOpenSameOnDown = false;
      popoverOpen = false;
      return;
    }
    wasOpenSameOnDown = false;
    activePanel = kind;
    const targetAnchor = kind === 'bgm' ? bgmAnchorEl : accountAnchorEl;
    if (!portrait && targetAnchor) {
      menuStyle = getMenuPositionStyle(targetAnchor, getOptionsForPanel(kind));
    }
    popoverOpen = true;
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

  async function handleSignOut(): Promise<void> {
    popoverOpen = false;
    if (onSignOut) {
      await onSignOut();
    } else if (api) {
      await api.logout();
    }
  }

  const explicitSceneName = $derived(store.activeScene?.name?.trim() ?? '');
  const ownerScenePillLabel = $derived(
    explicitSceneName || store.roomName.trim() || '部屋設定',
  );
  const guestScenePillLabel = $derived(
    explicitSceneName || store.roomName.trim(),
  );

  const trackName = $derived.by(() => {
    const track = store.activeBgms[0];
    if (!track) return '再生中のBGMなし';
    return track.name || `${track.tin.slice(0, 12)}...`;
  });

  const panelHeadline = $derived.by(() => {
    switch (activePanel) {
      case 'bgm':
        return 'BGM コントロール';
      case 'account':
        return 'アカウント';
      default:
        return '';
    }
  });
</script>

<aside class="scene-island-group" aria-label="シーン・ルーム操作">
  <!-- Detached active scene name pill -->
  {#if store.isRoomOwner || guestScenePillLabel}
    <div
      class={['scene-name-pill', store.isRoomOwner && 'scene-name-pill-owner']}
      aria-label="現在のシーン"
    >
      {#if store.isRoomOwner}
        <Button
          variant="text"
          size="s"
          shape="round"
          onclick={() => onOpenRoomSettings?.()}
        >
          {#snippet start()}
            <Icon>tune</Icon>
          {/snippet}
          {ownerScenePillLabel}
        </Button>
      {:else}
        <span class="scene-name-text">{guestScenePillLabel}</span>
      {/if}
    </div>
  {/if}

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

    <IconButton
      variant="text"
      size="s"
      aria-label="背景画像"
      onclick={() => {
        metroOpen = false;
        popoverOpen = false;
        onOpenAssetPicker?.('image');
      }}
    >
      <Icon>image</Icon>
    </IconButton>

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

{#snippet panelBody()}
  {#if activePanel === 'bgm'}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="scene-bgm-panel" onkeydown={(e) => e.stopPropagation()}>
      <ButtonGroup variant="connected" size="s">
        <IconButton
          variant="tonal"
          aria-label="音声アセットを選択"
          disabled={!store.canWriteRoom}
          onclick={() => {
            popoverOpen = false;
            onOpenAssetPicker?.('audio');
          }}
        >
          <Icon>attach_file</Icon>
        </IconButton>

        <IconButton
          variant="tonal"
          aria-label="BGMを停止"
          disabled={!store.canWriteRoom || store.activeBgms.length === 0}
          onclick={handleStopBgm}
        >
          <Icon>stop</Icon>
        </IconButton>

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
  {:else if activePanel === 'account'}
    {#if store.currentUser}
      <div class="account-profile-header">
        <span class="account-dispname">{store.currentUser.dispname}</span>
        <span class="account-username">@{store.currentUser.username}</span>
      </div>
      <Divider />
      <MenuItem onclick={handleSignOut}>
        {#snippet start()}
          <Icon>logout</Icon>
        {/snippet}
        ログアウト
      </MenuItem>
    {:else}
      <MenuItem
        onclick={() => {
          popoverOpen = false;
          onSignIn?.();
        }}
      >
        {#snippet start()}
          <Icon>login</Icon>
        {/snippet}
        サインイン
      </MenuItem>
    {/if}
  {/if}
{/snippet}

{#if !portrait}
  <Menu
    bind:open={popoverOpen}
    bind:element={menuEl}
    anchor={currentAnchor}
    class="scene-popover"
    style={menuStyle || undefined}
  >
    {@render panelBody()}
  </Menu>
{:else}
  <Sheet bind:open={popoverOpen} placement="bottom" headline={panelHeadline}>
    {@render panelBody()}
  </Sheet>
{/if}

<style>
  .scene-island-group {
    position: relative;
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .scene-name-pill {
    display: inline-flex;
    align-items: center;
    background-color: var(--np-color-surface-container-high);
    color: var(--np-color-on-surface);
    border-radius: var(--np-shape-corner-full);
    box-shadow: var(--np-elevation-2);
    min-height: 2.75rem;
    max-width: 14rem;
    overflow: hidden;
  }

  .scene-name-pill:not(.scene-name-pill-owner) {
    padding: 0 1rem;
    user-select: none;
  }

  .scene-name-text {
    font-size: 0.875rem;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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

  .scene-bgm-panel {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 0.5rem 1rem;
    min-width: 14.5rem;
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
