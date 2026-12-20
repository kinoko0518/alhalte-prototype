import { parse as parseToml, stringify as stringifyToml } from 'smol-toml';
import type { UserProfile } from '../types';

/** Error thrown when an Alhalte Restaurant HTTP endpoint returns a non-2xx status. */
export class AlhalteApiError extends Error {
  readonly status: number;
  readonly method: string;
  readonly url: string;
  readonly body: string;

  constructor(status: number, method: string, url: string, body: string) {
    super(`Alhalte API ${method} ${url} failed with HTTP ${status}${body ? `: ${body}` : ''}`);
    this.name = 'AlhalteApiError';
    this.status = status;
    this.method = method;
    this.url = url;
    this.body = body;
  }
}

export interface AlhalteApiOptions {
  /** Base URL prefix (default `""` for same-origin requests). */
  baseUrl?: string;
  /** Optional custom `fetch` implementation (defaults to `globalThis.fetch`). */
  fetchImpl?: typeof fetch;
}

export type TomlRecord = Record<string, unknown>;

export function toNumber(val: unknown, fallback = 0): number {
  if (typeof val === 'number') return Number.isFinite(val) ? val : fallback;
  if (typeof val === 'bigint') return Number(val);
  if (typeof val === 'string') {
    const parsed = Number(val);
    return Number.isFinite(parsed) ? parsed : fallback;
  }
  return fallback;
}

export function toOptionalString(val: unknown): string | undefined {
  return typeof val === 'string' && val.length > 0 ? val : undefined;
}

export function toStringRecord(val: unknown): Record<string, string> {
  const out: Record<string, string> = {};
  if (!val || typeof val !== 'object') return out;
  for (const [k, v] of Object.entries(val as Record<string, unknown>)) {
    if (typeof v === 'string') {
      out[k] = v;
    } else if (v !== undefined && v !== null) {
      out[k] = String(v);
    }
  }
  return out;
}

function sanitizeTomlValue(val: unknown): unknown {
  if (val === undefined || val === null) return undefined;
  if (typeof val === 'string' || typeof val === 'number' || typeof val === 'boolean') {
    return val;
  }
  if (typeof val === 'bigint') {
    return Number(val);
  }
  if (val instanceof Date) {
    return val;
  }
  if (Array.isArray(val)) {
    return val.map(sanitizeTomlValue).filter((item) => item !== undefined);
  }
  if (typeof val === 'object') {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(val as Record<string, unknown>)) {
      const clean = sanitizeTomlValue(v);
      if (clean !== undefined) {
        out[k] = clean;
      }
    }
    return out;
  }
  return String(val);
}

export function sanitizeTomlTable(obj: Record<string, unknown>): Record<string, unknown> {
  return (sanitizeTomlValue(obj) as Record<string, unknown>) ?? {};
}

export function parseUserProfile(raw: TomlRecord): UserProfile {
  const profile: UserProfile = {
    user_id: String(raw.user_id ?? ''),
    username: String(raw.username ?? ''),
    dispname: String(raw.dispname ?? ''),
  };
  const icon = toOptionalString(raw.icon);
  if (icon !== undefined) {
    profile.icon = icon;
  }
  return profile;
}

export function decodeStateDeltaSet(rawSet: unknown): Record<string, string> {
  const out: Record<string, string> = {};
  if (!rawSet || typeof rawSet !== 'object') return out;
  const decoder = new TextDecoder();
  for (const [key, val] of Object.entries(rawSet as Record<string, unknown>)) {
    if (typeof val === 'string') {
      out[key] = val;
    } else if (Array.isArray(val)) {
      out[key] = decoder.decode(new Uint8Array(val.map((n) => Number(n) & 0xff)));
    }
  }
  return out;
}

export function normalizeIncrnHex(incrn: unknown): string {
  if (typeof incrn === 'string') {
    return incrn.toLowerCase().padStart(16, '0');
  }
  if (typeof incrn === 'number' && Number.isFinite(incrn)) {
    return BigInt(Math.trunc(incrn)).toString(16).padStart(16, '0');
  }
  if (typeof incrn === 'bigint') {
    return incrn.toString(16).padStart(16, '0');
  }
  return '0000000000000000';
}

/** Shared low-level HTTP/TOML transport for Alhalte Restaurant API modules. */
export class AlhalteHttpClient {
  readonly baseUrl: string;
  private readonly fetchImpl: typeof fetch;

  constructor(baseUrlOrOptions: string | AlhalteApiOptions = '') {
    if (typeof baseUrlOrOptions === 'string') {
      this.baseUrl = baseUrlOrOptions.replace(/\/+$/, '');
      this.fetchImpl = (...args) => globalThis.fetch(...args);
    } else {
      this.baseUrl = (baseUrlOrOptions.baseUrl ?? '').replace(/\/+$/, '');
      this.fetchImpl = baseUrlOrOptions.fetchImpl ?? ((...args) => globalThis.fetch(...args));
    }
  }

  url(path: string): string {
    return `${this.baseUrl}${path}`;
  }

  async request(
    method: 'GET' | 'POST' | 'PUT' | 'DELETE',
    path: string,
    init: {
      headers?: Record<string, string>;
      body?: BodyInit;
    } = {},
  ): Promise<Response> {
    const fullUrl = this.url(path);
    const headers: Record<string, string> = { ...(init.headers ?? {}) };
    if (method === 'POST' || method === 'PUT' || method === 'DELETE') {
      headers['X-Alhalte-CSRF'] = '1';
    }

    const res = await this.fetchImpl(fullUrl, {
      method,
      credentials: 'include',
      headers,
      body: init.body,
    });

    if (!res.ok) {
      let errText = '';
      try {
        errText = await res.text();
      } catch {
        errText = '';
      }
      throw new AlhalteApiError(res.status, method, fullUrl, errText);
    }

    return res;
  }

  async parseTomlResponse(res: Response): Promise<TomlRecord> {
    const text = await res.text();
    return text.trim() ? (parseToml(text) as TomlRecord) : {};
  }

  async getToml(path: string): Promise<TomlRecord> {
    return this.parseTomlResponse(await this.request('GET', path));
  }

  async sendToml(
    method: 'POST' | 'PUT',
    path: string,
    payload: Record<string, unknown> | string,
  ): Promise<TomlRecord> {
    const body = typeof payload === 'string' ? payload : stringifyToml(sanitizeTomlTable(payload));
    const res = await this.request(method, path, {
      headers: {
        'Content-Type': 'application/toml; charset=utf-8',
      },
      body,
    });
    return this.parseTomlResponse(res);
  }
}
