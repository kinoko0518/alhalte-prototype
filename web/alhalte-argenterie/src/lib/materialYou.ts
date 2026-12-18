import {
  QuantizerCelebi,
  Score,
  argbFromRgb,
  hexFromArgb,
  themeFromSourceColor,
} from '@material/material-color-utilities';

/** Default Argenterie slate-blue seed color (`#4f6d8c`) used when no BGI is set. */
export const DEFAULT_SEED_ARGB = 0xff4f6d8c;

/** LocalStorage key for persisting the last room's Material You seed ARGB across reloads. */
export const LAST_THEME_SEED_STORAGE_KEY = 'alhalte:last-theme-seed:v1';

const MAX_SAMPLE_DIMENSION = 128;

/** Reads the persisted Material You seed ARGB color from `localStorage`, if available. */
export function loadCachedThemeSeedArgb(
  storage?: Pick<Storage, 'getItem'> | null,
): number | null {
  let store: Pick<Storage, 'getItem'> | null = null;
  if (storage !== undefined) {
    store = storage;
  } else if (typeof window !== 'undefined') {
    try {
      store = window.localStorage;
    } catch {
      store = null;
    }
  }
  if (!store) return null;
  try {
    const raw = store.getItem(LAST_THEME_SEED_STORAGE_KEY);
    if (!raw) return null;
    const parsed = Number.parseInt(raw, 10);
    if (!Number.isFinite(parsed)) return null;
    return parsed >>> 0;
  } catch {
    return null;
  }
}

/** Persists a Material You seed ARGB color to `localStorage`. */
export function saveCachedThemeSeedArgb(
  sourceArgb: number,
  storage?: Pick<Storage, 'setItem'> | null,
): void {
  if (!Number.isFinite(sourceArgb)) return;
  let store: Pick<Storage, 'setItem'> | null = null;
  if (storage !== undefined) {
    store = storage;
  } else if (typeof window !== 'undefined') {
    try {
      store = window.localStorage;
    } catch {
      store = null;
    }
  }
  if (!store) return;
  try {
    store.setItem(LAST_THEME_SEED_STORAGE_KEY, String(sourceArgb >>> 0));
  } catch {
    // Ignore storage quota or private-mode errors
  }
}

/** Restores the last cached Material You theme (falling back to `DEFAULT_SEED_ARGB`). */
export function restoreCachedMaterialYouTheme(
  target: HTMLElement | null = typeof document !== 'undefined' ? document.documentElement : null,
  storage?: Pick<Storage, 'getItem'> | null,
): number {
  const seed = loadCachedThemeSeedArgb(storage) ?? DEFAULT_SEED_ARGB;
  applyMaterialYouFromArgb(seed, target);
  return seed;
}

/**
 * Extracts a Material You seed ARGB color from an RGBA pixel buffer
 * (`Uint8ClampedArray` from Canvas `ImageData.data`).
 */
export function extractSeedArgbFromPixels(rgbaPixels: Uint8ClampedArray): number {
  const argbPixels: number[] = [];
  for (let i = 0; i + 3 < rgbaPixels.length; i += 4) {
    const a = rgbaPixels[i + 3];
    if (a < 128) continue;
    argbPixels.push(argbFromRgb(rgbaPixels[i], rgbaPixels[i + 1], rgbaPixels[i + 2]));
  }
  if (argbPixels.length === 0) {
    return DEFAULT_SEED_ARGB;
  }
  const quantized = QuantizerCelebi.quantize(argbPixels, 128);
  const ranked = Score.score(quantized, {
    desired: 1,
    fallbackColorARGB: DEFAULT_SEED_ARGB,
  });
  return ranked[0] ?? DEFAULT_SEED_ARGB;
}

/**
 * Downsamples an `HTMLImageElement` onto an offscreen 128x128 max `<canvas>`
 * and extracts the dominant Material You seed color.
 */
