<script lang="ts">
  import { IconButton, Menu, MenuItem, Sheet } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import {
    applyMenuPosition,
    getMenuPositionStyle,
    type MenuPositionOptions,
  } from '../../utils/menuPosition';

  interface Props {
    logOpen?: boolean;
    canWrite?: boolean;
    isPortrait?: boolean;
    onZoomIn?: () => void;
    onZoomOut?: () => void;
    onToggleLog?: () => void;
    onAddPanel?: () => void;
    onPlacePiece?: () => void;
  }

  let {
    logOpen = $bindable(false),
    canWrite = true,
    isPortrait,
    onZoomIn,
    onZoomOut,
    onToggleLog,
    onAddPanel,
    onPlacePiece,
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

  let editMenuOpen = $state(false);
  let editMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let pencilAnchorEl = $state<HTMLElement | undefined>(undefined);
  let editMenuStyle = $state('');
  let wasOpenOnDown = false;

  const menuOptions: MenuPositionOptions = {
    placement: 'top-end',
    offset: 6,
    estimatedWidth: 168,
    estimatedHeight: 112,
  };

  $effect(() => {
    if (!portrait && editMenuOpen && pencilAnchorEl) {
      editMenuStyle = getMenuPositionStyle(pencilAnchorEl, menuOptions);
    }
  });

  $effect(() => {
    if (!portrait && editMenuOpen && editMenuEl && pencilAnchorEl) {
      let cleanup = applyMenuPosition(editMenuEl, pencilAnchorEl, menuOptions);
      const raf = requestAnimationFrame(() => {
        if (editMenuOpen && editMenuEl && pencilAnchorEl) {
          cleanup();
          cleanup = applyMenuPosition(editMenuEl, pencilAnchorEl, menuOptions);
        }
      });
      return () => {
        cancelAnimationFrame(raf);
        cleanup();
      };
    }
  });

  function handlePencilPointerDown(): void {
    wasOpenOnDown = editMenuOpen;
  }

  function handlePencilClick(): void {
    if (wasOpenOnDown) {
      wasOpenOnDown = false;
      editMenuOpen = false;
      return;
    }
    wasOpenOnDown = false;
    if (!portrait && pencilAnchorEl) {
      editMenuStyle = getMenuPositionStyle(pencilAnchorEl, menuOptions);
    }
    editMenuOpen = true;
  }

  function handleLogToggle(): void {
    if (onToggleLog) {
      onToggleLog();
    } else {
      logOpen = !logOpen;
    }
  }
</script>

<aside class="tabletop-island-group" aria-label="盤面・ログ操作">
  <!-- Main vertical pill: +, < (primary filled), - -->
  <div class="tabletop-main-pill">
    <IconButton
      variant="text"
      size="s"
      aria-label="拡大"
      onclick={() => onZoomIn?.()}
    >
      <Icon>add</Icon>
    </IconButton>

    <IconButton
      variant="filled"
      size="s"
      aria-label={logOpen ? 'ログパネルを閉じる' : 'ログパネルを開く'}
      onclick={handleLogToggle}
    >
      <Icon>{logOpen ? 'chevron_right' : 'chevron_left'}</Icon>
    </IconButton>

    <IconButton
      variant="text"
      size="s"
      aria-label="縮小"
      onclick={() => onZoomOut?.()}
    >
      <Icon>remove</Icon>
    </IconButton>
  </div>

  <!-- Detached pencil pill -->
  <div class="tabletop-pencil-pill">
    <IconButton
      bind:element={pencilAnchorEl}
      variant="text"
      size="s"
      aria-label="盤面編集メニュー"
      disabled={!canWrite}
      onpointerdown={handlePencilPointerDown}
      onclick={handlePencilClick}
    >
      <Icon>edit</Icon>
    </IconButton>
  </div>
</aside>

{#snippet editMenuItems()}
  <MenuItem
    disabled={!canWrite}
    onclick={() => {
      editMenuOpen = false;
      onAddPanel?.();
    }}
  >
    {#snippet start()}
      <Icon>add_photo_alternate</Icon>
    {/snippet}
    パネルを追加
  </MenuItem>
  <MenuItem
    disabled={!canWrite}
    onclick={() => {
      editMenuOpen = false;
      onPlacePiece?.();
    }}
  >
    {#snippet start()}
      <Icon>person_pin_circle</Icon>
    {/snippet}
    駒を配置
  </MenuItem>
{/snippet}

{#if !portrait}
  <Menu
    bind:open={editMenuOpen}
    bind:element={editMenuEl}
    anchor={pencilAnchorEl}
    style={editMenuStyle || undefined}
  >
    {@render editMenuItems()}
  </Menu>
{:else}
  <Sheet bind:open={editMenuOpen} placement="bottom" headline="盤面に追加">
    <div class="tabletop-sheet-actions">
      {@render editMenuItems()}
    </div>
  </Sheet>
{/if}

<style>
  .tabletop-island-group {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.5rem;
  }

  .tabletop-main-pill,
  .tabletop-pencil-pill {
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

  .tabletop-sheet-actions {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }
</style>
