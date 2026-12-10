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

  return {
    get current() {
      return override?.() ?? mediaPortrait;
    },
  };
}
