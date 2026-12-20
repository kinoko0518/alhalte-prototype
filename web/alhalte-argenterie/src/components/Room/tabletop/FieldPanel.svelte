<script lang="ts">
  import { Divider, MenuItem, Ripple } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../../lib/api';
  import {
    resolveAssetUrl as resolveTinOrUrl,
    resolveCharacterPictureUrl,
  } from '../../../lib/resolvers';
  import { formatManifestId } from '../../../lib/roomAuth';
  import { createThrottle } from '../../../lib/roomParsers';
  import type { RoomStore } from '../../../lib/roomStore.svelte';
  import type { CharacterView, FieldPanelItem, FieldPieceItem } from '../../../lib/types';
  import {
    DEFAULT_BGI_LONG_EDGE,
    MAX_FIELD_SCALE,
    MIN_FIELD_SCALE,
    computeInitialFitScale,
  } from '../../../utils/image';
  import { createLongPress } from '../../../utils/longPress';
  import { usePortrait } from '../../../utils/viewport.svelte';
  import AdaptiveMenu from '../../ui/AdaptiveMenu.svelte';
  import EntityAvatar from '../../ui/EntityAvatar.svelte';
  import CharacterTransferMenu from '../character/TransferMenu.svelte';
  import FieldItemEditDialog, { type FieldItemEditSavePatch } from './ItemEditDialog.svelte';

  type RenderableItem =
    | {
        kind: 'panel';
        key: string;
        id: string;
        locked: boolean;
        size: { x: number; y: number };
        pos: { x: number; y: number; z: number };
        imageUrl: string;
        label: string;
        raw: FieldPanelItem;
      }
    | {
        kind: 'piece';
        key: string;
        id: string;
        locked: boolean;
        size: { x: number; y: number };
        pos: { x: number; y: number; z: number };
        imageUrl: string;
        label: string;
        character?: CharacterView;
        raw: FieldPieceItem;
      };

  interface Props {
    store: RoomStore;
    api?: AlhalteApi;
    resolveAssetUrl?: (tinOrUrl: string) => string;
    scale?: number;
    panX?: number;
    panY?: number;
    minScale?: number;
    maxScale?: number;
    isPortrait?: boolean;
    onUpdateItem?: (
      kind: 'panel' | 'piece',
      id: string,
      patch: Partial<FieldPanelItem & FieldPieceItem>,
      immediate?: boolean,
    ) => void;
    onDeleteItem?: (kind: 'panel' | 'piece', id: string) => void | Promise<void>;
    onFeedback?: (message: string) => void;
  }

  let {
    store,
    api,
    resolveAssetUrl,
    scale = $bindable(1),
    panX = $bindable(0),
    panY = $bindable(0),
    minScale = MIN_FIELD_SCALE,
    maxScale = MAX_FIELD_SCALE,
    isPortrait,
    onUpdateItem,
    onDeleteItem,
    onFeedback,
  }: Props = $props();

  const LONG_PRESS_MS = 500;
  const DRAG_THRESHOLD_PX = 4;

  let viewportEl = $state<HTMLDivElement>();
  const portraitState = usePortrait(() => isPortrait);
  const portrait = $derived(portraitState.current);

  const activeScene = $derived(store.activeScene);
  const bgi = $derived(activeScene?.bgi);
  const effectiveBackdropUrl = $derived.by(() => {
    const tin = activeScene?.bg?.tin || activeScene?.bgi?.tin || '';
    return tin ? resolveTinOrUrl(tin, api, resolveAssetUrl) : '';
  });
  const characterMap = $derived(new Map(store.characters.map((c) => [c.manifestId, c])));

  let lastFittedRoomId = '';
  let lastFittedKey = '';
  let lastAutoScale: number | null = null;
  let userAdjustedView = false;

  /**
   * Resolves the reference board bounds (width/height centered on origin) used to
   * fit the initial tabletop zoom inside the viewport with margin.
   */
  function computeBoardFitContentSize(): { width: number; height: number } {
    if (bgi && bgi.size.x > 0 && bgi.size.y > 0) {
      return { width: bgi.size.x, height: bgi.size.y };
    }
    if (sortedItems.length > 0) {
      let maxHalfX = 0;
      let maxHalfY = 0;
      for (const item of sortedItems) {
        maxHalfX = Math.max(maxHalfX, Math.abs(item.pos.x) + item.size.x / 2);
        maxHalfY = Math.max(maxHalfY, Math.abs(item.pos.y) + item.size.y / 2);
      }
      if (maxHalfX > 0 && maxHalfY > 0) {
        return { width: maxHalfX * 2, height: maxHalfY * 2 };
      }
    }
    return { width: DEFAULT_BGI_LONG_EDGE, height: Math.round((DEFAULT_BGI_LONG_EDGE * 9) / 16) };
  }

  $effect(() => {
    const roomId = store.roomId;
    if (roomId !== lastFittedRoomId) {
      lastFittedRoomId = roomId;
      lastFittedKey = '';
      lastAutoScale = null;
      userAdjustedView = false;
    }

    if (lastFittedKey !== '' && lastAutoScale !== null && scale !== lastAutoScale) {
      userAdjustedView = true;
    }

    const el = viewportEl;
    if (!el || store.loading || !activeScene || userAdjustedView) return;

    const content = computeBoardFitContentSize();
    const fitKey = `${roomId}:${activeScene.manifestId}:${content.width}x${content.height}`;
    if (fitKey === lastFittedKey) return;

    const applyFit = () => {
      if (userAdjustedView || !viewportEl) return;
      const rect = viewportEl.getBoundingClientRect();
      const vw = rect.width || viewportEl.clientWidth;
      const vh = rect.height || viewportEl.clientHeight;
      if (vw <= 0 || vh <= 0) return;
      const nextScale = computeInitialFitScale(vw, vh, content.width, content.height, {
        minScale,
        maxScale,
      });
      lastAutoScale = nextScale;
      scale = nextScale;
      panX = 0;
      panY = 0;
      lastFittedKey = fitKey;
    };

    applyFit();
    if (lastFittedKey !== fitKey && typeof requestAnimationFrame === 'function') {
      const raf = requestAnimationFrame(applyFit);
      return () => cancelAnimationFrame(raf);
    }
  });

  const sortedItems = $derived.by<RenderableItem[]>(() => {
    if (!activeScene) return [];
    const items: RenderableItem[] = [];

    for (const panel of activeScene.panels) {
      items.push({
        kind: 'panel',
        key: `panel:${panel.id}`,
        id: panel.id,
        locked: panel.locked,
        size: panel.size,
        pos: panel.pos,
        imageUrl: resolveTinOrUrl(panel.tin, api, resolveAssetUrl),
        label: `パネル ${panel.id}`,
        raw: panel,
      });
    }

    for (const piece of activeScene.pieces) {
      const linkedId = piece.linkedTo ? formatManifestId(piece.linkedTo) : '';
      const ch = linkedId ? characterMap.get(linkedId) : undefined;
      items.push({
        kind: 'piece',
        key: `piece:${piece.id}`,
        id: piece.id,
        locked: piece.locked,
        size: piece.size,
        pos: piece.pos,
        imageUrl: resolveCharacterPictureUrl(ch, undefined, api, resolveAssetUrl),
        label: ch?.name ?? `駒 ${piece.id}`,
        character: ch,
        raw: piece,
      });
    }

    items.sort((a, b) => {
      if (a.pos.z !== b.pos.z) return a.pos.z - b.pos.z;
      return a.key.localeCompare(b.key);
    });
    return items;
  });

  // Throttled ~200ms emitter for item dragging
  function emitPatch(
    sceneId: string,
    kind: 'panel' | 'piece',
    itemId: string,
    patch: Partial<FieldPanelItem & FieldPieceItem>,
    immediate = false,
  ): void {
    if (onUpdateItem) {
      onUpdateItem(kind, itemId, patch, immediate);
    } else {
      store.updatePanelOrPiece(sceneId, kind, itemId, patch, immediate);
    }
  }

  const throttledMove = createThrottle(
    (sceneId: string, kind: 'panel' | 'piece', itemId: string, x: number, y: number, z: number) => {
      emitPatch(sceneId, kind, itemId, { pos: { x, y, z } }, false);
    },
    200,
  );

  $effect(() => {
    return () => {
      throttledMove.cancel();
    };
  });

  // Local 60fps drag override & board pointer state
  let draggingItemKey = $state<string | null>(null);
  let dragPreviewPos = $state<{ key: string; x: number; y: number } | null>(null);

  interface ActivePointer {
    x: number;
    y: number;
  }
  const boardPointers = new Map<number, ActivePointer>();
  let itemDragSession: {
    pointerId: number;
    sceneId: string;
    item: RenderableItem;
    startClientX: number;
    startClientY: number;
    startPosX: number;
    startPosY: number;
    moved: boolean;
    canDrag: boolean;
    anchorEl: HTMLElement;
  } | null = null;
  const longPress = createLongPress(LONG_PRESS_MS);
  const clearLongPress = () => longPress.cancel();

  // Context menu / BottomSheet state for panel & piece actions
  let contextItem = $state<RenderableItem | null>(null);
  let contextAnchorEl = $state<HTMLElement | undefined>(undefined);
  let contextMenuOpen = $state(false);
  let editingItem = $state<RenderableItem | null>(null);
  let editDialogOpen = $state(false);

  // Character ownership transfer menu opened from piece context menu
  let transferCharacter = $state<CharacterView | null>(null);
  let transferMenuOpen = $state(false);
  let transferAnchorEl = $state<HTMLElement | undefined>(undefined);

  const canWriteField = $derived(store.canWriteTabletop ?? store.canWriteRoom);
  const canUseAssets = $derived(store.canUseAssets ?? Boolean(store.currentUser));

  function openContextMenu(item: RenderableItem, anchor: HTMLElement): void {
    if (!canWriteField) return;
    contextItem = item;
    contextAnchorEl = anchor;
    contextMenuOpen = true;
  }

  function handleOpenEdit(): void {
    if (!contextItem || !canWriteField) return;
    editingItem = contextItem;
    contextMenuOpen = false;
    editDialogOpen = true;
  }

  function handleSaveEdit(patch: FieldItemEditSavePatch): void {
    if (!editingItem || !activeScene || !canWriteField) return;
    const latest = sortedItems.find((i) => i.key === editingItem?.key);
    const basePos = latest?.pos ?? editingItem.pos;
    emitPatch(
      activeScene.manifestId,
      editingItem.kind,
      editingItem.id,
      {
        size: patch.size,
        pos: { x: basePos.x, y: basePos.y, z: patch.pos.z },
        locked: patch.locked,
        ...(editingItem.kind === 'panel' && patch.tin !== undefined
          ? { tin: patch.tin, mimetype: patch.mimetype }
          : {}),
      },
      true,
    );
  }

  function clampScale(next: number): number {
    return Math.min(maxScale, Math.max(minScale, next));
  }

  function zoomAtPoint(nextScaleRaw: number, clientX: number, clientY: number): void {
    userAdjustedView = true;
    const nextScale = clampScale(nextScaleRaw);
    if (!viewportEl || nextScale === scale) {
      scale = nextScale;
      return;
    }
    const rect = viewportEl.getBoundingClientRect();
    const cx = rect.left + rect.width / 2;
    const cy = rect.top + rect.height / 2;
    const dx = clientX - cx - panX;
    const dy = clientY - cy - panY;
    const ratio = nextScale / scale;
    panX = clientX - cx - dx * ratio;
    panY = clientY - cy - dy * ratio;
    scale = nextScale;
  }

  function handleWheel(event: WheelEvent): void {
    event.preventDefault();
    const factor = Math.exp(-event.deltaY * 0.0015);
    zoomAtPoint(scale * factor, event.clientX, event.clientY);
  }

  function handleBoardPointerDown(event: PointerEvent): void {
    if (event.button !== 0 && event.pointerType === 'mouse') return;
    boardPointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    if (boardPointers.size >= 2) {
      clearLongPress();
      if (itemDragSession?.moved && draggingItemKey) {
        throttledMove.flush();
      }
      itemDragSession = null;
      draggingItemKey = null;
      dragPreviewPos = null;
    }
    try {
      viewportEl?.setPointerCapture(event.pointerId);
    } catch {
      // Ignore synthetic events
    }
  }

  function handleItemPointerDown(
    event: PointerEvent & { currentTarget: HTMLElement },
    item: RenderableItem,
  ): void {
    if (event.button !== 0 && event.pointerType === 'mouse') return;
    if (boardPointers.size > 0) return;

    const anchorEl = event.currentTarget;
    const pointerId = event.pointerId;
    clearLongPress();
    if (canWriteField) {
      longPress.start(() => {
        if (itemDragSession && !itemDragSession.moved) {
          itemDragSession = null;
          draggingItemKey = null;
          dragPreviewPos = null;
          boardPointers.delete(pointerId);
          try {
            viewportEl?.releasePointerCapture(pointerId);
          } catch {
            // Ignore if pointer capture is already released
          }
          openContextMenu(item, anchorEl);
        }
      });
    }

    if (activeScene) {
      itemDragSession = {
        pointerId,
        sceneId: activeScene.manifestId,
        item,
        startClientX: event.clientX,
        startClientY: event.clientY,
        startPosX: item.pos.x,
        startPosY: item.pos.y,
        moved: false,
        canDrag: !item.locked && canWriteField,
        anchorEl,
      };
    }
  }

  function handleBoardPointerMove(event: PointerEvent): void {
    const prev = boardPointers.get(event.pointerId);
    if (!prev) return;

    if (boardPointers.size === 2) {
      const entries = [...boardPointers.entries()];
      const other = entries.find(([id]) => id !== event.pointerId)?.[1];
      if (other) {
        const prevDist = Math.hypot(prev.x - other.x, prev.y - other.y);
        const curDist = Math.hypot(event.clientX - other.x, event.clientY - other.y);
        const prevMidX = (prev.x + other.x) / 2;
        const prevMidY = (prev.y + other.y) / 2;
        const curMidX = (event.clientX + other.x) / 2;
        const curMidY = (event.clientY + other.y) / 2;

        panX += curMidX - prevMidX;
        panY += curMidY - prevMidY;
        if (prevDist > 0 && curDist > 0) {
          zoomAtPoint(scale * (curDist / prevDist), curMidX, curMidY);
        }
      }
      boardPointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
      return;
    }

    if (itemDragSession && itemDragSession.pointerId === event.pointerId) {
      const dxScreen = event.clientX - itemDragSession.startClientX;
      const dyScreen = event.clientY - itemDragSession.startClientY;
      if (!itemDragSession.moved && Math.hypot(dxScreen, dyScreen) < DRAG_THRESHOLD_PX) {
        return;
      }
      clearLongPress();
      itemDragSession.moved = true;

      if (itemDragSession.canDrag) {
        const nextX = Math.round(itemDragSession.startPosX + dxScreen / scale);
        const nextY = Math.round(itemDragSession.startPosY + dyScreen / scale);
        draggingItemKey = itemDragSession.item.key;
        dragPreviewPos = { key: itemDragSession.item.key, x: nextX, y: nextY };
        throttledMove(
          itemDragSession.sceneId,
          itemDragSession.item.kind,
          itemDragSession.item.id,
          nextX,
          nextY,
          itemDragSession.item.pos.z,
        );
        boardPointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
        return;
      }
    }

    // Pan board when dragging empty space or locked item
    if (event.clientX !== prev.x || event.clientY !== prev.y) {
      userAdjustedView = true;
    }
    panX += event.clientX - prev.x;
    panY += event.clientY - prev.y;
    boardPointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
  }

  function handleBoardPointerEnd(event: PointerEvent): void {
    boardPointers.delete(event.pointerId);
    if (itemDragSession && itemDragSession.pointerId === event.pointerId) {
      clearLongPress();
      const session = itemDragSession;
      itemDragSession = null;
      if (session.moved && session.canDrag && dragPreviewPos?.key === session.item.key) {
        throttledMove.cancel();
        emitPatch(
          session.sceneId,
          session.item.kind,
          session.item.id,
          { pos: { x: dragPreviewPos.x, y: dragPreviewPos.y, z: session.item.pos.z } },
          true,
        );
      }
      draggingItemKey = null;
      dragPreviewPos = null;
    }
  }

  function handleOpenTransferMenu(): void {
    if (!contextItem || contextItem.kind !== 'piece' || !contextItem.character) return;
    transferCharacter = contextItem.character;
    transferAnchorEl = contextAnchorEl;
    contextMenuOpen = false;
    transferMenuOpen = true;
  }

  async function handleToggleLock(): Promise<void> {
    if (!contextItem || !activeScene || !canWriteField) return;
    const item = contextItem;
    contextMenuOpen = false;
    emitPatch(activeScene.manifestId, item.kind, item.id, { locked: !item.locked }, true);
  }

  async function handleDeleteContextItem(): Promise<void> {
    if (!contextItem || !activeScene || !canWriteField) return;
    const item = contextItem;
    contextMenuOpen = false;
    if (onDeleteItem) {
      await onDeleteItem(item.kind, item.id);
    } else {
      await store.deletePanelOrPiece(activeScene.manifestId, item.kind, item.id);
    }
  }

  function displayPos(item: RenderableItem): { x: number; y: number } {
    if (dragPreviewPos && dragPreviewPos.key === item.key) {
      return { x: dragPreviewPos.x, y: dragPreviewPos.y };
    }
    return { x: item.pos.x, y: item.pos.y };
  }
