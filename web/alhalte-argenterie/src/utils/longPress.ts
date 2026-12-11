/**
 * Lightweight long-press timer helper shared across touch/pointer menus
 * (AssetPickerModal, FieldPanel, LogMessageItem, SceneSplitModal).
 */
export interface LongPressController {
  start: (onTrigger: () => void, origin?: { x: number; y: number }) => void;
  move: (x: number, y: number, thresholdPx?: number) => void;
  cancel: () => void;
  readonly active: boolean;
}

export function createLongPress(delayMs = 450): LongPressController {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let originX = 0;
  let originY = 0;

  function cancel(): void {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  }

  function start(onTrigger: () => void, origin?: { x: number; y: number }): void {
    cancel();
    originX = origin?.x ?? 0;
    originY = origin?.y ?? 0;
    timer = setTimeout(() => {
      timer = null;
      onTrigger();
    }, delayMs);
  }

  function move(x: number, y: number, thresholdPx = 10): void {
    if (timer === null) return;
    if (Math.hypot(x - originX, y - originY) > thresholdPx) {
      cancel();
    }
  }

  return {
    start,
    move,
    cancel,
    get active() {
      return timer !== null;
    },
  };
}
