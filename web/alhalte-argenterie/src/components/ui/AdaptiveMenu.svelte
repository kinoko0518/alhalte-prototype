<script lang="ts">
  import type { Snippet } from 'svelte';
  import { Menu, Sheet } from 'noph-ui';
  import {
    applyMenuPosition,
    bindManualPopoverDismiss,
    getMenuPositionStyle,
    type MenuPlacement,
    type MenuPositionOptions,
  } from '../../utils/menuPosition';

  interface Props {
    open?: boolean;
    anchor?: HTMLElement | null;
    portrait?: boolean;
    headline?: string;
    placement?: MenuPlacement;
    options?: MenuPositionOptions;
    /**
     * Use `popover="manual"` + `bindManualPopoverDismiss` for menus triggered
     * by long-press or `contextmenu` so releasing the pointer does not trigger
     * HTML Popover auto light-dismiss.
     */
    manual?: boolean;
    role?: 'menu' | 'dialog' | 'listbox';
    ariaLabel?: string;
    class?: string;
    sheetClass?: string;
    onClose?: () => void;
    children?: Snippet;
  }

  let {
    open = $bindable(false),
    anchor,
    portrait = false,
    headline,
    placement = 'auto',
    options,
    manual = false,
    role = 'menu',
    ariaLabel,
    class: menuClass,
    sheetClass,
    onClose,
    children,
  }: Props = $props();

  let menuEl = $state<HTMLDivElement | undefined>(undefined);
  // Keep persistent inline style across close so exit animation never jumps to (0, 0).
  let menuStyle = $state('');

  const resolvedOptions = $derived<MenuPositionOptions>({
    placement,
    ...options,
  });

  $effect(() => {
    if (!portrait && open && anchor) {
      menuStyle = getMenuPositionStyle(anchor, resolvedOptions);
    }
  });

  $effect(() => {
    if (!portrait && open && menuEl && anchor) {
      const opts = resolvedOptions;
      let cleanup = applyMenuPosition(menuEl, anchor, opts);
      const raf = requestAnimationFrame(() => {
        if (open && menuEl && anchor) {
          cleanup();
          cleanup = applyMenuPosition(menuEl, anchor, opts);
        }
      });
      const dismissCleanup = manual
        ? bindManualPopoverDismiss(menuEl, () => {
            open = false;
            onClose?.();
          })
        : undefined;
      return () => {
        cancelAnimationFrame(raf);
        cleanup();
        dismissCleanup?.();
      };
    }
  });
</script>

{#if portrait}
  <Sheet
    bind:open
    placement="bottom"
    {headline}
    class={sheetClass}
    onclose={() => {
      if (open) open = false;
      onClose?.();
    }}
  >
    {@render children?.()}
  </Sheet>
{:else}
  <Menu
    popover={manual ? 'manual' : 'auto'}
    {role}
    aria-label={ariaLabel}
    bind:open
    bind:element={menuEl}
    anchor={anchor ?? undefined}
    class={menuClass}
    style={menuStyle || undefined}
    ontoggle={(event) => {
      if (event.newState === 'closed') {
        onClose?.();
      }
    }}
  >
    {@render children?.()}
  </Menu>
{/if}
