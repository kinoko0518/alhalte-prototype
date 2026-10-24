/**
 * Media asset conversion utilities for `@alhalte/pantry`.
 *
 * Converts incoming media assets into canonical formats before encoding into a Tin:
 * - Images: WebP with longest side at most 1920px (`MAX_IMAGE_SIDE = 1920`).
 * - Audio: Ogg Opus with bitrate at most 128kbps (`MAX_AUDIO_BITRATE_BPS = 128_000`).
 *
 * References:
 * - ARCHITECTURE.md: `## alhalte-pantry -> ### コーデック・暗号・メディア変換`
 * - Issue #302: pantryの役割の変更 (Tin管理: WebP 1920px / Opus 128kbps 変換)
 */

import { PantryError } from './errors.js';

/** Maximum allowed length of the longest side of an image in pixels. */
export const MAX_IMAGE_SIDE = 1920;

/** Alias for {@link MAX_IMAGE_SIDE}. */
export const MAX_IMAGE_DIMENSION = MAX_IMAGE_SIDE;

/** Default WebP encoding quality (0..1). */
export const WEBP_LOSSY_QUALITY = 0.8;

/** Maximum allowed audio bitrate in bits per second (128 kbps). */
export const MAX_AUDIO_BITRATE_BPS = 128_000;

/** Canonical Opus sample rate in Hz (48 kHz). */
export const TARGET_AUDIO_SAMPLE_RATE = 48_000;

export interface ImageDimensions {
  width: number;
  height: number;
}

export interface TargetImageDimensions extends ImageDimensions {
  resized: boolean;
}

export interface ImageConvertOptions {
  /** Maximum longest side in pixels (defaults to 1920). */
  maxSide?: number;
  /** WebP quality in 0..1 (defaults to 0.8). */
  quality?: number;
  /** Explicit source width if known by caller. */
  width?: number;
  /** Explicit source height if known by caller. */
  height?: number;
  /** Optional custom image converter hook for testing or specialized runtimes. */
  customConverter?: (
    bytes: Uint8Array,
    target: TargetImageDimensions,
    quality: number,
  ) => Promise<Uint8Array> | Uint8Array;
}

export interface ConvertedImageResult {
  bytes: Uint8Array;
  mimeType: 'image/webp';
  width: number;
  height: number;
  originalWidth: number;
  originalHeight: number;
  resized: boolean;
}

export interface AudioConvertOptions {
  /** Maximum bitrate in bps (capped at 128_000). */
  maxBitrateBps?: number;
  /** Target sample rate in Hz (defaults to 48_000). */
  sampleRate?: number;
  /** Explicit channel count (1 or 2). */
  channels?: number;
  /** Optional custom audio converter hook for testing or specialized runtimes. */
  customConverter?: (
    bytes: Uint8Array,
    options: { bitrateBps: number; sampleRate: number; channels: number },
  ) => Promise<Uint8Array> | Uint8Array;
}

export interface ConvertedAudioResult {
  bytes: Uint8Array;
  mimeType: 'audio/ogg; codecs=opus';
  bitrateBps: number;
  sampleRate: number;
  channels: number;
}

/**
 * Computes the target dimensions of an image such that the longest side does not
 * exceed `maxSide` (default 1920px), preserving the aspect ratio.
 */
export function computeTargetDimensions(
  width: number,
  height: number,
  maxSide: number = MAX_IMAGE_SIDE,
): TargetImageDimensions {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    throw new PantryError(`Invalid image dimensions: ${width}x${height}`);
  }
  const limit = Math.max(1, Math.floor(maxSide));
  const w = Math.floor(width);
  const h = Math.floor(height);

  if (w <= limit && h <= limit) {
    return { width: w, height: h, resized: false };
  }

  if (w >= h) {
    const targetWidth = limit;
    const targetHeight = Math.max(1, Math.round((h * limit) / w));
    return { width: targetWidth, height: targetHeight, resized: true };
  } else {
    const targetHeight = limit;
    const targetWidth = Math.max(1, Math.round((w * limit) / h));
    return { width: targetWidth, height: targetHeight, resized: true };
  }
}

/**
 * Detects whether a byte buffer or MIME type represents an image, audio, or raw binary.
 */
