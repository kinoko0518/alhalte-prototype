import { encodeUtf8Base64 } from '../resolvers';
import type { CellarStoreResult, OwnedTin } from '../types';
import {
  AlhalteApiError,
  type AlhalteHttpClient,
  type TomlRecord,
  toNumber,
} from './client';

/** `cellar` content-addressed asset storage endpoints. */
export function createCellarApi(client: AlhalteHttpClient) {
  return {
    /** `POST {base}/cellar/store` */
    async store(bytes: Uint8Array | ArrayBuffer, metaToml?: string): Promise<CellarStoreResult> {
      const bodyBytes =
        bytes instanceof ArrayBuffer ? new Uint8Array(bytes) : new Uint8Array(bytes);
      const headers: Record<string, string> = {
        'Content-Type': 'application/octet-stream',
      };
      if (metaToml && metaToml.trim().length > 0) {
        headers['X-Alhalte-Meta'] = encodeUtf8Base64(metaToml);
      }
      const res = await client.request('POST', '/cellar/store', {
        headers,
        body: bodyBytes,
      });
      const parsed = await client.parseTomlResponse(res);
      return {
        tin_id: String(parsed.tin_id ?? ''),
        size: toNumber(parsed.size),
      };
    },

    /** `PUT {base}/cellar/{hex}/meta` */
    async setTinMeta(tinId: string, metaToml: string): Promise<void> {
      await client.request('PUT', `/cellar/${encodeURIComponent(tinId)}/meta`, {
        headers: {
          'Content-Type': 'application/toml; charset=utf-8',
        },
        body: metaToml,
      });
    },

    /** `DELETE {base}/cellar/{hex}/abandon` */
    async abandon(tinId: string): Promise<void> {
      await client.request('DELETE', `/cellar/${encodeURIComponent(tinId)}/abandon`);
    },

    /** Synchronous URL builder for `GET {base}/cellar/{hex}/download`. */
    downloadUrl(
      tinId: string,
      options?: { filename?: string; download?: boolean },
    ): string {
      const base = client.url(`/cellar/${encodeURIComponent(tinId)}/download`);
      if (!options?.filename && !options?.download) {
        return base;
      }
      const params = new URLSearchParams();
      if (options.filename?.trim()) {
        params.set('filename', options.filename.trim());
      }
      if (options.download) {
        params.set('download', '1');
      }
      const qs = params.toString();
      return qs ? `${base}?${qs}` : base;
    },

    /** `GET {base}/cellar/{hex}/download` */
    async download(tinId: string): Promise<Uint8Array> {
      const res = await client.request('GET', `/cellar/${encodeURIComponent(tinId)}/download`);
      const buf = await res.arrayBuffer();
      return new Uint8Array(buf);
    },

    /** `GET {base}/cellar/list` */
    async listTins(): Promise<OwnedTin[]> {
      const parsed = await client.getToml('/cellar/list');
      const tins = Array.isArray(parsed.tins) ? parsed.tins : [];
      return tins.map((entry) => {
        const item = entry as TomlRecord;
        return {
          tin_id: String(item.tin_id ?? ''),
          timestamp: toNumber(item.timestamp),
          size: toNumber(item.size),
          meta: typeof item.meta === 'string' ? item.meta : '',
        };
      });
    },

    /** `GET {base}/cellar/{hex}/claim` */
    async claim(tinId: string): Promise<boolean> {
      try {
        await client.request('GET', `/cellar/${encodeURIComponent(tinId)}/claim`);
        return true;
      } catch (err) {
        if (err instanceof AlhalteApiError && err.status === 404) return false;
        throw err;
      }
    },
  };
}