function extractSeedArgbFromImage(img: HTMLImageElement): number {
  const naturalW = img.naturalWidth || img.width;
  const naturalH = img.naturalHeight || img.height;
  if (!naturalW || !naturalH || typeof document === 'undefined') {
    return DEFAULT_SEED_ARGB;
  }

  const scale = Math.min(1, MAX_SAMPLE_DIMENSION / Math.max(naturalW, naturalH));
  const width = Math.max(1, Math.round(naturalW * scale));
  const height = Math.max(1, Math.round(naturalH * scale));

  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) {
    return DEFAULT_SEED_ARGB;
  }

  try {
    ctx.drawImage(img, 0, 0, width, height);
    const imageData = ctx.getImageData(0, 0, width, height);
    return extractSeedArgbFromPixels(imageData.data);
  } catch {
    // Tainted canvas or unsupported 2D context in test environment
    return DEFAULT_SEED_ARGB;
  }
}

function lightDark(lightArgb: number, darkArgb: number): string {
  return `light-dark(${hexFromArgb(lightArgb)}, ${hexFromArgb(darkArgb)})`;
}

/**
 * Computes Material 3 Expressive `--np-color-*` CSS custom property values
 * using `light-dark(...)` from an ARGB seed color.
 */
function computeMaterialYouTokens(sourceArgb: number): Record<string, string> {
  const theme = themeFromSourceColor(sourceArgb);
  const light = theme.schemes.light;
  const dark = theme.schemes.dark;
  const neutral = theme.palettes.neutral;

  return {
    '--np-color-primary': lightDark(light.primary, dark.primary),
    '--np-color-on-primary': lightDark(light.onPrimary, dark.onPrimary),
    '--np-color-primary-container': lightDark(light.primaryContainer, dark.primaryContainer),
    '--np-color-on-primary-container': lightDark(
      light.onPrimaryContainer,
      dark.onPrimaryContainer,
    ),
    '--np-color-secondary': lightDark(light.secondary, dark.secondary),
    '--np-color-on-secondary': lightDark(light.onSecondary, dark.onSecondary),
    '--np-color-secondary-container': lightDark(
      light.secondaryContainer,
      dark.secondaryContainer,
    ),
    '--np-color-on-secondary-container': lightDark(
      light.onSecondaryContainer,
      dark.onSecondaryContainer,
    ),
    '--np-color-tertiary': lightDark(light.tertiary, dark.tertiary),
    '--np-color-on-tertiary': lightDark(light.onTertiary, dark.onTertiary),
    '--np-color-tertiary-container': lightDark(light.tertiaryContainer, dark.tertiaryContainer),
    '--np-color-on-tertiary-container': lightDark(
      light.onTertiaryContainer,
      dark.onTertiaryContainer,
    ),
    '--np-color-error': lightDark(light.error, dark.error),
    '--np-color-on-error': lightDark(light.onError, dark.onError),
    '--np-color-error-container': lightDark(light.errorContainer, dark.errorContainer),
    '--np-color-on-error-container': lightDark(light.onErrorContainer, dark.onErrorContainer),
    '--np-color-background': lightDark(light.background, dark.background),
    '--np-color-on-background': lightDark(light.onBackground, dark.onBackground),
    '--np-color-surface': lightDark(light.surface, dark.surface),
    '--np-color-on-surface': lightDark(light.onSurface, dark.onSurface),
    '--np-color-surface-variant': lightDark(light.surfaceVariant, dark.surfaceVariant),
    '--np-color-on-surface-variant': lightDark(light.onSurfaceVariant, dark.onSurfaceVariant),
    '--np-color-surface-dim': lightDark(neutral.tone(87), neutral.tone(6)),
    '--np-color-surface-bright': lightDark(neutral.tone(98), neutral.tone(24)),
    '--np-color-surface-container-lowest': lightDark(neutral.tone(100), neutral.tone(4)),
    '--np-color-surface-container-low': lightDark(neutral.tone(96), neutral.tone(10)),
    '--np-color-surface-container': lightDark(neutral.tone(94), neutral.tone(12)),
    '--np-color-surface-container-high': lightDark(neutral.tone(92), neutral.tone(17)),
    '--np-color-surface-container-highest': lightDark(neutral.tone(90), neutral.tone(22)),
    '--np-color-outline': lightDark(light.outline, dark.outline),
    '--np-color-outline-variant': lightDark(light.outlineVariant, dark.outlineVariant),
    '--np-color-inverse-surface': lightDark(light.inverseSurface, dark.inverseSurface),
    '--np-color-inverse-on-surface': lightDark(light.inverseOnSurface, dark.inverseOnSurface),
    '--np-color-inverse-primary': lightDark(light.inversePrimary, dark.inversePrimary),
    '--np-color-surface-tint': lightDark(light.primary, dark.primary),
  };
}

