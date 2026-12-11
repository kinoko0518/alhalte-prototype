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