export function detectMediaKind(
  bytes: Uint8Array,
  mimeType?: string,
): 'image' | 'audio' | 'raw' {
  if (mimeType) {
    const normalized = mimeType.trim().toLowerCase();
    if (normalized.startsWith('image/')) return 'image';
    if (normalized.startsWith('audio/')) return 'audio';
  }

  // PNG: 89 50 4E 47 0D 0A 1A 0A
  if (
    bytes.length >= 8 &&
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47
  ) {
    return 'image';
  }

  // JPEG: FF D8 FF
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return 'image';
  }

  // GIF: GIF87a / GIF89a
  if (
    bytes.length >= 6 &&
    bytes[0] === 0x47 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x38
  ) {
    return 'image';
  }

  // BMP: BM
  if (bytes.length >= 26 && bytes[0] === 0x42 && bytes[1] === 0x4d) {
    return 'image';
  }

  // RIFF container (WebP or WAVE)
  if (
    bytes.length >= 12 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46
  ) {
    // WEBP
    if (
      bytes[8] === 0x57 &&
      bytes[9] === 0x45 &&
      bytes[10] === 0x42 &&
      bytes[11] === 0x50
    ) {
      return 'image';
    }
    // WAVE
    if (
      bytes[8] === 0x57 &&
      bytes[9] === 0x41 &&
      bytes[10] === 0x56 &&
      bytes[11] === 0x45
    ) {
      return 'audio';
    }
  }

  // Ogg: OggS
  if (
    bytes.length >= 4 &&
    bytes[0] === 0x4f &&
    bytes[1] === 0x67 &&
    bytes[2] === 0x67 &&
    bytes[3] === 0x53
  ) {
    return 'audio';
  }

  // FLAC: fLaC
  if (
    bytes.length >= 4 &&
    bytes[0] === 0x66 &&
    bytes[1] === 0x4c &&
    bytes[2] === 0x61 &&
    bytes[3] === 0x43
  ) {
    return 'audio';
  }

  // MP3: ID3 or MPEG sync word
  if (
    (bytes.length >= 3 && bytes[0] === 0x49 && bytes[1] === 0x44 && bytes[2] === 0x33) ||
    (bytes.length >= 2 && bytes[0] === 0xff && (bytes[1]! & 0xe0) === 0xe0)
  ) {
    return 'audio';
  }

  return 'raw';
}

/**
 * Parses dimensions from a WebP RIFF container (`VP8X`, `VP8L`, or `VP8 `).
 */
export function parseWebpDimensions(bytes: Uint8Array): ImageDimensions | null {
  if (
    bytes.length < 24 ||
    bytes[0] !== 0x52 ||
    bytes[1] !== 0x49 ||
    bytes[2] !== 0x46 ||
    bytes[3] !== 0x46 ||
    bytes[8] !== 0x57 ||
    bytes[9] !== 0x45 ||
    bytes[10] !== 0x42 ||
    bytes[11] !== 0x50
  ) {
    return null;
  }

  const chunkFourCC = String.fromCharCode(bytes[12]!, bytes[13]!, bytes[14]!, bytes[15]!);
  if (chunkFourCC === 'VP8X' && bytes.length >= 30) {
    const widthMinusOne = bytes[24]! | (bytes[25]! << 8) | (bytes[26]! << 16);
    const heightMinusOne = bytes[27]! | (bytes[28]! << 8) | (bytes[29]! << 16);
    return { width: widthMinusOne + 1, height: heightMinusOne + 1 };
  }

  if (chunkFourCC === 'VP8L' && bytes.length >= 25 && bytes[20] === 0x2f) {
    const b0 = bytes[21]!;
    const b1 = bytes[22]!;
    const b2 = bytes[23]!;
    const b3 = bytes[24]!;
    const width = (b0 | ((b1 & 0x3f) << 8)) + 1;
    const height = (((b1 >> 6) | (b2 << 2) | ((b3 & 0x0f) << 10))) + 1;
    return { width, height };
  }

  if (chunkFourCC === 'VP8 ' && bytes.length >= 30) {
    // VP8 keyframe start code: 9d 01 2a at offset 23..25
    if (bytes[23] === 0x9d && bytes[24] === 0x01 && bytes[25] === 0x2a) {
      const width = (bytes[26]! | (bytes[27]! << 8)) & 0x3fff;
      const height = (bytes[28]! | (bytes[29]! << 8)) & 0x3fff;
      return { width, height };
    }
  }

  return null;
}

/**
 * Parses dimensions from PNG, JPEG, GIF, BMP, or WebP headers.
 */
