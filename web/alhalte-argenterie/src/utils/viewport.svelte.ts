/**
 * Reactive viewport portrait detector shared across Room components.
 *
 * Accepts an optional getter for a parent-supplied `isPortrait` prop so
 * components can either inherit orientation from `RoomView` or detect it
 * standalone when mounted independently.
 */
export function usePortrait(override?: () => boolean | undefined): {
  readonly current: boolean;
} {
  let mediaPortrait = $state(false);

  $effect(() => {
    if (typeof window === 'undefined') return;
    const mq = window.matchMedia('(orientation: portrait)');
    const sync = () => {
      mediaPortrait =
        mq.matches || window.innerWidth < window.innerHeight || window.innerWidth < 768;
    };
    sync();
    mq.addEventListener('change', sync);
    window.addEventListener('resize', sync);
    return () => {
      mq.removeEventListener('change', sync);
      window.removeEventListener('resize', sync);
    };
  });

  return {
    get current() {
      return override?.() ?? mediaPortrait;
    },
  };
}

/**
 * Tracks `window.visualViewport` (with `window.innerHeight` fallback) and syncs
 * `--alht-vv-height` and `--alht-vv-top` onto `document.documentElement` so
 * fixed/top-layer containers (such as the portrait LogPanel Sheet on Mobile
 * Firefox) stay flush with the top edge of the software keyboard.
 */
export function useVisualViewport(): {
  readonly height: number;
  readonly offsetTop: number;
} {
  let height = $state(typeof window !== 'undefined' ? window.innerHeight : 0);
  let offsetTop = $state(0);

  $effect(() => {
    if (typeof window === 'undefined' || typeof document === 'undefined') return;
    const vv = window.visualViewport;
    const root = document.documentElement;

    const sync = () => {
      const nextHeight = Math.round(vv?.height ?? window.innerHeight);
      const nextTop = Math.round(vv?.offsetTop ?? 0);
      height = nextHeight;
      offsetTop = nextTop;
      if (nextHeight > 0) {
        root.style.setProperty('--alht-vv-height', `${nextHeight}px`);
        root.style.setProperty('--alht-vv-top', `${Math.max(0, nextTop)}px`);
      }
    };

    sync();
    vv?.addEventListener('resize', sync);
    vv?.addEventListener('scroll', sync);
    window.addEventListener('resize', sync);

    return () => {
      vv?.removeEventListener('resize', sync);
      vv?.removeEventListener('scroll', sync);
      window.removeEventListener('resize', sync);
      root.style.removeProperty('--alht-vv-height');
      root.style.removeProperty('--alht-vv-top');
    };
  });

  return {
    get height() {
      return height;
    },
    get offsetTop() {
      return offsetTop;
    },
  };
}
