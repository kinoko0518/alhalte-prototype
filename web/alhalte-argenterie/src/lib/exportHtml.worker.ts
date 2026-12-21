import {
  exportStandaloneHtmlSync,
  initOrfevreWasm,
  type StandaloneHtmlExportRequest,
} from './orfevre';

export interface RawExportIconPayload {
  bytes?: Uint8Array;
  headerType?: string;
  fallbackUrl?: string;
}

export interface HtmlExportWorkerRequest {
  id: number;
  request: StandaloneHtmlExportRequest;
  rawIcons: Record<string, RawExportIconPayload>;
}

export interface HtmlExportWorkerResponse {
  id: number;
  ok: boolean;
  htmlBytes?: Uint8Array;
  error?: string;
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = '';
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

function sniffImageMime(bytes: Uint8Array, headerType?: string): string {
  if (
    bytes.length >= 8 &&
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47
  ) {
    return 'image/png';
  }
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return 'image/jpeg';
  }
  if (
    bytes.length >= 12 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50
  ) {
    return 'image/webp';
  }
  if (
    bytes.length >= 6 &&
    bytes[0] === 0x47 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x38
  ) {
    return 'image/gif';
  }
  if (
    bytes.length >= 12 &&
    bytes[4] === 0x66 &&
    bytes[5] === 0x74 &&
    bytes[6] === 0x79 &&
    bytes[7] === 0x70 &&
    bytes[8] === 0x61 &&
    bytes[9] === 0x76 &&
    bytes[10] === 0x69 &&
    bytes[11] === 0x66
  ) {
    return 'image/avif';
  }
  const cleanHeader = headerType?.split(';')[0]?.trim().toLowerCase() ?? '';
  return cleanHeader.startsWith('image/') ? cleanHeader : 'image/png';
}

/**
 * Pure standalone HTML builder shared between the Web Worker (browsers) and
 * inline execution fallback (Node/Vitest tests).
 */
export async function buildStandaloneHtmlWithIcons(
  request: StandaloneHtmlExportRequest,
  rawIcons: Record<string, RawExportIconPayload>,
): Promise<string> {
  await initOrfevreWasm();

  const bakedIcons: Record<string, string> = { ...(request.icons ?? {}) };
  for (const [iconId, entry] of Object.entries(rawIcons)) {
    if (entry.bytes && entry.bytes.length > 0) {
      const mime = sniffImageMime(entry.bytes, entry.headerType);
      bakedIcons[iconId] = `data:${mime};base64,${bytesToBase64(entry.bytes)}`;
    } else if (entry.fallbackUrl) {
      bakedIcons[iconId] = entry.fallbackUrl;
    }
  }

  return exportStandaloneHtmlSync({
    ...request,
    icons: bakedIcons,
  });
}

// Web Worker message loop (only active inside a DedicatedWorkerGlobalScope)
if (
  typeof self !== 'undefined' &&
  typeof (self as unknown as { document?: unknown }).document === 'undefined' &&
  typeof (self as unknown as { postMessage?: unknown }).postMessage === 'function'
) {
  const workerSelf = self as unknown as {
    onmessage: ((ev: MessageEvent<HtmlExportWorkerRequest>) => void) | null;
    postMessage: (msg: HtmlExportWorkerResponse, transfer?: Transferable[]) => void;
  };
  workerSelf.onmessage = async (ev: MessageEvent<HtmlExportWorkerRequest>) => {
    const { id, request, rawIcons } = ev.data;
    try {
      const html = await buildStandaloneHtmlWithIcons(request, rawIcons);
      const htmlBytes = new TextEncoder().encode(html);
      workerSelf.postMessage({ id, ok: true, htmlBytes }, [htmlBytes.buffer]);
    } catch (err) {
      workerSelf.postMessage({
        id,
        ok: false,
        error: err instanceof Error ? err.message : String(err),
      });
    }
  };
}