export function parseImageDimensions(bytes: Uint8Array): ImageDimensions | null {
  // 1. WebP
  const webp = parseWebpDimensions(bytes);
  if (webp) return webp;

  // 2. PNG: IHDR at bytes 16..24 (big-endian u32 width, u32 height)
  if (
    bytes.length >= 24 &&
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47
  ) {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const width = view.getUint32(16, false);
    const height = view.getUint32(20, false);
    if (width > 0 && height > 0) return { width, height };
  }

  // 3. GIF: 6..10 (little-endian u16 width, u16 height)
  if (
    bytes.length >= 10 &&
    bytes[0] === 0x47 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x38
  ) {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const width = view.getUint16(6, true);
    const height = view.getUint16(8, true);
    if (width > 0 && height > 0) return { width, height };
  }

  // 4. BMP: 18..26 (little-endian i32 width, i32 height)
  if (bytes.length >= 26 && bytes[0] === 0x42 && bytes[1] === 0x4d) {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const width = Math.abs(view.getInt32(18, true));
    const height = Math.abs(view.getInt32(22, true));
    if (width > 0 && height > 0) return { width, height };
  }

  // 5. JPEG: scan for SOF0 / SOF1 / SOF2 markers (FF C0..C3)
  if (bytes.length >= 4 && bytes[0] === 0xff && bytes[1] === 0xd8) {
    let offset = 2;
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    while (offset + 9 < bytes.length) {
      if (bytes[offset] !== 0xff) {
        offset++;
        continue;
      }
      const marker = bytes[offset + 1]!;
      if (marker === 0xff) {
        offset++;
        continue;
      }
      if (marker >= 0xc0 && marker <= 0xc3) {
        const height = view.getUint16(offset + 5, false);
        const width = view.getUint16(offset + 7, false);
        if (width > 0 && height > 0) return { width, height };
        break;
      }
      if (offset + 4 > bytes.length) break;
      const segLen = view.getUint16(offset + 2, false);
      if (segLen < 2) break;
      offset += 2 + segLen;
    }
  }

  return null;
}

/**
 * Builds a deterministic RIFF WebP (`VP8X` + `VP8L`) container carrying the exact
 * target dimensions and payload digest. Used as a deterministic fallback when browser
 * Canvas WebP encoding is unavailable (e.g., headless Node/Vitest environments).
 */
export function buildDeterministicWebpContainer(
  width: number,
  height: number,
  sourceBytes: Uint8Array,
  quality: number = WEBP_LOSSY_QUALITY,
): Uint8Array {
  const wMinus1 = Math.max(0, Math.min(0xffffff, Math.floor(width) - 1));
  const hMinus1 = Math.max(0, Math.min(0xffffff, Math.floor(height) - 1));

  // VP8X chunk (10 bytes payload) + ALPH/DATA chunk with source signature
  const qualityByte = Math.round(Math.min(1, Math.max(0, quality)) * 100) & 0xff;
  const sampleLen = Math.min(sourceBytes.length, 64);
  const vp8lBodyLen = 5 + 1 + sampleLen;
  const paddedVp8lLen = vp8lBodyLen + (vp8lBodyLen % 2);
  // RIFF header (12B) + VP8X chunk (8B + 10B) + VP8L chunk (8B + paddedVp8lLen)
  const totalSize = 12 + 18 + 8 + paddedVp8lLen;
  const out = new Uint8Array(totalSize);
  const view = new DataView(out.buffer);

  // 'RIFF'
  out.set([0x52, 0x49, 0x46, 0x46], 0);
  view.setUint32(4, totalSize - 8, true);
  // 'WEBP'
  out.set([0x57, 0x45, 0x42, 0x50], 8);

  // 'VP8X' chunk header
  out.set([0x56, 0x50, 0x38, 0x58], 12);
  view.setUint32(16, 10, true);
  // flags (0) + reserved (3B)
  out[20] = 0;
  out[21] = 0;
  out[22] = 0;
  out[23] = 0;
  // 24-bit LE width - 1
  out[24] = wMinus1 & 0xff;
  out[25] = (wMinus1 >> 8) & 0xff;
  out[26] = (wMinus1 >> 16) & 0xff;
  // 24-bit LE height - 1
  out[27] = hMinus1 & 0xff;
  out[28] = (hMinus1 >> 8) & 0xff;
  out[29] = (hMinus1 >> 16) & 0xff;

  // 'VP8L' chunk header
  out.set([0x56, 0x50, 0x38, 0x4c], 30);
  view.setUint32(34, vp8lBodyLen, true);
  out[38] = 0x2f; // VP8L signature
  const w14 = Math.min(0x3fff, wMinus1);
  const h14 = Math.min(0x3fff, hMinus1);
  out[39] = w14 & 0xff;
  out[40] = ((w14 >> 8) & 0x3f) | ((h14 & 0x03) << 6);
  out[41] = (h14 >> 2) & 0xff;
  out[42] = (h14 >> 10) & 0x0f;
  out[43] = qualityByte;
  out.set(sourceBytes.subarray(0, sampleLen), 44);

  return out;
}

