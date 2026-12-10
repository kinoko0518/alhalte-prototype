<script lang="ts">
  import {
    Button,
    Card,
    Dialog,
    IconButton,
    LinearProgress,
    SegmentedButton,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import { AlhalteApiError, type AlhalteApi } from '../../lib/api';
  import type { OwnedTin } from '../../lib/types';

  interface Props {
    open?: boolean;
    api: AlhalteApi;
    accept?: string;
    filterKind?: 'all' | 'image' | 'audio';
    onSelect?: (tinId: string, mimeType: string, fileName?: string) => void;
    onClose?: () => void;
  }

  interface LocalTinMeta {
    mimeType: string;
    fileName?: string;
  }

  let {
    open = $bindable(false),
    api,
    accept = 'image/*,audio/*',
    filterKind = 'all',
    onSelect,
    onClose,
  }: Props = $props();

  let loading = $state(false);
  let uploading = $state(false);
  let errorMessage = $state<string | null>(null);
  let tins = $state<OwnedTin[]>([]);
  let activeFilter = $state<'all' | 'image' | 'audio'>('all');
  let tinMetaMap = $state<Record<string, LocalTinMeta>>({});
  let fileInputEl = $state<HTMLInputElement | undefined>(undefined);

  let wasOpen = false;
  $effect(() => {
    if (open && !wasOpen) {
      activeFilter = filterKind;
      void loadTins();
    }
    wasOpen = open;
  });

  async function loadTins(): Promise<void> {
    loading = true;
    errorMessage = null;
    try {
      const list = await api.listTins();
      tins = [...list].sort((a, b) => b.timestamp - a.timestamp);
    } catch (err) {
      if (err instanceof AlhalteApiError && err.status === 401) {
        errorMessage = 'アセット一覧を取得するにはログインが必要です';
      } else {
        errorMessage = err instanceof Error ? err.message : 'アセット一覧の取得に失敗しました';
      }
    } finally {
      loading = false;
    }
  }

  async function handleFileUpload(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const files = input.files;
    if (!files || files.length === 0) return;

    uploading = true;
    errorMessage = null;

    try {
      for (const file of files) {
        const bytes = new Uint8Array(await file.arrayBuffer());
        const res = await api.store(bytes);
        tinMetaMap = {
          ...tinMetaMap,
          [res.tin_id]: {
            mimeType: file.type || guessMimeFromName(file.name),
            fileName: file.name,
          },
        };
      }
      await loadTins();
    } catch (err) {
      if (err instanceof AlhalteApiError && (err.status === 413 || err.status === 507)) {
        errorMessage = 'アセット容量またはファイル数の上限に達しました';
      } else {
        errorMessage = err instanceof Error ? err.message : 'アップロードに失敗しました';
      }
    } finally {
      uploading = false;
      input.value = '';
    }
  }

  function guessMimeFromName(name: string): string {
    const lower = name.toLowerCase();
    if (/\.(png|jpg|jpeg|webp|gif|svg|avif)$/.test(lower)) return 'image/*';
    if (/\.(mp3|wav|ogg|m4a|flac|opus|aac)$/.test(lower)) return 'audio/*';
    return 'application/octet-stream';
  }

  function markTinMime(tinId: string, mimeType: string): void {
    const prev = tinMetaMap[tinId];
    if (prev?.mimeType === mimeType) return;
    tinMetaMap = {
      ...tinMetaMap,
      [tinId]: {
        mimeType,
        fileName: prev?.fileName,
      },
    };
  }

  function resolveMime(tinId: string): string {
    if (tinMetaMap[tinId]?.mimeType) return tinMetaMap[tinId].mimeType;
    if (activeFilter === 'audio') return 'audio/mpeg';
    if (activeFilter === 'image') return 'image/png';
    return 'application/octet-stream';
  }

  const filteredTins = $derived.by(() => {
    if (activeFilter === 'all') return tins;
    return tins.filter((tin) => {
      const mime = tinMetaMap[tin.tin_id]?.mimeType;
      if (!mime) return true; // Keep unknown tins visible until probed
      if (activeFilter === 'image') return mime.startsWith('image/');
      if (activeFilter === 'audio') return mime.startsWith('audio/');
      return true;
    });
  });

  function formatBytes(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  }

  function formatTimestamp(ts: number): string {
    if (!ts) return '';
    try {
      return new Date(ts * 1000).toLocaleString('ja-JP');
    } catch {
      return String(ts);
    }
  }

  function handleSelect(tin: OwnedTin): void {
    const meta = tinMetaMap[tin.tin_id];
    const mime = meta?.mimeType ?? resolveMime(tin.tin_id);
    onSelect?.(tin.tin_id, mime, meta?.fileName);
    open = false;
    onClose?.();
  }

  async function handleAbandon(tinId: string, event: MouseEvent): Promise<void> {
    event.stopPropagation();
    errorMessage = null;
    try {
      await api.abandon(tinId);
      tins = tins.filter((t) => t.tin_id !== tinId);
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : 'アセットの削除に失敗しました';
    }
  }
</script>

<Dialog
  bind:open
  variant="full-screen"
  headline="アセット選択（Cellar）"
  divider
  class="asset-picker-dialog"
  onclose={() => onClose?.()}
>
  {#snippet actions()}
    <Button
      type="button"
      variant="text"
      onclick={() => {
        open = false;
        onClose?.();
      }}
    >
      閉じる
    </Button>
  {/snippet}

  <div class="picker-body">
    <div class="picker-toolbar">
      <div class="upload-group">
        <input
          bind:this={fileInputEl}
          type="file"
          {accept}
          multiple
          class="hidden-file-input"
          onchange={handleFileUpload}
        />
        <Button
          type="button"
          variant="filled"
          disabled={uploading}
          onclick={() => fileInputEl?.click()}
        >
          {#snippet start()}<Icon>cloud_upload</Icon>{/snippet}
          ファイルをアップロード
        </Button>

        <IconButton
          type="button"
          variant="tonal"
          aria-label="アセット一覧を再読み込み"
          disabled={loading}
          onclick={() => loadTins()}
        >
          <Icon>refresh</Icon>
        </IconButton>
      </div>

      <SegmentedButton
        name="asset-filter-kind"
        bind:group={activeFilter}
        options={[
          { value: 'all', label: 'すべて' },
          { value: 'image', label: '画像' },
          { value: 'audio', label: '音声' },
        ]}
      />
    </div>

    {#if loading || uploading}
      <LinearProgress indeterminate />
    {/if}

    {#if errorMessage}
      <div class="error-banner" role="alert">
        <Icon>error</Icon>
        <span>{errorMessage}</span>
      </div>
    {/if}

    {#if !loading && filteredTins.length === 0}
      <div class="empty-state">
        <Icon>folder_open</Icon>
        <p class="empty-text">所有しているアセットがありません。ファイルをアップロードしてください。</p>
      </div>
    {:else}
      <div class="assets-grid">
        {#each filteredTins as tin (tin.tin_id)}
          {@const url = api.downloadUrl(tin.tin_id)}
          {@const meta = tinMetaMap[tin.tin_id]}
          {@const isKnownNonImage = meta && !meta.mimeType.startsWith('image/')}
          <Card variant="outlined" class="asset-card">
            <div class="asset-preview-box">
              {#if activeFilter !== 'audio' && !isKnownNonImage}
                <img
                  class="asset-thumb"
                  src={url}
                  alt={meta?.fileName ?? tin.tin_id}
                  loading="lazy"
                  onload={() => {
                    if (!meta?.mimeType) markTinMime(tin.tin_id, 'image/*');
                  }}
                  onerror={() => markTinMime(tin.tin_id, 'audio/mpeg')}
                />
              {:else}
                <div class="audio-preview-box">
                  <div class="audio-icon-badge">
                    <Icon>audio_file</Icon>
                  </div>
                  <span class="audio-preview-name" title={meta?.fileName ?? tin.tin_id}>
                    {meta?.fileName ?? `${tin.tin_id.slice(0, 12)}...`}
                  </span>
                  <span class="audio-preview-size">{formatBytes(tin.size)}</span>
                </div>
              {/if}
            </div>

            <div class="asset-meta">
              <div class="asset-title" title={meta?.fileName ?? tin.tin_id}>
                {meta?.fileName ?? `${tin.tin_id.slice(0, 14)}...`}
              </div>
              <div class="asset-submeta">
                <span>{formatBytes(tin.size)}</span>
                {#if tin.timestamp}
                  <span>{formatTimestamp(tin.timestamp)}</span>
                {/if}
              </div>
            </div>

            <div class="asset-actions">
              <Button
                type="button"
                variant="tonal"
                size="s"
                onclick={() => handleSelect(tin)}
              >
                選択
              </Button>
              <IconButton
                type="button"
                variant="text"
                size="s"
                aria-label="アセットを破棄"
                onclick={(e) => handleAbandon(tin.tin_id, e)}
              >
                <Icon>delete</Icon>
              </IconButton>
            </div>
          </Card>
        {/each}
      </div>
    {/if}
  </div>
</Dialog>

<style>
  :global(.asset-picker-dialog) {
    --np-dialog-container-width: 60rem;
  }

  .picker-body {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .picker-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .upload-group {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .hidden-file-input {
    display: none;
  }

  .error-banner {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.75rem 1rem;
    border-radius: var(--np-shape-corner-medium);
    background: var(--np-color-error-container);
    color: var(--np-color-on-error-container);
    font-size: 0.875rem;
  }

  .empty-state {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.5rem;
    padding: 3rem 1rem;
    border-radius: var(--np-shape-corner-large);
    background: var(--np-color-surface-container-low);
    color: var(--np-color-on-surface-variant);
  }

  .empty-text {
    margin: 0;
    font-size: 0.9375rem;
  }

  .assets-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(13rem, 1fr));
    gap: 0.75rem;
  }

  :global(.asset-card) {
    display: flex;
    flex-direction: column;
  }

  .asset-preview-box {
    width: 100%;
    height: 8.5rem;
    border-radius: var(--np-shape-corner-small);
    overflow: hidden;
    background: var(--np-color-surface-container-highest);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .asset-thumb {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }

  .audio-preview-box {
    width: 100%;
    height: 100%;
    padding: 0.75rem;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.375rem;
    color: var(--np-color-on-surface-variant);
    box-sizing: border-box;
  }

  .audio-icon-badge {
    width: 2.75rem;
    height: 2.75rem;
    border-radius: var(--np-shape-corner-full);
    background: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .audio-preview-name {
    max-width: 100%;
    font-size: 0.8125rem;
    font-weight: 500;
    color: var(--np-color-on-surface);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .audio-preview-size {
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
  }

  .asset-meta {
    display: flex;
    flex-direction: column;
    gap: 0.125rem;
    margin-top: 0.25rem;
  }

  .asset-title {
    font-size: 0.875rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .asset-submeta {
    display: flex;
    flex-direction: column;
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
  }

  .asset-actions {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    margin-top: 0.5rem;
  }
</style>