</script>

<div
  bind:this={viewportEl}
  class="field-viewport"
  role="application"
  aria-label="テーブルトップ盤面"
  onwheel={handleWheel}
  onpointerdown={handleBoardPointerDown}
  onpointermove={handleBoardPointerMove}
  onpointerup={handleBoardPointerEnd}
  onpointercancel={handleBoardPointerEnd}
>
  {#if effectiveBackdropUrl}
    <img
      class="field-backdrop"
      src={effectiveBackdropUrl}
      alt=""
      aria-hidden="true"
      draggable="false"
    />
  {/if}

  <div
    class="field-stage"
    style="transform: translate({panX}px, {panY}px) scale({scale});"
  >
    {#if bgi}
      <img
        class="field-bgi"
        src={resolveTinOrUrl(bgi.tin, api, resolveAssetUrl)}
        alt="シーン前景"
        draggable="false"
        style="width: {bgi.size.x}px; height: {bgi.size.y}px;"
      />
    {/if}

    {#each sortedItems as item (item.key)}
      {@const pos = displayPos(item)}
      {@const isDragging = draggingItemKey === item.key}
      <div
        class={[
          'field-item',
          item.kind === 'piece' ? 'field-piece' : 'field-panel',
          item.locked && 'field-item-locked',
          isDragging && 'field-item-dragging',
        ]}
        role="button"
        tabindex="0"
        aria-label={item.label}
        style="left: {pos.x}px; top: {pos.y}px; width: {item.size.x}px; height: {item.size.y}px; z-index: {item.pos.z};"
        onpointerdown={(e) => handleItemPointerDown(e, item)}
        oncontextmenu={(e) => {
          if (!canWriteField) return;
          e.preventDefault();
          e.stopPropagation();
          clearLongPress();
          openContextMenu(item, e.currentTarget);
        }}
        onkeydown={(e) => {
          if (!canWriteField) return;
          if (e.key === 'ContextMenu' || (e.shiftKey && e.key === 'F10')) {
            e.preventDefault();
            openContextMenu(item, e.currentTarget);
          }
        }}
      >
        {#if item.imageUrl}
          <img
            class="field-item-image"
            src={item.imageUrl}
            alt={item.label}
            draggable="false"
          />
        {:else if item.kind === 'piece'}
          <div class="field-item-fallback field-piece-fallback">
            <EntityAvatar src="" alt={item.label} />
          </div>
        {:else}
          {@const fallbackIconSize = Math.max(
            24,
            Math.round(Math.min(item.size.x, item.size.y) * 0.62),
          )}
          <div class="field-item-fallback" style="--np-icon-size: {fallbackIconSize}px;">
            <Icon>image</Icon>
          </div>
        {/if}

        {#if item.kind === 'piece'}
          <span class="field-piece-name" title={item.label}>{item.label}</span>
        {/if}

        {#if item.locked}
          <span class="field-lock-badge" aria-label="固定中">
            <Icon>lock</Icon>
          </span>
        {/if}

        <Ripple />
      </div>
    {/each}
  </div>
</div>

{#snippet contextActions()}
  {#if contextItem}
    <MenuItem disabled={!canWriteField} onclick={handleOpenEdit}>
      {#snippet start()}
        <Icon>edit</Icon>
      {/snippet}
      編集
    </MenuItem>
    <MenuItem disabled={!canWriteField} onclick={handleToggleLock}>
      {#snippet start()}
        <Icon>{contextItem?.locked ? 'lock_open' : 'lock'}</Icon>
      {/snippet}
      {contextItem.locked ? '固定解除' : '固定'}
    </MenuItem>
    {#if contextItem.kind === 'piece' && contextItem.character && store.canDeleteCharacter(contextItem.character)}
      <MenuItem onclick={handleOpenTransferMenu}>
        {#snippet start()}
          <Icon>swap_horiz</Icon>
        {/snippet}
        移管
      </MenuItem>
    {/if}
    <Divider />
    <MenuItem
      class="alht-destructive-item"
      disabled={!canWriteField}
      onclick={handleDeleteContextItem}
    >
      {#snippet start()}
        <Icon>delete</Icon>
      {/snippet}
      削除
    </MenuItem>
  {/if}
{/snippet}

<AdaptiveMenu
  bind:open={contextMenuOpen}
  anchor={contextAnchorEl}
  {portrait}
  headline={contextItem?.label ?? '盤面アイテム'}
  placement="auto"
  options={{ offset: 6, estimatedWidth: 168, estimatedHeight: 200 }}
  manual={true}
>
  {@render contextActions()}
</AdaptiveMenu>

<CharacterTransferMenu
  bind:open={transferMenuOpen}
  anchor={transferAnchorEl}
  {portrait}
  placement="auto"
  manual={true}
  {store}
  {api}
  character={transferCharacter}
  onTransferred={(targetName) => {
    const charName = transferCharacter?.name ?? 'キャラクター';
    onFeedback?.(`「${charName}」の所有権を ${targetName} に移管しました`);
  }}
  onError={(msg) => {
    onFeedback?.(msg);
  }}
/>

<FieldItemEditDialog
  bind:open={editDialogOpen}
  kind={editingItem?.kind ?? 'panel'}
  item={editingItem?.raw ?? null}
  label={editingItem?.label ?? ''}
  isPortrait={portrait}
  {api}
  {resolveAssetUrl}
  {canUseAssets}
  onSave={handleSaveEdit}
  onClose={() => {
    editingItem = null;
  }}
/>

<style>
  .field-viewport {
    position: relative;
    width: 100%;
    height: 100%;
    overflow: hidden;
    touch-action: none;
    user-select: none;
    background-color: var(--np-color-surface-container-lowest);
    cursor: grab;
  }

  .field-viewport:active {
    cursor: grabbing;
  }

  .field-backdrop {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center;
    filter: blur(18px);
    transform: scale(1.08);
    pointer-events: none;
    user-select: none;
    z-index: 0;
  }

  .field-stage {
    position: absolute;
    left: 50%;
    top: 50%;
    width: 0;
    height: 0;
    transform-origin: 0 0;
    will-change: transform;
    z-index: 1;
  }

  .field-bgi {
    position: absolute;
    left: 0;
    top: 0;
    transform: translate(-50%, -50%);
    object-fit: contain;
    max-width: none;
    pointer-events: none;
    user-select: none;
  }

  .field-item {
    position: absolute;
    transform: translate(-50%, -50%);
    border-radius: 0;
    overflow: hidden;
    cursor: move;
    outline: none;
    transition: left 200ms ease-out, top 200ms ease-out;
  }

  .field-piece {
    overflow: visible;
  }

  .field-piece-name {
    position: absolute;
    left: 50%;
    top: calc(100% + 4px);
    transform: translateX(-50%);
    max-width: max(100%, 10rem);
    padding: 0.125rem 0.5rem;
    border-radius: var(--np-shape-corner-full);
    background-color: color-mix(in srgb, var(--np-color-surface-container-highest) 92%, transparent);
    color: var(--np-color-on-surface);
    font-size: 0.75rem;
    font-weight: 600;
    line-height: 1.25;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    pointer-events: none;
    box-shadow: var(--np-elevation-1);
  }

  .field-item-locked {
    cursor: pointer;
  }

  .field-item-dragging {
    transition: none;
    z-index: 9999 !important;
  }

  .field-item:focus-visible {
    outline: 2px solid var(--np-color-primary);
    outline-offset: 2px;
  }

  .field-item-image {
    width: 100%;
    height: 100%;
    display: block;
    object-fit: contain;
    pointer-events: none;
    user-select: none;
  }

  .field-item-fallback {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    background-color: var(--np-color-surface-container-high);
    color: var(--np-color-on-surface-variant);
    border: 1px solid var(--np-color-outline-variant);
    border-radius: inherit;
    box-sizing: border-box;
    --np-icon-settings: 'FILL' 0, 'wght' 300, 'GRAD' 0, 'opsz' 48;
  }

  .field-lock-badge {
    position: absolute;
    top: 4px;
    right: 4px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    border-radius: var(--np-shape-corner-full);
    background-color: color-mix(in srgb, var(--np-color-surface-container-highest) 88%, transparent);
    color: var(--np-color-on-surface);
    font-size: 14px;
    pointer-events: none;
    box-shadow: var(--np-elevation-1);
  }
</style>
