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

const IMAGE_MAGIC: Array<[offset: number, bytes: number[], mime: string]> = [
  [0, [0x89, 0x50, 0x4e, 0x47], 'image/png'],
  [0, [0xff, 0xd8, 0xff], 'image/jpeg'],
  [0, [0x47, 0x49, 0x46, 0x38], 'image/gif'],
  [8, [0x57, 0x45, 0x42, 0x50], 'image/webp'],
  [4, [0x66, 0x74, 0x79, 0x70, 0x61, 0x76, 0x69, 0x66], 'image/avif'],
];

function sniffImageMime(bytes: Uint8Array, headerType?: string): string {
  for (const [offset, sig, mime] of IMAGE_MAGIC) {
    if (bytes.length >= offset + sig.length && sig.every((b, i) => bytes[offset + i] === b)) {
      return mime;
    }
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
