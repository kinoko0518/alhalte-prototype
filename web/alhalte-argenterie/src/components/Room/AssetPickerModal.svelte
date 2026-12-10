<script lang="ts">
  import {
    Button,
    Card,
    Dialog,
    Divider,
    IconButton,
    LinearProgress,
    Menu,
    MenuItem,
    SegmentedButton,
    Sheet,
    TextField,
  } from "noph-ui";
  import { Icon } from "noph-ui/icons";
  import { AlhalteApiError, type AlhalteApi } from "../../lib/api";
  import {
    formatBytes,
    parseTinMeta,
    resolveAssetUrl,
    serializeTinMeta,
  } from "../../lib/resolvers";
  import type { OwnedTin } from "../../lib/types";
  import {
    applyMenuPosition,
    bindManualPopoverDismiss,
    getMenuPositionStyle,
    type MenuPositionOptions,
  } from "../../utils/menuPosition";

  const LONG_PRESS_MS = 500;
  const MOVE_CANCEL_THRESHOLD_PX = 8;

  interface Props {
    open?: boolean;
    api: AlhalteApi;
    accept?: string;
    filterKind?: "all" | "image" | "audio";
    isPortrait?: boolean;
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
    accept = "image/*,audio/*",
    filterKind = "all",
    isPortrait,
    onSelect,
    onClose,
  }: Props = $props();

  let loading = $state(false);
  let uploading = $state(false);
  let errorMessage = $state<string | null>(null);
  let tins = $state<OwnedTin[]>([]);
  let activeFilter = $state<"all" | "image" | "audio">("all");
  let tinMetaMap = $state<Record<string, LocalTinMeta>>({});
  let fileInputEl = $state<HTMLInputElement | undefined>(undefined);

  let mediaPortrait = $state(false);
  const portrait = $derived(isPortrait ?? mediaPortrait);

  $effect(() => {
    if (typeof window === "undefined") return;
    const mq = window.matchMedia("(orientation: portrait)");
    const sync = () => {
      mediaPortrait = mq.matches || window.innerWidth < window.innerHeight;
    };
    sync();
    mq.addEventListener("change", sync);
    window.addEventListener("resize", sync);
    return () => {
      mq.removeEventListener("change", sync);
      window.removeEventListener("resize", sync);
    };
  });

  // Context menu / bottom sheet state (persistent style prevents close jump)
  let contextTin = $state<OwnedTin | null>(null);
  let contextAnchorEl = $state<HTMLElement | undefined>(undefined);
  let contextMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let contextMenuOpen = $state(false);
  let contextMenuStyle = $state("");

  // Rename dialog state
  let renameDialogOpen = $state(false);
  let renameTargetTin = $state<OwnedTin | null>(null);
  let renameValue = $state("");
  let renaming = $state(false);

  const contextMenuOptions: MenuPositionOptions = {
    placement: "auto",
    offset: 6,
    estimatedWidth: 168,
    estimatedHeight: 120,
  };

  $effect(() => {
    if (!portrait && contextMenuOpen && contextAnchorEl) {
      contextMenuStyle = getMenuPositionStyle(
        contextAnchorEl,
        contextMenuOptions,
      );
    }
  });

  $effect(() => {
    if (!portrait && contextMenuOpen && contextMenuEl && contextAnchorEl) {
      let cleanup = applyMenuPosition(
        contextMenuEl,
        contextAnchorEl,
        contextMenuOptions,
      );
      const raf = requestAnimationFrame(() => {
        if (contextMenuOpen && contextMenuEl && contextAnchorEl) {
          cleanup();
          cleanup = applyMenuPosition(
            contextMenuEl,
            contextAnchorEl,
            contextMenuOptions,
          );
        }
      });
      const dismissCleanup = bindManualPopoverDismiss(contextMenuEl, () => {
        contextMenuOpen = false;
      });
      return () => {
        cancelAnimationFrame(raf);
        cleanup();
        dismissCleanup();
      };
    }
  });

  // Long-press state & post-long-press click suppression
  let longPressTimer: ReturnType<typeof setTimeout> | null = null;
  let activePress: {
    pointerId: number;
    startX: number;
    startY: number;
  } | null = null;
  let suppressNextClick = false;

  function clearLongPress(): void {
    if (longPressTimer !== null) {
      clearTimeout(longPressTimer);
      longPressTimer = null;
    }
    activePress = null;
  }

  function openContextMenu(tin: OwnedTin, anchor: HTMLElement): void {
    contextTin = tin;
    contextAnchorEl = anchor;
    if (!portrait) {
      contextMenuStyle = getMenuPositionStyle(anchor, contextMenuOptions);
    }
    contextMenuOpen = true;
  }

  let wasOpen = false;
  $effect(() => {
    if (open && !wasOpen) {
      activeFilter = filterKind;
      contextMenuOpen = false;
      contextTin = null;
      renameDialogOpen = false;
      renameTargetTin = null;
      void loadTins();
    } else if (!open && wasOpen) {
      clearLongPress();
      suppressNextClick = false;
      contextMenuOpen = false;
      contextTin = null;
      renameDialogOpen = false;
      renameTargetTin = null;
    }
    wasOpen = open;
  });

  $effect(() => {
    return () => {
      clearLongPress();
    };
  });

  async function loadTins(): Promise<void> {
    loading = true;
    errorMessage = null;
    try {
      const list = await api.listTins();
      tins = [...list].sort((a, b) => b.timestamp - a.timestamp);
      const nextMetaMap: Record<string, LocalTinMeta> = {};
      for (const tin of tins) {
        const parsed = parseTinMeta(tin.meta);
        const hasServerMeta = Boolean(tin.meta && tin.meta.trim().length > 0);
        const prev = tinMetaMap[tin.tin_id];
        const fileName = hasServerMeta
          ? parsed.filename
          : (parsed.filename ?? prev?.fileName);
        const guessed = fileName ? guessMimeFromName(fileName) : "";
        const knownGuessed =
          guessed !== "application/octet-stream" ? guessed : "";
        const mimeType =
          parsed.mimetype || knownGuessed || prev?.mimeType || "";
        if (mimeType || fileName) {
          nextMetaMap[tin.tin_id] = {
            mimeType,
            fileName,
          };
        }
      }
      tinMetaMap = nextMetaMap;
    } catch (err) {
      if (err instanceof AlhalteApiError && err.status === 401) {
        errorMessage = "アセット一覧を取得するにはログインが必要です";
      } else {
        errorMessage =
          err instanceof Error
            ? err.message
            : "アセット一覧の取得に失敗しました";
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
        const mimeType = file.type || guessMimeFromName(file.name);
        const metaToml = serializeTinMeta({
          filename: file.name,
          mimetype: mimeType,
        });
        const res = await api.store(bytes, metaToml);
        tinMetaMap = {
          ...tinMetaMap,
          [res.tin_id]: {
            mimeType,
            fileName: file.name,
          },
        };
      }
      await loadTins();
    } catch (err) {
      if (
        err instanceof AlhalteApiError &&
        (err.status === 413 || err.status === 507)
      ) {
        errorMessage = "アセット容量またはファイル数の上限に達しました";
      } else {
        errorMessage =
          err instanceof Error ? err.message : "アップロードに失敗しました";
      }
    } finally {
      uploading = false;
      input.value = "";
    }
  }

  function guessMimeFromName(name: string): string {
    const lower = name.toLowerCase();
    if (/\.(png|jpg|jpeg|webp|gif|svg|avif)$/.test(lower)) return "image/*";
    if (/\.(mp3|wav|ogg|m4a|flac|opus|aac)$/.test(lower)) return "audio/*";
    return "application/octet-stream";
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
    if (activeFilter === "audio") return "audio/mpeg";
    if (activeFilter === "image") return "image/png";
    return "application/octet-stream";
  }

  const filteredTins = $derived.by(() => {
    if (activeFilter === "all") return tins;
    return tins.filter((tin) => {
      const mime = tinMetaMap[tin.tin_id]?.mimeType;
      if (!mime) return true; // Keep unknown tins visible until probed
      if (activeFilter === "image") return mime.startsWith("image/");
      if (activeFilter === "audio") return mime.startsWith("audio/");
      return true;
    });
  });

  function handleSelect(tin: OwnedTin): void {
    const meta = tinMetaMap[tin.tin_id];
    const mime = meta?.mimeType ?? resolveMime(tin.tin_id);
    onSelect?.(tin.tin_id, mime, meta?.fileName);
    open = false;
    onClose?.();
  }

  function handleCardPointerDown(tin: OwnedTin, event: PointerEvent): void {
    if (event.button !== 0 && event.pointerType === "mouse") return;
    suppressNextClick = false;
    clearLongPress();
    const anchorEl = event.currentTarget as HTMLElement;
    activePress = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
    };
    longPressTimer = setTimeout(() => {
      longPressTimer = null;
      activePress = null;
      suppressNextClick = true;
      openContextMenu(tin, anchorEl);
    }, LONG_PRESS_MS);
  }

  function handleCardPointerMove(event: PointerEvent): void {
    if (!activePress || activePress.pointerId !== event.pointerId) return;
    const dist = Math.hypot(
      event.clientX - activePress.startX,
      event.clientY - activePress.startY,
    );
    if (dist >= MOVE_CANCEL_THRESHOLD_PX) {
      clearLongPress();
    }
  }

  function handleCardPointerEnd(event: PointerEvent): void {
    if (activePress && activePress.pointerId === event.pointerId) {
      clearLongPress();
    }
  }

  function handleCardContextMenu(tin: OwnedTin, event: MouseEvent): void {
    event.preventDefault();
    event.stopPropagation();
    clearLongPress();
    suppressNextClick = true;
    openContextMenu(tin, event.currentTarget as HTMLElement);
  }

  function handleCardClick(tin: OwnedTin, event: MouseEvent): void {
    if (suppressNextClick) {
      suppressNextClick = false;
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    handleSelect(tin);
  }

  function openRenameDialog(tin: OwnedTin): void {
    const parsed = parseTinMeta(tin.meta);
    renameTargetTin = tin;
    renameValue = parsed.filename ?? tinMetaMap[tin.tin_id]?.fileName ?? "";
    contextMenuOpen = false;
    contextTin = null;
    renameDialogOpen = true;
  }

  async function handleRenameSubmit(): Promise<void> {
    const target = renameTargetTin;
    if (!target || renaming) return;
    renaming = true;
    errorMessage = null;
    try {
      const existingMeta = parseTinMeta(target.meta);
      const nextName = renameValue.trim();
      const metaToml = serializeTinMeta({
        ...existingMeta,
        filename: nextName,
      });
      await api.setTinMeta(target.tin_id, metaToml);

      tins = tins.map((t) =>
        t.tin_id === target.tin_id ? { ...t, meta: metaToml } : t,
      );
      const prev = tinMetaMap[target.tin_id];
      const guessed = nextName ? guessMimeFromName(nextName) : "";
      const knownGuessed =
        guessed !== "application/octet-stream" ? guessed : "";
      const mimeType =
        existingMeta.mimetype || prev?.mimeType || knownGuessed || "";
      tinMetaMap = {
        ...tinMetaMap,
        [target.tin_id]: {
          mimeType,
          fileName: nextName || undefined,
        },
      };
      renameDialogOpen = false;
      renameTargetTin = null;
    } catch (err) {
      errorMessage =
        err instanceof Error
          ? err.message
          : "ファイル名の変更に失敗しました";
    } finally {
      renaming = false;
    }
  }

  async function handleAbandon(tinId: string): Promise<void> {
    contextMenuOpen = false;
    contextTin = null;
    errorMessage = null;
    try {
      await api.abandon(tinId);
      tins = tins.filter((t) => t.tin_id !== tinId);
    } catch (err) {
      errorMessage =
        err instanceof Error ? err.message : "アセットの削除に失敗しました";
    }
  }
</script>

<Dialog
  bind:open
  variant="full-screen"
  headline="アセット選択"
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
          { value: "all", label: "すべて" },
          { value: "image", label: "画像" },
          { value: "audio", label: "音声" },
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
        <p class="empty-text">
          所有しているアセットがありません。ファイルをアップロードしてください。
        </p>
      </div>
    {:else}
      <div class="assets-grid">
        {#each filteredTins as tin (tin.tin_id)}
          {@const url = resolveAssetUrl(tin.tin_id, api)}
          {@const meta = tinMetaMap[tin.tin_id]}
          {@const isKnownNonImage = Boolean(
            meta?.mimeType && !meta.mimeType.startsWith("image/"),
          )}
          <Card
            variant="outlined"
            class="asset-card"
            aria-label={meta?.fileName
              ? `${meta.fileName} (${formatBytes(tin.size)})`
              : `アセット (${formatBytes(tin.size)})`}
            onclick={(event: MouseEvent) => handleCardClick(tin, event)}
            oncontextmenu={(event: MouseEvent) =>
              handleCardContextMenu(tin, event)}
            onpointerdown={(event: PointerEvent) =>
              handleCardPointerDown(tin, event)}
            onpointermove={handleCardPointerMove}
            onpointerup={handleCardPointerEnd}
            onpointercancel={handleCardPointerEnd}
          >
            {#if activeFilter !== "audio" && !isKnownNonImage}
              <img
                class="asset-thumb"
                src={url}
                alt={meta?.fileName ?? ""}
                loading="lazy"
                draggable="false"
                onload={() => {
                  if (!meta?.mimeType) markTinMime(tin.tin_id, "image/*");
                }}
                onerror={() => markTinMime(tin.tin_id, "audio/mpeg")}
              />
            {:else}
              <div class="audio-card-center">
                <Icon class="audio-card-icon">music_note</Icon>
              </div>
            {/if}

            <div class="asset-card-overlay">
              {#if meta?.fileName}
                <span class="asset-card-name" title={meta.fileName}>
                  {meta.fileName}
                </span>
              {/if}
              <span class="asset-card-size">{formatBytes(tin.size)}</span>
            </div>
          </Card>
        {/each}
      </div>
    {/if}
  </div>
  {#if !portrait}
    <Menu
      popover="manual"
      bind:open={contextMenuOpen}
      bind:element={contextMenuEl}
      anchor={contextAnchorEl}
      style={contextMenuStyle || undefined}
    >
      {@render contextActions()}
    </Menu>
  {:else}
    <Sheet
      bind:open={contextMenuOpen}
      placement="bottom"
      headline="アセット操作"
    >
      <div class="asset-sheet-actions">
        {@render contextActions()}
      </div>
    </Sheet>
  {/if}
</Dialog>

{#snippet contextActions()}
  {#if contextTin}
    <MenuItem
      onclick={() => {
        if (contextTin) {
          openRenameDialog(contextTin);
        }
      }}
    >
      {#snippet start()}
        <Icon>edit</Icon>
      {/snippet}
      リネーム
    </MenuItem>
    <Divider />
    <MenuItem
      class="asset-action-destructive"
      onclick={() => {
        if (contextTin) {
          void handleAbandon(contextTin.tin_id);
        }
      }}
    >
      {#snippet start()}
        <Icon>delete</Icon>
      {/snippet}
      削除
    </MenuItem>
  {/if}
{/snippet}

<Dialog
  bind:open={renameDialogOpen}
  headline="ファイル名を変更"
  class="asset-rename-dialog"
  onclose={() => {
    renameTargetTin = null;
  }}
>
  <form
    class="rename-form"
    onsubmit={(event) => {
      event.preventDefault();
      void handleRenameSubmit();
    }}
  >
    <TextField
      label="ファイル名"
      variant="outlined"
      bind:value={renameValue}
      disabled={renaming}
    />
  </form>
  {#snippet actions()}
    <Button
      type="button"
      variant="outlined"
      disabled={renaming}
      onclick={() => {
        renameDialogOpen = false;
        renameTargetTin = null;
      }}
    >
      キャンセル
    </Button>
    <Button
      type="button"
      variant="filled"
      disabled={renaming}
      onclick={() => void handleRenameSubmit()}
    >
      保存
    </Button>
  {/snippet}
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
    grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
    gap: 0.75rem;
  }

  :global(.asset-card) {
    aspect-ratio: 1 / 1;
    width: 100%;
    overflow: hidden;
    position: relative;
    padding: 0;
    user-select: none;
    -webkit-touch-callout: none;
  }

  :global(.asset-card .np-card-content) {
    margin: 0;
    width: 100%;
    height: 100%;
    min-width: 100%;
    min-height: 100%;
    flex: 1 1 100%;
    align-self: stretch;
    display: flex;
    align-items: center;
    justify-content: center;
    position: relative;
    background: var(--np-color-surface-container-high);
  }

  .asset-thumb {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
    pointer-events: none;
  }

  .audio-card-center {
    width: 100%;
    height: 100%;
    background: var(--np-color-surface-container-high);
    color: var(--np-color-on-surface-variant);
    display: flex;
    align-items: center;
    justify-content: center;
    --np-icon-size: 3rem;
  }

  :global(.audio-card-icon) {
    color: var(--np-color-on-surface-variant);
  }

  .asset-card-overlay {
    position: absolute;
    inset-inline: 0;
    bottom: 0;
    height: 48%;
    pointer-events: none;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    justify-content: flex-end;
    gap: 0.125rem;
    padding: 0.5rem 0.625rem;
    box-sizing: border-box;
    background: linear-gradient(
      to top,
      color-mix(in srgb, var(--np-color-scrim) 85%, transparent) 0%,
      color-mix(in srgb, var(--np-color-scrim) 35%, transparent) 55%,
      transparent 100%
    );
  }

  .asset-card-name {
    width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 0.8125rem;
    font-weight: 500;
    line-height: 1.25;
    color: light-dark(
      var(--np-color-surface-container-lowest),
      var(--np-color-on-surface)
    );
    text-shadow: 0 1px 2px
      color-mix(in srgb, var(--np-color-scrim) 65%, transparent);
  }

  .asset-card-size {
    font-size: 0.72rem;
    font-weight: 500;
    line-height: 1.2;
    opacity: 0.88;
    color: light-dark(
      var(--np-color-surface-container-lowest),
      var(--np-color-on-surface)
    );
    text-shadow: 0 1px 2px
      color-mix(in srgb, var(--np-color-scrim) 65%, transparent);
  }

  :global(.asset-rename-dialog) {
    --np-dialog-container-min-width: 20rem;
  }

  .rename-form {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding-top: 0.25rem;
  }

  .asset-sheet-actions {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  :global(.asset-action-destructive) {
    --np-item-headline-text-color: var(--np-color-error);
    --np-item-leading-icon-color: var(--np-color-error);
    color: var(--np-color-error);
  }
</style>
