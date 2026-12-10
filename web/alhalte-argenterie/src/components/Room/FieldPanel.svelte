<script lang="ts">
  import { Divider, Menu, MenuItem, Ripple, Sheet } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../lib/api';
  import {
    resolveAssetUrl as resolveTinOrUrl,
    resolveCharacterPictureUrl,
  } from '../../lib/resolvers';
  import { createThrottle, formatManifestId, type RoomStore } from '../../lib/roomStore.svelte';
  import type { CharacterView, FieldPanelItem, FieldPieceItem } from '../../lib/types';
  import {
    applyMenuPosition,
    bindManualPopoverDismiss,
    getMenuPositionStyle,
    type MenuPositionOptions,
  } from '../../utils/menuPosition';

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
  }

  let {
    store,
    api,
    resolveAssetUrl,
    scale = $bindable(1),
    panX = $bindable(0),
    panY = $bindable(0),
    minScale = 0.25,
    maxScale = 4,
    isPortrait,
    onUpdateItem,
    onDeleteItem,
  }: Props = $props();

  const LONG_PRESS_MS = 500;
  const DRAG_THRESHOLD_PX = 4;

  let viewportEl = $state<HTMLDivElement>();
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

  const activeScene = $derived(store.activeScene);
  const bgi = $derived(activeScene?.bgi);
  const characterMap = $derived(new Map(store.characters.map((c) => [c.manifestId, c])));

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
  let longPressTimer: ReturnType<typeof setTimeout> | null = null;

  function clearLongPress(): void {
    if (longPressTimer !== null) {
      clearTimeout(longPressTimer);
      longPressTimer = null;
    }
  }

  // Context menu / BottomSheet state for panel & piece actions
  let contextItem = $state<RenderableItem | null>(null);
  let contextAnchorEl = $state<HTMLElement | undefined>(undefined);
  let contextMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let contextMenuOpen = $state(false);
  let contextMenuStyle = $state('');

  const contextMenuOptions: MenuPositionOptions = {
    placement: 'auto',
    offset: 6,
    estimatedWidth: 168,
    estimatedHeight: 112,
  };

  $effect(() => {
    if (!portrait && contextMenuOpen && contextAnchorEl) {
      contextMenuStyle = getMenuPositionStyle(contextAnchorEl, contextMenuOptions);
    }
  });

  $effect(() => {
    if (!portrait && contextMenuOpen && contextMenuEl && contextAnchorEl) {
      let cleanup = applyMenuPosition(contextMenuEl, contextAnchorEl, contextMenuOptions);
      const raf = requestAnimationFrame(() => {
        if (contextMenuOpen && contextMenuEl && contextAnchorEl) {
          cleanup();
          cleanup = applyMenuPosition(contextMenuEl, contextAnchorEl, contextMenuOptions);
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

  function openContextMenu(item: RenderableItem, anchor: HTMLElement): void {
    contextItem = item;
    contextAnchorEl = anchor;
    if (!portrait) {
      contextMenuStyle = getMenuPositionStyle(anchor, contextMenuOptions);
    }
    contextMenuOpen = true;
  }

  function clampScale(next: number): number {
    return Math.min(maxScale, Math.max(minScale, next));
  }

  function zoomAtPoint(nextScaleRaw: number, clientX: number, clientY: number): void {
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
    clearLongPress();
    longPressTimer = setTimeout(() => {
      longPressTimer = null;
      if (itemDragSession && !itemDragSession.moved) {
        itemDragSession = null;
        draggingItemKey = null;
        dragPreviewPos = null;
        openContextMenu(item, anchorEl);
      }
    }, LONG_PRESS_MS);

    if (activeScene) {
      itemDragSession = {
        pointerId: event.pointerId,
        sceneId: activeScene.manifestId,
        item,
        startClientX: event.clientX,
        startClientY: event.clientY,
        startPosX: item.pos.x,
        startPosY: item.pos.y,
        moved: false,
        canDrag: !item.locked && store.canWriteRoom,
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

  async function handleToggleLock(): Promise<void> {
    if (!contextItem || !activeScene || !store.canWriteRoom) return;
    const item = contextItem;
    contextMenuOpen = false;
    emitPatch(activeScene.manifestId, item.kind, item.id, { locked: !item.locked }, true);
  }

  async function handleDeleteContextItem(): Promise<void> {
    if (!contextItem || !activeScene || !store.canWriteRoom) return;
    const item = contextItem;
    contextMenuOpen = false;
    if (onDeleteItem) {
      await onDeleteItem(item.kind, item.id);
      return;
    }
    const legacyPrefix = item.kind === 'panel' ? `panels.${item.id}` : `pieces.${item.id}`;
    const argPrefix = `argenterie.field.${item.kind}.${item.id}`;
    const deleteKeys =
      item.kind === 'panel'
        ? [
            `${legacyPrefix}.mimetype`,
            `${legacyPrefix}.tin`,
            `${legacyPrefix}.locked`,
            `${legacyPrefix}.size.x`,
            `${legacyPrefix}.size.y`,
            `${legacyPrefix}.pos.x`,
            `${legacyPrefix}.pos.y`,
            `${legacyPrefix}.pos.z`,
            `${argPrefix}.mimetype`,
            `${argPrefix}.tin`,
            `${argPrefix}.locked`,
            `${argPrefix}.size.x`,
            `${argPrefix}.size.y`,
            `${argPrefix}.pos.x`,
            `${argPrefix}.pos.y`,
            `${argPrefix}.pos.z`,
          ]
        : [
            `${legacyPrefix}.linkedTo`,
            `${legacyPrefix}.linked_to`,
            `${legacyPrefix}.locked`,
            `${legacyPrefix}.size.x`,
            `${legacyPrefix}.size.y`,
            `${legacyPrefix}.pos.x`,
            `${legacyPrefix}.pos.y`,
            `${legacyPrefix}.pos.z`,
            `${argPrefix}.linked-to`,
            `${argPrefix}.linkedTo`,
            `${argPrefix}.linked_to`,
            `${argPrefix}.locked`,
            `${argPrefix}.size.x`,
            `${argPrefix}.size.y`,
            `${argPrefix}.pos.x`,
            `${argPrefix}.pos.y`,
            `${argPrefix}.pos.z`,
          ];
    await store.mutateState(activeScene.tabletopStateAddr, {}, deleteKeys);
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
  <div
    class="field-stage"
    style="transform: translate({panX}px, {panY}px) scale({scale});"
  >
    {#if bgi}
      <img
        class="field-bgi"
        src={resolveTinOrUrl(bgi.tin, api, resolveAssetUrl)}
        alt="シーン背景"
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
          e.preventDefault();
          e.stopPropagation();
          clearLongPress();
          openContextMenu(item, e.currentTarget);
        }}
        onkeydown={(e) => {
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
        {:else}
          <div class="field-item-fallback">
            <Icon>{item.kind === 'piece' ? 'person' : 'image'}</Icon>
          </div>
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
    <MenuItem disabled={!store.canWriteRoom} onclick={handleToggleLock}>
      {#snippet start()}
        <Icon>{contextItem?.locked ? 'lock_open' : 'lock'}</Icon>
      {/snippet}
      {contextItem.locked ? '固定解除' : '固定'}
    </MenuItem>
    <Divider />
    <MenuItem
      class="field-action-destructive"
      disabled={!store.canWriteRoom}
      onclick={handleDeleteContextItem}
    >
      {#snippet start()}
        <Icon>delete</Icon>
      {/snippet}
      削除
    </MenuItem>
  {/if}
{/snippet}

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
    headline={contextItem?.label ?? '盤面アイテム'}
  >
    <div class="field-sheet-actions">
      {@render contextActions()}
    </div>
  </Sheet>
{/if}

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

  .field-stage {
    position: absolute;
    left: 50%;
    top: 50%;
    width: 0;
    height: 0;
    transform-origin: 0 0;
    will-change: transform;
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
    border-radius: var(--np-shape-corner-medium);
    overflow: hidden;
    cursor: move;
    outline: none;
    transition: left 200ms ease-out, top 200ms ease-out;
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

  .field-sheet-actions {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  :global(.field-action-destructive) {
    --np-item-headline-text-color: var(--np-color-error);
    --np-item-leading-icon-color: var(--np-color-error);
    color: var(--np-color-error);
  }
</style>
