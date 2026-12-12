/**
 * Viewport-clamped fixed positioning and manual light-dismiss helpers for
 * `noph-ui` `<Menu>` / `<Sheet>` popovers (overrides UA `[popover] { inset: 0 }`
 * and CSS Anchor Positioning fallbacks consistently across all browsers).
 */

export type MenuPlacement =
  | 'bottom'
  | 'bottom-start'
  | 'bottom-end'
  | 'top'
  | 'top-start'
  | 'top-end'
  | 'auto';

export interface MenuPositionOptions {
  /** Desired placement relative to anchor. Default: 'auto' */
  placement?: MenuPlacement;
  /** Distance in pixels between anchor and menu. Default: 4 */
  offset?: number;
  /** Minimum distance in pixels from viewport edges. Default: 8 */
  margin?: number;
  /** Estimated menu width in px before measurement. Default: 180 */
  estimatedWidth?: number;
  /** Estimated menu height in px before measurement. Default: 200 */
  estimatedHeight?: number;
}

export interface ComputedMenuPosition {
  top?: number;
  bottom?: number;
  left?: number;
  right?: number;
  maxHeight?: number;
  isTop: boolean;
  styleString: string;
}

interface StyleDecl {
  property: string;
  value: string;
}

function buildMenuDeclarations(result: ComputedMenuPosition): StyleDecl[] {
  const pin = (v: number | undefined): string => (v === undefined ? 'auto' : `${v}px`);
  const decls: StyleDecl[] = [
    { property: 'position', value: 'fixed' },
    { property: 'inset', value: 'unset' },
    { property: 'top', value: pin(result.top) },
    { property: 'bottom', value: pin(result.bottom) },
    { property: 'left', value: pin(result.left) },
    { property: 'right', value: pin(result.right) },
    { property: 'margin', value: '0' },
    { property: 'position-area', value: 'none' },
    { property: 'position-try-fallbacks', value: 'none' },
    { property: 'align-self', value: 'unset' },
    { property: 'justify-self', value: 'unset' },
  ];
  if (result.maxHeight !== undefined) {
    decls.push({ property: 'max-height', value: `${result.maxHeight}px` });
    decls.push({ property: 'overflow-y', value: 'auto' });
  }
  return decls;
}

function serializeDeclarations(result: ComputedMenuPosition): string {
  return (
    buildMenuDeclarations(result)
      .map(({ property, value }) => `${property}: ${value} !important`)
      .join('; ') + ';'
  );
}

function clampHorizontal(raw: number, vw: number, menuWidth: number, margin: number): number {
  let clamped = Math.max(margin, Math.round(raw));
  if (vw >= menuWidth + margin * 2) {
    clamped = Math.min(clamped, vw - menuWidth - margin);
  }
  return clamped;
}

/** Calculates fixed viewport coordinates for a menu anchored to `anchor`. */
export function computeMenuPosition(
  anchor: HTMLElement | null | undefined,
  menu?: HTMLElement | null,
  options: MenuPositionOptions = {},
): ComputedMenuPosition {
  const offset = options.offset ?? 4;
  const margin = options.margin ?? 8;
  const estimatedWidth = options.estimatedWidth ?? 180;
  const estimatedHeight = options.estimatedHeight ?? 200;

  const vw =
    typeof window !== 'undefined'
      ? window.innerWidth || document.documentElement?.clientWidth || 1024
      : 1024;
  const vh =
    typeof window !== 'undefined'
      ? window.innerHeight || document.documentElement?.clientHeight || 768
      : 768;

  if (!anchor) {
    const fallback: ComputedMenuPosition = { top: margin, left: margin, isTop: false, styleString: '' };
    return { ...fallback, styleString: serializeDeclarations(fallback) };
  }

  const anchorRect = anchor.getBoundingClientRect();
  const menuRect = menu?.getBoundingClientRect();
  const menuWidth = menuRect && menuRect.width > 0 ? menuRect.width : menu?.offsetWidth || estimatedWidth;
  const menuHeight =
    menuRect && menuRect.height > 0 ? menuRect.height : menu?.offsetHeight || estimatedHeight;

  const placement = options.placement ?? 'auto';
  const spaceBelow = vh - anchorRect.bottom - offset - margin;
  const spaceAbove = anchorRect.top - offset - margin;

  let isTop: boolean;
  if (placement.startsWith('top')) {
    isTop = !(spaceAbove < menuHeight && spaceBelow >= menuHeight);
  } else if (placement.startsWith('bottom')) {
    isTop = spaceBelow < menuHeight && spaceAbove >= menuHeight;
  } else {
    isTop = spaceBelow < menuHeight && spaceAbove > spaceBelow;
  }

  const top = isTop ? undefined : Math.round(anchorRect.bottom + offset);
  const bottom = isTop ? Math.round(vh - anchorRect.top + offset) : undefined;
  const maxHeight = Math.max(0, Math.floor(isTop ? spaceAbove : spaceBelow));

  let left: number | undefined;
  let right: number | undefined;
  if (placement.endsWith('-end') || (!placement.endsWith('-start') && anchorRect.left + menuWidth > vw - margin)) {
    right = clampHorizontal(vw - anchorRect.right, vw, menuWidth, margin);
  } else {
    left = clampHorizontal(anchorRect.left, vw, menuWidth, margin);
  }

  const result: ComputedMenuPosition = { top, bottom, left, right, maxHeight, isTop, styleString: '' };
  return { ...result, styleString: serializeDeclarations(result) };
}

