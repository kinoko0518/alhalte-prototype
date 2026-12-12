<script lang="ts">
  import { Button, Card, Dialog, Sheet, Switch, TextField } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../lib/api';
  import { resolveAssetUrl as resolveTinOrUrl } from '../../lib/resolvers';
  import type { FieldItemBase, FieldPanelItem, FieldPieceItem } from '../../lib/types';
  import { fitSizeToLongEdge, loadImageNaturalSize } from '../../utils/image';
  import { usePortrait } from '../../utils/viewport.svelte';
  import AssetPickerModal from './AssetPickerModal.svelte';

  export interface FieldItemEditSavePatch {
    size: { x: number; y: number };
    pos: { x: number; y: number; z: number };
    locked: boolean;
    tin?: string;
    mimetype?: string;
  }

  interface Props {
    open?: boolean;
    kind: 'panel' | 'piece';
    item: (FieldItemBase & Partial<FieldPanelItem & FieldPieceItem>) | null;
    label?: string;
    isPortrait?: boolean;
    api?: AlhalteApi;
    resolveAssetUrl?: (tinOrUrl: string) => string;
    canUseAssets?: boolean;
    onSave?: (patch: FieldItemEditSavePatch) => void | Promise<void>;
    onClose?: () => void;
  }

  let {
    open = $bindable(false),
    kind,
    item,
    label = '',
    isPortrait,
    api,
    resolveAssetUrl,
    canUseAssets = true,
    onSave,
    onClose,
  }: Props = $props();

  const portraitState = usePortrait(() => isPortrait);
  const portrait = $derived(portraitState.current);

  let widthInput = $state<string | number | null>('256');
  let heightInput = $state<string | number | null>('256');
  let zInput = $state<string | number | null>('0');
  let locked = $state(false);
  let keepAspect = $state(true);
  let aspectRatio = $state(1);

  let panelTin = $state('');
  let panelMimetype = $state('image/png');
  let assetPickerOpen = $state(false);
  let busy = $state(false);

  const previewUrl = $derived(
    kind === 'panel' ? resolveTinOrUrl(panelTin, api, resolveAssetUrl) : '',
  );
  const headline = $derived(
    label.trim() ? `${label.trim()} を編集` : kind === 'panel' ? 'パネルを編集' : '駒を編集',
  );

  function parsePositiveNumber(raw: string | number | null, fallback: number): number {
    const n = typeof raw === 'number' ? raw : Number(String(raw ?? '').trim());
    if (!Number.isFinite(n) || n <= 0) return fallback;
    return Math.max(1, Math.round(n));
  }

  function parseInteger(raw: string | number | null, fallback: number): number {
    const n = typeof raw === 'number' ? raw : Number(String(raw ?? '').trim());
    if (!Number.isFinite(n)) return fallback;
    return Math.round(n);
  }

  function populateFromItem(
    target: (FieldItemBase & Partial<FieldPanelItem & FieldPieceItem>) | null,
  ): void {
    if (!target) return;
    const defaultSize = kind === 'piece' ? 128 : 256;
    const w = Math.max(1, Math.round(target.size.x || defaultSize));
    const h = Math.max(1, Math.round(target.size.y || defaultSize));
    widthInput = String(w);
    heightInput = String(h);
    zInput = String(Math.round(target.pos.z ?? 0));
    locked = Boolean(target.locked);
    keepAspect = true;
    aspectRatio = w > 0 && h > 0 ? w / h : 1;
    panelTin = typeof target.tin === 'string' ? target.tin : '';
    panelMimetype =
      typeof target.mimetype === 'string' && target.mimetype ? target.mimetype : 'image/png';
    assetPickerOpen = false;
  }

  let wasOpen = false;
  $effect(() => {
    if (open && !wasOpen) {
      populateFromItem(item);
    }
    wasOpen = open;
  });

  function handleHeightInput(): void {
    if (!keepAspect || aspectRatio <= 0) return;
    const h = Number(String(heightInput ?? '').trim());
    if (Number.isFinite(h) && h > 0) {
      widthInput = String(Math.max(1, Math.round(h * aspectRatio)));
    }
  }

  function handleWidthInput(): void {
    if (!keepAspect || aspectRatio <= 0) return;
    const w = Number(String(widthInput ?? '').trim());
    if (Number.isFinite(w) && w > 0) {
      heightInput = String(Math.max(1, Math.round(w / aspectRatio)));
    }
  }

  let prevKeepAspect = true;
  $effect(() => {
    if (keepAspect && !prevKeepAspect) {
      const w = Number(String(widthInput ?? '').trim());
      const h = Number(String(heightInput ?? '').trim());
      if (Number.isFinite(w) && Number.isFinite(h) && w > 0 && h > 0) {
        aspectRatio = w / h;
      }
    }
    prevKeepAspect = keepAspect;
  });

  async function handleAssetSelected(tinId: string, mimeType: string): Promise<void> {
    assetPickerOpen = false;
    panelTin = tinId;
    if (mimeType) {
      panelMimetype = mimeType;
    }
    const url = resolveTinOrUrl(tinId, api, resolveAssetUrl);
    const natural = await loadImageNaturalSize(url);
    if (natural && natural.width > 0 && natural.height > 0) {
      aspectRatio = natural.width / natural.height;
      if (keepAspect) {
        const defaultSize = kind === 'piece' ? 128 : 256;
        const curW = parsePositiveNumber(widthInput, item?.size.x ?? defaultSize);
        const curH = parsePositiveNumber(heightInput, item?.size.y ?? defaultSize);
        const fitted = fitSizeToLongEdge(
          natural.width,
          natural.height,
          Math.max(curW, curH),
          { x: curW, y: curH },
        );
        widthInput = String(fitted.x);
        heightInput = String(fitted.y);
      }
    }
  }

  async function handleSave(): Promise<void> {
    if (!item || busy) return;
    busy = true;
    try {
      const nextW = parsePositiveNumber(widthInput, item.size.x);
      const nextH = parsePositiveNumber(heightInput, item.size.y);
      const nextZ = parseInteger(zInput, item.pos.z);
      const patch: FieldItemEditSavePatch = {
        size: { x: nextW, y: nextH },
        pos: { x: item.pos.x, y: item.pos.y, z: nextZ },
        locked,
        ...(kind === 'panel' ? { tin: panelTin, mimetype: panelMimetype } : {}),
      };
      await onSave?.(patch);
      open = false;
      onClose?.();
    } finally {
      busy = false;
    }
  }

  function handleCancel(): void {
    open = false;
    onClose?.();
  }