/**
 * Generates and applies Material 3 Expressive `--np-color-*` CSS custom properties
 * onto `target` (defaults to `document.documentElement`).
 */
export function applyMaterialYouFromArgb(
  sourceArgb: number,
  target: HTMLElement | null = typeof document !== 'undefined' ? document.documentElement : null,
): Record<string, string> {
  const tokens = computeMaterialYouTokens(sourceArgb);
  if (target) {
    for (const [prop, val] of Object.entries(tokens)) {
      target.style.setProperty(prop, val);
    }
  }
  return tokens;
}

/**
 * Collects the currently active Material You `--np-color-*` CSS custom properties from
 * `target` (falling back to the default Argenterie palette when unset).
 */
export function collectActiveMaterialYouTokens(
  target: HTMLElement | null = typeof document !== 'undefined' ? document.documentElement : null,
): Record<string, string> {
  const fallback = computeMaterialYouTokens(DEFAULT_SEED_ARGB);
  if (!target) return fallback;
  const out: Record<string, string> = {};
  for (const [prop, defaultVal] of Object.entries(fallback)) {
    const live = target.style.getPropertyValue(prop).trim();
    out[prop] = live || defaultVal;
  }
  return out;
}

/**
 * Loads an image URL, extracts a Material You seed color (falling back to
 * `DEFAULT_SEED_ARGB` when absent or unreadable), and applies the theme tokens.
 */
export async function applyMaterialYouFromImageUrl(
  url: string | null | undefined,
  target: HTMLElement | null = typeof document !== 'undefined' ? document.documentElement : null,
): Promise<number> {
  const persistIfRoot = (seed: number) => {
    if (typeof document !== 'undefined' && target === document.documentElement) {
      saveCachedThemeSeedArgb(seed);
    }
  };

  if (!url || typeof Image === 'undefined') {
    applyMaterialYouFromArgb(DEFAULT_SEED_ARGB, target);
    persistIfRoot(DEFAULT_SEED_ARGB);
    return DEFAULT_SEED_ARGB;
  }

  return new Promise<number>((resolve) => {
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.onload = () => {
      const seed = extractSeedArgbFromImage(img);
      applyMaterialYouFromArgb(seed, target);
      persistIfRoot(seed);
      resolve(seed);
    };
    img.onerror = () => {
      applyMaterialYouFromArgb(DEFAULT_SEED_ARGB, target);
      persistIfRoot(DEFAULT_SEED_ARGB);
      resolve(DEFAULT_SEED_ARGB);
    };
    img.src = url;
  });
}

/** Sets or clears `data-theme` on `target` (`light` | `dark` | `auto`) for `noph-ui`. */
export function setColorThemeMode(
  mode: 'light' | 'dark' | 'auto',
  target: HTMLElement | null = typeof document !== 'undefined' ? document.documentElement : null,
): void {
  if (!target) return;
  if (mode === 'auto') {
    delete target.dataset.theme;
  } else {
    target.dataset.theme = mode;
  }
}