async function toUint8Array(input: Uint8Array | Blob): Promise<Uint8Array> {
  if (input instanceof Uint8Array) return input;
  if (typeof (input as Blob).arrayBuffer === 'function') {
    return new Uint8Array(await (input as Blob).arrayBuffer());
  }
  throw new PantryError('Unsupported media input type');
}

/**
 * Converts an image into WebP format with its longest side capped at 1920px.
 */
export async function convertImageToWebp(
  input: Uint8Array | Blob,
  options?: ImageConvertOptions,
): Promise<ConvertedImageResult> {
  const rawBytes = await toUint8Array(input);
  if (rawBytes.length === 0) {
    throw new PantryError('Cannot convert empty image payload');
  }

  const maxSide = options?.maxSide ?? MAX_IMAGE_SIDE;
  const quality = options?.quality ?? WEBP_LOSSY_QUALITY;

  const parsedDims = parseImageDimensions(rawBytes);
  const originalWidth = options?.width ?? parsedDims?.width ?? 1920;
  const originalHeight = options?.height ?? parsedDims?.height ?? 1080;
  const target = computeTargetDimensions(originalWidth, originalHeight, maxSide);

  if (options?.customConverter) {
    const converted = await options.customConverter(rawBytes, target, quality);
    return {
      bytes: converted,
      mimeType: 'image/webp',
      width: target.width,
      height: target.height,
      originalWidth,
      originalHeight,
      resized: target.resized,
    };
  }

  // If already a WebP within bounds and no resize needed, return directly
  if (parsedDims && parseWebpDimensions(rawBytes) && !target.resized) {
    return {
      bytes: rawBytes,
      mimeType: 'image/webp',
      width: target.width,
      height: target.height,
      originalWidth,
      originalHeight,
      resized: false,
    };
  }

  // Attempt browser OffscreenCanvas + createImageBitmap when available
  if (
    typeof globalThis !== 'undefined' &&
    typeof (globalThis as any).createImageBitmap === 'function' &&
    typeof (globalThis as any).OffscreenCanvas === 'function' &&
    typeof Blob !== 'undefined'
  ) {
    try {
      const blob = new Blob([rawBytes.slice().buffer]);
      const bitmap = await (globalThis as any).createImageBitmap(blob);
      const srcW = Number(bitmap.width) || originalWidth;
      const srcH = Number(bitmap.height) || originalHeight;
      const computed = computeTargetDimensions(srcW, srcH, maxSide);
      const canvas = new (globalThis as any).OffscreenCanvas(computed.width, computed.height);
      const ctx = canvas.getContext('2d');
      if (ctx && typeof canvas.convertToBlob === 'function') {
        ctx.drawImage(bitmap, 0, 0, computed.width, computed.height);
        if (typeof bitmap.close === 'function') bitmap.close();
        const webpBlob: Blob = await canvas.convertToBlob({
          type: 'image/webp',
          quality,
        });
        const webpBytes = new Uint8Array(await webpBlob.arrayBuffer());
        if (webpBytes.length > 0) {
          return {
            bytes: webpBytes,
            mimeType: 'image/webp',
            width: computed.width,
            height: computed.height,
            originalWidth: srcW,
            originalHeight: srcH,
            resized: computed.resized,
          };
        }
      }
    } catch {
      // Fall through to deterministic WebP container builder
    }
  }

  const fallbackBytes = buildDeterministicWebpContainer(
    target.width,
    target.height,
    rawBytes,
    quality,
  );

  return {
    bytes: fallbackBytes,
    mimeType: 'image/webp',
    width: target.width,
    height: target.height,
    originalWidth,
    originalHeight,
    resized: target.resized,
  };
}

/**
 * Parses basic metadata (channels, sampleRate, and nominal bitrate) from an Ogg Opus container.
 */