</script>

{#snippet formBody()}
  <form
    class="field-edit-form"
    onsubmit={(e) => {
      e.preventDefault();
      void handleSave();
    }}
  >
    <div class="field-edit-metrics-row">
      <TextField
        type="number"
        label="横幅"
        variant="outlined"
        min={1}
        step={1}
        bind:value={widthInput}
        disabled={busy}
        oninput={handleWidthInput}
      />
      <TextField
        type="number"
        label="縦幅"
        variant="outlined"
        min={1}
        step={1}
        bind:value={heightInput}
        disabled={busy}
        oninput={handleHeightInput}
      />
      <TextField
        type="number"
        label="重なり優先度"
        variant="outlined"
        step={1}
        bind:value={zInput}
        disabled={busy}
      />
    </div>

    {#if kind === 'panel'}
      <div class="field-edit-image-row">
        <span class="field-edit-row-label">画像</span>
        <div class="field-edit-image-controls">
          <Card
            variant="outlined"
            class="field-edit-preview-card"
            aria-label="パネル画像を選択"
            onclick={() => {
              if (canUseAssets && api && !busy) assetPickerOpen = true;
            }}
          >
            {#if previewUrl}
              <img class="field-edit-preview-img" src={previewUrl} alt="パネル画像プレビュー" />
            {:else}
              <div class="field-edit-preview-placeholder">
                <Icon>image</Icon>
              </div>
            {/if}
          </Card>
          {#if canUseAssets && api}
            <Button
              type="button"
              variant="outlined"
              disabled={busy}
              onclick={() => {
                assetPickerOpen = true;
              }}
            >
              {#snippet start()}
                <Icon>add_photo_alternate</Icon>
              {/snippet}
              画像を選択
            </Button>
          {/if}
        </div>
      </div>
    {/if}

    <div class="field-edit-switch-row">
      <span class="field-edit-switch-label">配置を固定</span>
      <Switch
        bind:selected={locked}
        icons="selected"
        disabled={busy}
        aria-label="配置を固定"
      />
    </div>

    <div class="field-edit-switch-row">
      <span class="field-edit-switch-label">縦横比を固定</span>
      <Switch
        bind:selected={keepAspect}
        icons="selected"
        disabled={busy}
        aria-label="縦横比を固定"
      />
    </div>

    {#if portrait}
      <div class="field-edit-sheet-actions">
        <Button type="button" variant="text" disabled={busy} onclick={handleCancel}>
          キャンセル
        </Button>
        <Button type="submit" variant="filled" disabled={busy}>
          保存
        </Button>
      </div>
    {/if}
  </form>
{/snippet}

{#if portrait}
  <Sheet
    bind:open
    placement="bottom"
    {headline}
    onclose={() => {
      if (open) open = false;
      onClose?.();
    }}
  >
    <div class="field-edit-sheet-body">
      {@render formBody()}
    </div>
  </Sheet>
{:else}
  <Dialog
    bind:open
    {headline}
    divider
    class="field-item-edit-dialog"
    onclose={() => {
      onClose?.();
    }}
  >
    {@render formBody()}

    {#snippet actions()}
      <Button type="button" variant="text" disabled={busy} onclick={handleCancel}>
        キャンセル
      </Button>
      <Button type="button" variant="filled" disabled={busy} onclick={() => void handleSave()}>
        保存
      </Button>
    {/snippet}
  </Dialog>
{/if}

{#if kind === 'panel' && api}
  <AssetPickerModal
    bind:open={assetPickerOpen}
    {api}
    filterKind="image"
    isPortrait={portrait}
    onSelect={(tinId, mimeType) => void handleAssetSelected(tinId, mimeType)}
    onClose={() => {
      assetPickerOpen = false;
    }}
  />
{/if}

<style>
  :global(.field-item-edit-dialog) {
    --np-dialog-min-width: min(26rem, 92vw);
    --np-dialog-max-width: min(30rem, 94vw);
  }

  .field-edit-sheet-body {
    padding: 0.25rem 0.5rem 0.75rem;
  }

  .field-edit-form {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .field-edit-metrics-row {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 0.75rem;
  }

  .field-edit-image-row {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .field-edit-row-label {
    font-size: 0.8125rem;
    font-weight: 500;
    color: var(--np-color-on-surface-variant);
  }

  .field-edit-image-controls {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  :global(.field-edit-preview-card) {
    width: 4.5rem;
    height: 4.5rem;
    padding: 0;
    overflow: hidden;
    cursor: pointer;
    flex-shrink: 0;
    border-radius: var(--np-shape-corner-medium);
    background-color: var(--np-color-surface-container-low);
    --np-outlined-card-container-shape: var(--np-shape-corner-medium);
    --np-outlined-card-container-color: var(--np-color-surface-container-low);
  }

  :global(.field-edit-preview-card .np-card-content) {
    margin: 0;
    padding: 0;
    width: 100%;
    height: 100%;
    min-width: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .field-edit-preview-img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .field-edit-preview-placeholder {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    background-color: var(--np-color-surface-container-low);
    color: var(--np-color-on-surface-variant);
  }

  .field-edit-switch-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    min-height: 2.5rem;
  }

  .field-edit-switch-label {
    font-size: 0.9375rem;
    color: var(--np-color-on-surface);
  }

  .field-edit-sheet-actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
    padding-top: 0.25rem;
  }
</style>