/** Returns an inline `style` attribute string positioning a menu relative to `anchor`. */
export function getMenuPositionStyle(
  anchor: HTMLElement | null | undefined,
  options: MenuPositionOptions = {},
): string {
  return computeMenuPosition(anchor, undefined, options).styleString;
}

/** Applies menu positioning to `menu` and updates on viewport resize/scroll. */
export function applyMenuPosition(
  menu: HTMLElement | null | undefined,
  anchor: HTMLElement | null | undefined,
  options: MenuPositionOptions = {},
): () => void {
  if (!menu) return () => {};

  const update = () => {
    if (!menu || !anchor) return;
    const result = computeMenuPosition(anchor, menu, options);
    for (const { property, value } of buildMenuDeclarations(result)) {
      menu.style.setProperty(property, value, 'important');
    }
  };

  update();

  if (typeof window !== 'undefined') {
    window.addEventListener('resize', update);
    window.addEventListener('scroll', update, true);
    return () => {
      window.removeEventListener('resize', update);
      window.removeEventListener('scroll', update, true);
    };
  }
  return () => {};
}

/**
 * Coordinates `pointerdown` + `click` on a trigger button for a `popover="auto"`
 * menu so clicking the trigger while open closes cleanly instead of immediately reopening.
 */
export function createPopoverToggle(getOpen: () => boolean, setOpen: (next: boolean) => void) {
  let wasOpenOnDown = false;
  return {
    onpointerdown(): void {
      wasOpenOnDown = getOpen();
    },
    toggle(): void {
      const next = !wasOpenOnDown;
      wasOpenOnDown = false;
      setOpen(next);
    },
  };
}

/** Switches a `<dialog>` element's `closedby` attribute/property to `"closerequest"`. */
export function setDialogCloseRequest(sheet: HTMLDialogElement): void {
  sheet.setAttribute('closedby', 'closerequest');
  const dlg = sheet as HTMLDialogElement & { closedBy?: string };
  if ('closedBy' in dlg) {
    try {
      dlg.closedBy = 'closerequest';
    } catch {
      // Ignore read-only implementations
    }
  }
}

/** Attaches outside-`pointerdown` and `Escape` dismissal for `popover="manual"` menus. */
export function bindManualPopoverDismiss(
  menu: HTMLElement | null | undefined,
  onDismiss: () => void,
): () => void {
  if (!menu || typeof document === 'undefined') return () => {};

  let armed = false;
  const armTimer = setTimeout(() => {
    armed = true;
  }, 0);

  const handlePointerDown = (event: PointerEvent) => {
    if (!armed) return;
    const path = typeof event.composedPath === 'function' ? event.composedPath() : [];
    const target = event.target as Node | null;
    if (path.includes(menu) || (target && menu.contains(target))) return;
    onDismiss();
  };

  const handleKeyDown = (event: KeyboardEvent) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onDismiss();
    }
  };

  document.addEventListener('pointerdown', handlePointerDown, true);
  document.addEventListener('keydown', handleKeyDown, true);

  return () => {
    clearTimeout(armTimer);
    document.removeEventListener('pointerdown', handlePointerDown, true);
    document.removeEventListener('keydown', handleKeyDown, true);
  };
}

/** Prevents premature dismissal on modal `<dialog>` bottom sheets opened via long-press/`contextmenu`. */
export function bindManualSheetDismiss(
  sheet: HTMLDialogElement | null | undefined,
  onDismiss: () => void,
): () => void {
  if (!sheet || typeof document === 'undefined') return () => {};

  setDialogCloseRequest(sheet);

  let armed = false;
  let armedBackdropDown = false;
  const armTimer = setTimeout(() => {
    armed = true;
  }, 0);

  const handlePointerDown = (event: PointerEvent) => {
    if (!armed) {
      armedBackdropDown = false;
      return;
    }
    armedBackdropDown = event.target === sheet;
  };

  const handleClick = (event: MouseEvent) => {
    if (event.target !== sheet) return;
    if (!armed || !armedBackdropDown) {
      event.preventDefault();
      event.stopImmediatePropagation();
      return;
    }
    armedBackdropDown = false;
    onDismiss();
  };

  sheet.addEventListener('pointerdown', handlePointerDown, true);
  sheet.addEventListener('click', handleClick, true);

  return () => {
    clearTimeout(armTimer);
    sheet.removeEventListener('pointerdown', handlePointerDown, true);
    sheet.removeEventListener('click', handleClick, true);
  };
}