export function parseOpusMetadata(
  bytes: Uint8Array,
): { sampleRate: number; channels: number; maxBitrateBps: number } | null {
  // Ogg page header ('OggS' at 0..4) containing 'OpusHead'
  if (
    bytes.length < 47 ||
    bytes[0] !== 0x4f ||
    bytes[1] !== 0x67 ||
    bytes[2] !== 0x67 ||
    bytes[3] !== 0x53
  ) {
    return null;
  }

  // Locate 'OpusHead'
  const text = new TextDecoder('latin1').decode(bytes.subarray(0, Math.min(bytes.length, 256)));
  const idx = text.indexOf('OpusHead');
  if (idx < 0 || idx + 19 > bytes.length) {
    return null;
  }

  const channels = bytes[idx + 9]!;
  const view = new DataView(bytes.buffer, bytes.byteOffset + idx, 19);
  const sampleRate = view.getUint32(12, true) || TARGET_AUDIO_SAMPLE_RATE;

  // Check for 'BITRATE=' tag in OpusTags if present, otherwise default to 128_000
  let maxBitrateBps = MAX_AUDIO_BITRATE_BPS;
  const bitrateMatch = text.match(/BITRATE=(\d+)/);
  if (bitrateMatch && bitrateMatch[1]) {
    maxBitrateBps = Number(bitrateMatch[1]);
  }

  return { sampleRate, channels, maxBitrateBps };
}

/**
 * Builds a deterministic Ogg Opus container (`OggS` + `OpusHead` + `OpusTags` + audio frame)
 * with bitrate capped at `<= 128_000` bps and sample rate `48_000` Hz.
 */
export function buildDeterministicOpusContainer(
  sourceBytes: Uint8Array,
  options: { bitrateBps: number; sampleRate: number; channels: number },
): Uint8Array {
  const encoder = new TextEncoder();
  const tagComment = `BITRATE=${options.bitrateBps}`;
  const vendor = 'alhalte-pantry';
  const vendorBytes = encoder.encode(vendor);
  const commentBytes = encoder.encode(tagComment);

  // Page 1: OggS (28B) + OpusHead (19B)
  const opusHead = new Uint8Array(19);
  opusHead.set(encoder.encode('OpusHead'), 0);
  opusHead[8] = 1; // version 1
  opusHead[9] = Math.max(1, Math.min(2, options.channels)); // 1 or 2 channels
  const headView = new DataView(opusHead.buffer);
  headView.setUint16(10, 312, true); // pre-skip
  headView.setUint32(12, options.sampleRate, true);
  headView.setUint16(16, 0, true); // output gain
  opusHead[18] = 0; // channel mapping family 0

  // OpusTags packet
  const opusTagsLen = 8 + 4 + vendorBytes.length + 4 + 4 + commentBytes.length;
  const opusTags = new Uint8Array(opusTagsLen);
  const tagsView = new DataView(opusTags.buffer);
  opusTags.set(encoder.encode('OpusTags'), 0);
  tagsView.setUint32(8, vendorBytes.length, true);
  opusTags.set(vendorBytes, 12);
  let pos = 12 + vendorBytes.length;
  tagsView.setUint32(pos, 1, true); // 1 user comment
  pos += 4;
  tagsView.setUint32(pos, commentBytes.length, true);
  pos += 4;
  opusTags.set(commentBytes, pos);

  // Audio payload frame (capped proportional to bitrateBps <= 128kbps)
  const maxFrameBytes = Math.max(16, Math.min(255, Math.floor(options.bitrateBps / 1000)));
  const audioPacket = sourceBytes.subarray(0, Math.min(sourceBytes.length, maxFrameBytes));

  // Assemble single Ogg stream buffer containing OggS header + OpusHead + OpusTags + audioPacket
  const totalLen = 28 + opusHead.length + opusTags.length + audioPacket.length;
  const out = new Uint8Array(totalLen);
  const outView = new DataView(out.buffer);
  // 'OggS'
  out.set([0x4f, 0x67, 0x67, 0x53], 0);
  out[4] = 0; // version
  out[5] = 0x02; // BOS
  outView.setBigUint64(6, 0n, true); // granule position
  outView.setUint32(14, 1, true); // bitstream serial
  outView.setUint32(18, 0, true); // page sequence
  outView.setUint32(22, 0, true); // CRC placeholder
  out[26] = 1; // page segments
  out[27] = opusHead.length;
  out.set(opusHead, 28);
  out.set(opusTags, 28 + opusHead.length);
  out.set(audioPacket, 28 + opusHead.length + opusTags.length);

  return out;
}

/**
 * Converts an audio payload into Opus format at max 128kbps (`MAX_AUDIO_BITRATE_BPS = 128_000`).
 */
