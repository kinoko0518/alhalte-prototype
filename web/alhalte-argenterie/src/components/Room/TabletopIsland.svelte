<script lang="ts">
  import { IconButton, MenuItem } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import { usePortrait } from '../../utils/viewport.svelte';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';

  interface Props {
    logOpen?: boolean;
    canWrite?: boolean;
    isPortrait?: boolean;
    onZoomIn?: () => void;
    onZoomOut?: () => void;
    onToggleLog?: () => void;
    onAddPanel?: () => void;
  }

  let {
    logOpen = $bindable(false),
    canWrite = true,
    isPortrait,
    onZoomIn,
    onZoomOut,
    onToggleLog,
    onAddPanel,
  }: Props = $props();

  const portraitState = usePortrait(() => isPortrait);
  const portrait = $derived(portraitState.current);

  let editMenuOpen = $state(false);
  let pencilAnchorEl = $state<HTMLElement | undefined>(undefined);
  let wasOpenOnDown = false;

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

  <!-- Detached pencil pill (only shown when user can add panels) -->
  {#if canWrite}
    <div class="tabletop-pencil-pill">
      <IconButton
        bind:element={pencilAnchorEl}
        variant="text"
        size="s"
        aria-label="盤面編集メニュー"
        onpointerdown={handlePencilPointerDown}
        onclick={handlePencilClick}
      >
        <Icon>edit</Icon>
      </IconButton>
    </div>
  {/if}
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
{/snippet}

<AdaptiveMenu
  bind:open={editMenuOpen}
  anchor={pencilAnchorEl}
  {portrait}
  headline="盤面に追加"
  placement="top-end"
  options={{ offset: 6, estimatedWidth: 168, estimatedHeight: 112 }}
>
  {#if portrait}
    <div class="tabletop-sheet-actions">
      {@render editMenuItems()}
    </div>
  {:else}
    {@render editMenuItems()}
  {/if}
</AdaptiveMenu>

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
