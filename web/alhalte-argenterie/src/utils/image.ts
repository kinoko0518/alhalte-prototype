/** Default long-edge dimension (in logical tabletop px) for newly placed panels. */
export const DEFAULT_FIELD_ITEM_LONG_EDGE = 256;

/** Default long-edge dimension (in logical tabletop px) for newly placed character pieces. */
export const DEFAULT_PIECE_LONG_EDGE = 128;

/** Default long-edge dimension (in logical tabletop px) for newly selected background images. */
export const DEFAULT_BGI_LONG_EDGE = 1920;

/**
 * Scales `(naturalWidth, naturalHeight)` so the longest edge equals `longEdge`
 * while preserving the original aspect ratio.
 */
export function fitSizeToLongEdge(
  naturalWidth: number,
  naturalHeight: number,
  longEdge: number,
  fallback: { x: number; y: number } = { x: longEdge, y: longEdge },
): { x: number; y: number } {
  if (
    !Number.isFinite(naturalWidth) ||
    !Number.isFinite(naturalHeight) ||
    naturalWidth <= 0 ||
    naturalHeight <= 0 ||
    !Number.isFinite(longEdge) ||
    longEdge <= 0
  ) {
    return { x: fallback.x, y: fallback.y };
  }
  const longest = Math.max(naturalWidth, naturalHeight);
  const ratio = longEdge / longest;
  return {
    x: Math.max(1, Math.round(naturalWidth * ratio)),
    y: Math.max(1, Math.round(naturalHeight * ratio)),
  };
}

/**
 * Loads an image URL in the browser and resolves its natural pixel dimensions,
 * returning `null` if unavailable (e.g. non-browser environment, load error, or timeout).
 */
export function loadImageNaturalSize(
  url: string,
  timeoutMs = 3000,
): Promise<{ width: number; height: number } | null> {
  if (!url || typeof Image === 'undefined') {
    return Promise.resolve(null);
  }
  return new Promise((resolve) => {
    let settled = false;
    const finish = (result: { width: number; height: number } | null) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve(result);
    };
    const timer = setTimeout(() => finish(null), timeoutMs);
    const img = new Image();
    img.onload = () => {
      const w = img.naturalWidth || img.width;
      const h = img.naturalHeight || img.height;
      finish(w > 0 && h > 0 ? { width: w, height: h } : null);
    };
    img.onerror = () => finish(null);
    img.src = url;
    if (img.complete && (img.naturalWidth > 0 || img.width > 0)) {
      const w = img.naturalWidth || img.width;
      const h = img.naturalHeight || img.height;
      finish(w > 0 && h > 0 ? { width: w, height: h } : null);
    }
  });
}

/**
 * Measures an image URL and returns its aspect-preserved size fitted to `longEdge`,
 * falling back to `fallback` when measurement is unavailable.
 */
export async function measureImageFitSize(
  url: string | undefined,
  longEdge: number,
  fallback: { x: number; y: number } = { x: longEdge, y: longEdge },
): Promise<{ x: number; y: number }> {
  if (!url) return { x: fallback.x, y: fallback.y };
  const measured = await loadImageNaturalSize(url);
  if (!measured) return { x: fallback.x, y: fallback.y };
  return fitSizeToLongEdge(measured.width, measured.height, longEdge, fallback);
}

/**
 * Center-crops and encodes an image `File` into a 512x512 WebP image
 * (quality 0.8), returning both the raw Base64 payload and the data URL.
 */
export async function encodeIconToWebpBase64(
  file: File,
): Promise<{ base64: string; dataUrl: string }> {
  const size = 512;
  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d');
  if (!ctx) {
    throw new Error('Canvas 2D context is not available');
  }

  const objectUrl = URL.createObjectURL(file);
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = () => reject(new Error('画像の読み込みに失敗しました'));
      el.src = objectUrl;
    });

    const srcW = img.naturalWidth || img.width || size;
    const srcH = img.naturalHeight || img.height || size;
    const side = Math.min(srcW, srcH);
    const sx = (srcW - side) / 2;
    const sy = (srcH - side) / 2;

    ctx.clearRect(0, 0, size, size);
    ctx.drawImage(img, sx, sy, side, side, 0, 0, size, size);

    const dataUrl = canvas.toDataURL('image/webp', 0.8);
    const commaIdx = dataUrl.indexOf(',');
    const base64 = commaIdx >= 0 ? dataUrl.slice(commaIdx + 1) : dataUrl;
    return { base64, dataUrl };
  } finally {
    URL.revokeObjectURL(objectUrl);
  }
}