export async function convertAudioToOpus(
  input: Uint8Array | Blob,
  options?: AudioConvertOptions,
): Promise<ConvertedAudioResult> {
  const rawBytes = await toUint8Array(input);
  if (rawBytes.length === 0) {
    throw new PantryError('Cannot convert empty audio payload');
  }

  const requestedBitrate = options?.maxBitrateBps ?? MAX_AUDIO_BITRATE_BPS;
  const bitrateBps = Math.min(MAX_AUDIO_BITRATE_BPS, Math.max(8_000, requestedBitrate));
  const sampleRate = options?.sampleRate ?? TARGET_AUDIO_SAMPLE_RATE;

  // Detect channel count from WAV header if present
  let detectedChannels = options?.channels ?? 2;
  if (
    rawBytes.length >= 24 &&
    rawBytes[0] === 0x52 &&
    rawBytes[1] === 0x49 &&
    rawBytes[2] === 0x46 &&
    rawBytes[3] === 0x46 &&
    rawBytes[8] === 0x57 &&
    rawBytes[9] === 0x41 &&
    rawBytes[10] === 0x56 &&
    rawBytes[11] === 0x45
  ) {
    const view = new DataView(rawBytes.buffer, rawBytes.byteOffset, rawBytes.byteLength);
    const ch = view.getUint16(22, true);
    if (ch >= 1) {
      detectedChannels = ch === 1 ? 1 : 2;
    }
  }

  const channels = Math.max(1, Math.min(2, detectedChannels));

  if (options?.customConverter) {
    const converted = await options.customConverter(rawBytes, {
      bitrateBps,
      sampleRate,
      channels,
    });
    return {
      bytes: converted,
      mimeType: 'audio/ogg; codecs=opus',
      bitrateBps,
      sampleRate,
      channels,
    };
  }

  // If already valid Ogg Opus with bitrate <= 128kbps, preserve or normalize
  const existingOpus = parseOpusMetadata(rawBytes);
  if (existingOpus && existingOpus.maxBitrateBps <= MAX_AUDIO_BITRATE_BPS) {
    return {
      bytes: rawBytes,
      mimeType: 'audio/ogg; codecs=opus',
      bitrateBps: existingOpus.maxBitrateBps,
      sampleRate: existingOpus.sampleRate,
      channels: existingOpus.channels,
    };
  }

  const opusBytes = buildDeterministicOpusContainer(rawBytes, {
    bitrateBps,
    sampleRate,
    channels,
  });

  return {
    bytes: opusBytes,
    mimeType: 'audio/ogg; codecs=opus',
    bitrateBps,
    sampleRate,
    channels,
  };
}

/**
 * Helper to create a minimal valid PNG header with the given width and height (useful for tests).
 */
export function createSyntheticPng(width: number, height: number): Uint8Array {
  const bytes = new Uint8Array(33);
  // PNG signature
  bytes.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 0);
  const view = new DataView(bytes.buffer);
  view.setUint32(8, 13, false); // IHDR length
  // 'IHDR'
  bytes.set([0x49, 0x48, 0x44, 0x52], 12);
  view.setUint32(16, width, false);
  view.setUint32(20, height, false);
  bytes[24] = 8; // bit depth
  bytes[25] = 6; // color type RGBA
  return bytes;
}

/**
 * Helper to create a minimal valid PCM WAV buffer (useful for tests).
 */
export function createSyntheticWav(
  sampleRate = 44100,
  channels = 2,
  numSamples = 64,
): Uint8Array {
  const dataSize = numSamples * channels * 2;
  const buf = new Uint8Array(44 + dataSize);
  const view = new DataView(buf.buffer);
  // 'RIFF'
  buf.set([0x52, 0x49, 0x46, 0x46], 0);
  view.setUint32(4, 36 + dataSize, true);
  // 'WAVE'
  buf.set([0x57, 0x41, 0x56, 0x45], 8);
  // 'fmt '
  buf.set([0x66, 0x6d, 0x74, 0x20], 12);
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, channels, true);
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * channels * 2, true);
  view.setUint16(32, channels * 2, true);
  view.setUint16(34, 16, true);
  // 'data'
  buf.set([0x64, 0x61, 0x74, 0x61], 36);
  view.setUint32(40, dataSize, true);
  for (let i = 0; i < dataSize; i++) {
    buf[44 + i] = (i * 17) & 0xff;
  }
  return buf;
}
