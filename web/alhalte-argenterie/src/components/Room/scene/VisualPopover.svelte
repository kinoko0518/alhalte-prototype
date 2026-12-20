<script lang="ts">
  import { Card, Divider, Switch, TextField } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { RoomStore } from '../../../lib/roomStore.svelte';
  import type { BackgroundImage } from '../../../lib/types';
  import AdaptiveMenu from '../../ui/AdaptiveMenu.svelte';

  interface Props {
    open?: boolean;
    anchor?: HTMLElement;
    portrait: boolean;
    store: RoomStore;
    canPickSceneAsset: boolean;
    canWriteTabletop: boolean;
    resolveUrl: (tinOrUrl: string | undefined) => string;
    onOpenAssetPicker?: (kind: 'audio' | 'foreground' | 'background') => void;
  }

  let {
    open = $bindable(false),
    anchor,
    portrait,
    store,
    canPickSceneAsset,
    canWriteTabletop,
    resolveUrl,
    onOpenAssetPicker,
  }: Props = $props();

  let bgiWidthInput = $state<string | number | null>('1920');
  let bgiHeightInput = $state<string | number | null>('1080');
  let bgiKeepAspect = $state(true);
  let bgiAspectRatio = $state(1920 / 1080);
  let bgiSaveTimer: ReturnType<typeof setTimeout> | null = null;

  function syncBgiInputsFromStore(bgi: BackgroundImage | undefined): void {
    const w = Math.max(1, Math.round(bgi?.size.x ?? 1920));
    const h = Math.max(1, Math.round(bgi?.size.y ?? 1080));
    bgiWidthInput = String(w);
    bgiHeightInput = String(h);
    bgiAspectRatio = w > 0 && h > 0 ? w / h : 16 / 9;
  }

  let prevOpen = false;
  $effect(() => {
    if (open && !prevOpen) {
      bgiKeepAspect = true;
    }
    prevOpen = open;
  });

  $effect(() => {
    const bgi = store.activeBgi;
    if (open) {
      syncBgiInputsFromStore(bgi);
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
    if (store.activeScene) {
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
    if (store.activeScene) {
      await store.setBgi(store.activeScene.manifestId, null);
    }
  }

  async function handleClearBg(event: MouseEvent): Promise<void> {
    event.stopPropagation();
    if (!canWriteTabletop || !store.activeScene) return;
    await store.setBg(store.activeScene.manifestId, null);
  }
</script>

<AdaptiveMenu
  bind:open
  {anchor}
  {portrait}
  headline="前景・背景"
  placement="bottom-end"
  options={{ offset: 6, estimatedWidth: 280, estimatedHeight: 460 }}
  role="dialog"
  ariaLabel="前景・背景"
  class="scene-popover scene-bgi-popover"
>
  {@const activeBgi = store.activeBgi}
  {@const bgiUrl = resolveUrl(activeBgi?.tin)}
  {@const activeBg = store.activeBg}
  {@const bgUrl = resolveUrl(activeBg?.tin)}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="scene-bgi-panel" onkeydown={(e) => e.stopPropagation()}>
    <span class="bgi-section-label">前景</span>
    <div class="bgi-preview-wrapper">
      <Card
        variant="outlined"
        class="bgi-preview-card alht-media-card"
        aria-label="前景画像を選択"
        onclick={() => {
          if (!canPickSceneAsset) return;
          open = false;
          onOpenAssetPicker?.('foreground');
        }}
      >
        {#if bgiUrl}
          <img class="bgi-preview-img" src={bgiUrl} alt="現在の前景画像" />
        {:else}
          <div class="bgi-preview-placeholder">
            <Icon>add_photo_alternate</Icon>
            <span>前景画像を選択</span>
          </div>
        {/if}
      </Card>
      {#if activeBgi && canWriteTabletop}
        <button
          type="button"
          class="corner-clear-badge"
          aria-label="前景画像を削除"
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

    <Divider />

    <div class="bgi-section-header">
      <span class="bgi-section-label">背景</span>
      {#if !activeBg}
        <span class="bgi-section-hint">未設定時は前景を使用</span>
      {/if}
    </div>
    <div class="bgi-preview-wrapper">
      <Card
        variant="outlined"
        class="bgi-preview-card alht-media-card"
        aria-label="背景画像を選択"
        onclick={() => {
          if (!canPickSceneAsset) return;
          open = false;
          onOpenAssetPicker?.('background');
        }}
      >
        {#if bgUrl}
          <img class="bgi-preview-img bgi-preview-img-blurred" src={bgUrl} alt="現在の背景画像" />
        {:else if bgiUrl}
          <img class="bgi-preview-img bgi-preview-img-blurred" src={bgiUrl} alt="前景を背景として使用中" />
          <div class="alht-card-scrim-overlay">
            <span class="alht-card-scrim-title bgi-fallback-caption">前景を使用中</span>
          </div>
        {:else}
          <div class="bgi-preview-placeholder">
            <Icon>blur_on</Icon>
            <span>背景画像を選択</span>
          </div>
        {/if}
      </Card>
      {#if activeBg && canWriteTabletop}
        <button
          type="button"
          class="corner-clear-badge"
          aria-label="背景画像をリセット"
          onclick={(e) => void handleClearBg(e)}
        >
          <Icon>close</Icon>
        </button>
      {/if}
    </div>
  </div>
</AdaptiveMenu>

<style>
  :global(.scene-bgi-popover) {
    width: 17.5rem;
    min-width: 17.5rem;
    max-width: min(17.5rem, calc(100vw - 1.5rem));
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
    cursor: pointer;
    border-radius: var(--np-shape-corner-medium);
    --np-outlined-card-container-shape: var(--np-shape-corner-medium);
  }

  .bgi-section-header {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 0.5rem;
  }

  .bgi-section-label {
    font-size: 0.8125rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .bgi-section-hint {
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
  }

  .bgi-preview-img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .bgi-preview-img-blurred {
    filter: blur(4px);
    transform: scale(1.06);
  }

  .bgi-fallback-caption {
    font-size: 0.75rem;
    font-weight: 500;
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
</style>
