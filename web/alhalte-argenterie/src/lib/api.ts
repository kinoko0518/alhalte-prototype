import { parse as parseToml, stringify as stringifyToml } from 'smol-toml';
import { encodeUtf8Base64 } from './resolvers';
import type {
  AuthResponse,
  BanquetteNotifyEvent,
  CatchupMessageItem,
  CellarStoreResult,
  ChannelAppendResult,
  ManifestRecord,
  OwnedTin,
  RegisterPayload,
  RequirementResponse,
  RoomMember,
  RoomSummary,
  SessionInfo,
  SnapshotItem,
  StateMutateResponse,
  StateReadResponse,
  UserProfile,
} from './types';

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

type TomlRecord = Record<string, unknown>;

function toNumber(val: unknown, fallback = 0): number {
  if (typeof val === 'number') return Number.isFinite(val) ? val : fallback;
  if (typeof val === 'bigint') return Number(val);
  if (typeof val === 'string') {
    const parsed = Number(val);
    return Number.isFinite(parsed) ? parsed : fallback;
  }
  return fallback;
}

function toOptionalString(val: unknown): string | undefined {
  return typeof val === 'string' && val.length > 0 ? val : undefined;
}

function toStringRecord(val: unknown): Record<string, string> {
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

function sanitizeTomlTable(obj: Record<string, unknown>): Record<string, unknown> {
  return (sanitizeTomlValue(obj) as Record<string, unknown>) ?? {};
}

function parseUserProfile(raw: TomlRecord): UserProfile {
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

function decodeStateDeltaSet(rawSet: unknown): Record<string, Uint8Array> {
  const out: Record<string, Uint8Array> = {};
  if (!rawSet || typeof rawSet !== 'object') return out;
  const encoder = new TextEncoder();
  for (const [key, val] of Object.entries(rawSet as Record<string, unknown>)) {
    if (Array.isArray(val)) {
      out[key] = new Uint8Array(val.map((n) => Number(n) & 0xff));
    } else if (typeof val === 'string') {
      out[key] = encoder.encode(val);
    }
  }
  return out;
}

function normalizeIncrnHex(incrn: unknown): string {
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

/**
 * Typed HTTP + SSE client for Alhalte v2 Restaurant endpoints
 * (`maitre-d`, `cellar`, `banquette`).
 */
export class AlhalteApi {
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

  private url(path: string): string {
    return `${this.baseUrl}${path}`;
  }

  private async request(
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

  private async getToml(path: string): Promise<TomlRecord> {
    const res = await this.request('GET', path);
    const text = await res.text();
    if (!text.trim()) return {};
    return parseToml(text) as TomlRecord;
  }

  private async sendToml(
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
    const text = await res.text();
    if (!text.trim()) return {};
    return parseToml(text) as TomlRecord;
  }

  // =========================================================================
  // maitre-d endpoints
  // =========================================================================

  /** `GET {base}/maitre-d/requirement` */
  async getRequirement(): Promise<RequirementResponse> {
    const parsed = await this.getToml('/maitre-d/requirement');
    const reg = (parsed.register ?? {}) as TomlRecord;
    const login = (parsed.login ?? {}) as TomlRecord;
    return {
      register: {
        username: String(reg.username ?? 'required:[a-z0-9_]{3,32}'),
        password: String(reg.password ?? 'required'),
        dispname: String(reg.dispname ?? 'required'),
        icon: String(reg.icon ?? 'optional:base64'),
      },
      login: {
        username: String(login.username ?? 'required:[a-z0-9_]{3,32}'),
        password: String(login.password ?? 'required'),
      },
    };
  }

  /** `POST {base}/maitre-d/register` */
  async register(payload: RegisterPayload): Promise<UserProfile> {
    const body: Record<string, unknown> = {
      username: payload.username,
      password: payload.password,
      dispname: payload.dispname,
    };
    if (payload.icon !== undefined && payload.icon !== '') {
      body.icon = payload.icon;
    }
    const parsed = await this.sendToml('POST', '/maitre-d/register', body);
    return parseUserProfile(parsed);
  }

  /** `POST {base}/maitre-d/auth` */
  async auth(username: string, password: string): Promise<AuthResponse> {
    const parsed = await this.sendToml('POST', '/maitre-d/auth', { username, password });
    return {
      ...parseUserProfile(parsed),
      session_id: String(parsed.session_id ?? ''),
      expired_at: toNumber(parsed.expired_at),
    };
  }

  /** `GET {base}/maitre-d/current` */
  async current(): Promise<SessionInfo> {
    const parsed = await this.getToml('/maitre-d/current');
    return {
      ...parseUserProfile(parsed),
      expired_at: toNumber(parsed.expired_at),
    };
  }

  /** `POST {base}/maitre-d/logout` */
  async logout(): Promise<void> {
    await this.request('POST', '/maitre-d/logout');
  }

  /** `PUT {base}/maitre-d/account` */
  async updateAccount(input: { dispname?: string; icon?: string }): Promise<SessionInfo> {
    const body: Record<string, unknown> = {};
    if (input.dispname !== undefined) {
      body.dispname = input.dispname;
    }
    if (input.icon !== undefined) {
      body.icon = input.icon;
    }
    const parsed = await this.sendToml('PUT', '/maitre-d/account', body);
    return {
      ...parseUserProfile(parsed),
      expired_at: toNumber(parsed.expired_at),
    };
  }

  /** `POST {base}/maitre-d/new-room` */
  async newRoom(roomMeta?: string): Promise<{ room_id: string }> {
    const parsed = await this.sendToml('POST', '/maitre-d/new-room', {
      room_meta: roomMeta ?? '',
    });
    return { room_id: String(parsed.room_id ?? '') };
  }

  /** `POST {base}/maitre-d/import-room` (Content-Type: application/zip) */
  async importRoom(
    zipBytes: Uint8Array | ArrayBuffer,
    roomMeta?: string,
  ): Promise<{ room_id: string }> {
    const body = zipBytes instanceof Uint8Array ? zipBytes : new Uint8Array(zipBytes);
    const headers: Record<string, string> = { 'Content-Type': 'application/zip' };
    if (roomMeta && roomMeta.trim().length > 0) {
      headers['X-Alhalte-Room-Meta'] = encodeUtf8Base64(roomMeta);
    }
    const res = await this.request('POST', '/maitre-d/import-room', {
      headers,
      body: new Blob([new Uint8Array(body)], { type: 'application/zip' }),
    });
    const text = await res.text();
    const parsed = (text.trim() ? parseToml(text) : {}) as TomlRecord;
    return { room_id: String(parsed.room_id ?? '') };
  }

  /** `PUT {base}/maitre-d/room/{room}/meta` */
  async updateRoomMeta(roomId: string, roomMeta: string): Promise<void> {
    await this.sendToml('PUT', `/maitre-d/room/${encodeURIComponent(roomId)}/meta`, {
      room_meta: roomMeta,
    });
  }

  /** `DELETE {base}/maitre-d/room/{room}/delete` */
  async deleteRoom(roomId: string): Promise<void> {
    await this.request('DELETE', `/maitre-d/room/${encodeURIComponent(roomId)}/delete`);
  }

  /** `GET {base}/maitre-d/list` */
  async listRooms(): Promise<RoomSummary[]> {
    const parsed = await this.getToml('/maitre-d/list');
    const rooms = Array.isArray(parsed.rooms) ? parsed.rooms : [];
    return rooms.map((entry) => {
      const r = entry as TomlRecord;
      return {
        room_id: String(r.room_id ?? ''),
        room_meta: String(r.room_meta ?? ''),
      };
    });
  }

  /** `GET {base}/maitre-d/user/{username}` */
  async lookupUser(username: string): Promise<UserProfile> {
    const parsed = await this.getToml(`/maitre-d/user/${encodeURIComponent(username)}`);
    return parseUserProfile(parsed);
  }

  /** `POST {base}/maitre-d/users` */
  async resolveUsers(userIds: string[]): Promise<UserProfile[]> {
    if (userIds.length === 0) return [];
    const parsed = await this.sendToml('POST', '/maitre-d/users', { user_ids: userIds });
    const users = Array.isArray(parsed.users) ? parsed.users : [];
    return users.map((entry) => parseUserProfile(entry as TomlRecord));
  }

  // =========================================================================
  // cellar endpoints
  // =========================================================================

  /** `POST {base}/cellar/store` */
  async store(bytes: Uint8Array | ArrayBuffer, metaToml?: string): Promise<CellarStoreResult> {
    const bodyBytes = bytes instanceof ArrayBuffer ? new Uint8Array(bytes) : new Uint8Array(bytes);
    const headers: Record<string, string> = {
      'Content-Type': 'application/octet-stream',
    };
    if (metaToml && metaToml.trim().length > 0) {
      headers['X-Alhalte-Meta'] = encodeUtf8Base64(metaToml);
    }
    const res = await this.request('POST', '/cellar/store', {
      headers,
      body: bodyBytes,
    });
    const text = await res.text();
    const parsed = (text.trim() ? parseToml(text) : {}) as TomlRecord;
    return {
      tin_id: String(parsed.tin_id ?? ''),
      size: toNumber(parsed.size),
    };
  }

  /** `PUT {base}/cellar/{hex}/meta` */
  async setTinMeta(tinId: string, metaToml: string): Promise<void> {
    await this.request('PUT', `/cellar/${encodeURIComponent(tinId)}/meta`, {
      headers: {
        'Content-Type': 'application/toml; charset=utf-8',
      },
      body: metaToml,
    });
  }

  /** `DELETE {base}/cellar/{hex}/abandon` */
  async abandon(tinId: string): Promise<void> {
    await this.request('DELETE', `/cellar/${encodeURIComponent(tinId)}/abandon`);
  }

  /** Synchronous URL builder for `GET {base}/cellar/{hex}/download`. */
  downloadUrl(tinId: string): string {
    return this.url(`/cellar/${encodeURIComponent(tinId)}/download`);
  }

  /** `GET {base}/cellar/{hex}/download` */
  async download(tinId: string): Promise<Uint8Array> {
    const res = await this.request('GET', `/cellar/${encodeURIComponent(tinId)}/download`);
    const buf = await res.arrayBuffer();
    return new Uint8Array(buf);
  }

  /** `GET {base}/cellar/list` */
  async listTins(): Promise<OwnedTin[]> {
    const parsed = await this.getToml('/cellar/list');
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
  }

  /** `GET {base}/cellar/{hex}/claim` */
  async claim(tinId: string): Promise<boolean> {
    const fullUrl = this.url(`/cellar/${encodeURIComponent(tinId)}/claim`);
    const res = await this.fetchImpl(fullUrl, {
      method: 'GET',
      credentials: 'include',
    });
    if (res.status === 404) return false;
    if (!res.ok) {
      let errText = '';
      try {
        errText = await res.text();
      } catch {
        errText = '';
      }
      throw new AlhalteApiError(res.status, 'GET', fullUrl, errText);
    }
    return true;
  }

  // =========================================================================
  // banquette endpoints
  // =========================================================================

  /** `GET {base}/banquette/{room}/manifest/list` */
  async listManifests(roomId: string): Promise<ManifestRecord[]> {
    const parsed = await this.getToml(`/banquette/${encodeURIComponent(roomId)}/manifest/list`);
    const manifests = Array.isArray(parsed.manifests) ? parsed.manifests : [];
    return manifests.map((entry) => {
      const m = entry as TomlRecord;
      return {
        manifest_id: String(m.manifest_id ?? ''),
        timestamp: toNumber(m.timestamp),
        body: String(m.body ?? ''),
      };
    });
  }

  /** `POST {base}/banquette/{room}/manifest/new` */
  async newManifest(roomId: string, tomlBody: string): Promise<{ manifest_id: string }> {
    const parsed = await this.sendToml(
      'POST',
      `/banquette/${encodeURIComponent(roomId)}/manifest/new`,
      tomlBody,
    );
    return { manifest_id: String(parsed.manifest_id ?? '') };
  }

  /** `PUT {base}/banquette/{room}/manifest/{hex}/set` */
  async setManifest(roomId: string, manifestId: string, tomlBody: string): Promise<void> {
    await this.sendToml(
      'PUT',
      `/banquette/${encodeURIComponent(roomId)}/manifest/${encodeURIComponent(manifestId)}/set`,
      tomlBody,
    );
  }

  /** `POST {base}/banquette/{room}/channel/{hex}/append` */
  async appendChannel(
    roomId: string,
    addrHex: string,
    payloadUtf8: string | Uint8Array,
  ): Promise<ChannelAppendResult> {
    const bodyBytes =
      typeof payloadUtf8 === 'string'
        ? new TextEncoder().encode(payloadUtf8)
        : new Uint8Array(payloadUtf8);
    const res = await this.request(
      'POST',
      `/banquette/${encodeURIComponent(roomId)}/channel/${encodeURIComponent(addrHex)}/append`,
      {
        headers: {
          'Content-Type': 'application/octet-stream',
        },
        body: bodyBytes,
      },
    );
    const text = await res.text();
    const parsed = (text.trim() ? parseToml(text) : {}) as TomlRecord;
    return {
      head: String(parsed.head ?? ''),
      seq: toNumber(parsed.seq),
      timestamp: toNumber(parsed.timestamp),
      entropy: String(parsed.entropy ?? ''),
    };
  }

  /** `GET {base}/banquette/{room}/channel/{hex}/catchup?after={seq}` */
  async catchupChannel(
    roomId: string,
    addrHex: string,
    afterSeq = 0,
  ): Promise<CatchupMessageItem[]> {
    const parsed = await this.getToml(
      `/banquette/${encodeURIComponent(roomId)}/channel/${encodeURIComponent(addrHex)}/catchup?after=${Math.max(0, Math.trunc(afterSeq))}`,
    );
    const messages = Array.isArray(parsed.messages) ? parsed.messages : [];
    return messages.map((entry) => {
      const m = entry as TomlRecord;
      const item: CatchupMessageItem = {
        head: String(m.head ?? ''),
        seq: toNumber(m.seq),
        timestamp: toNumber(m.timestamp),
        entropy: String(m.entropy ?? ''),
        payload_b64: String(m.payload_b64 ?? ''),
      };
      const accountId = toOptionalString(m.account_id);
      if (accountId !== undefined) item.account_id = accountId;
      if (typeof m.payload === 'string') item.payload = m.payload;
      return item;
    });
  }

  /** `GET {base}/banquette/{room}/state/{hex}/read` */
  async readState(roomId: string, addrHex: string): Promise<StateReadResponse> {
    const parsed = await this.getToml(
      `/banquette/${encodeURIComponent(roomId)}/state/${encodeURIComponent(addrHex)}/read`,
    );
    const resp: StateReadResponse = {
      incrn: normalizeIncrnHex(parsed.incrn),
      seq: toNumber(parsed.seq),
      entries: toStringRecord(parsed.entries),
    };
    if (parsed.entries_b64 && typeof parsed.entries_b64 === 'object') {
      resp.entries_b64 = toStringRecord(parsed.entries_b64);
    }
    return resp;
  }

  /** `POST {base}/banquette/{room}/state/{hex}/mutate` */
  async mutateState(
    roomId: string,
    addrHex: string,
    setMap: Record<string, unknown>,
    deleteKeys: string[] = [],
    setB64?: Record<string, string>,
  ): Promise<StateMutateResponse> {
    const body: Record<string, unknown> = {
      set: sanitizeTomlTable(setMap),
      delete: deleteKeys,
    };
    if (setB64 && Object.keys(setB64).length > 0) {
      body.set_b64 = sanitizeTomlTable(setB64);
    }
    const parsed = await this.sendToml(
      'POST',
      `/banquette/${encodeURIComponent(roomId)}/state/${encodeURIComponent(addrHex)}/mutate`,
      body,
    );
    return {
      incrn: normalizeIncrnHex(parsed.incrn),
      seq: toNumber(parsed.seq),
    };
  }

  /** `POST {base}/banquette/{room}/state/{hex}/snapshot/take` */
  async takeSnapshot(
    roomId: string,
    addrHex: string,
    keys: string[],
  ): Promise<{ snap: number }> {
    const parsed = await this.sendToml(
      'POST',
      `/banquette/${encodeURIComponent(roomId)}/state/${encodeURIComponent(addrHex)}/snapshot/take`,
      { keys },
    );
    return { snap: toNumber(parsed.snap) };
  }

  /** `POST {base}/banquette/{room}/state/{hex}/snapshot/get` */
  async getSnapshots(
    roomId: string,
    addrHex: string,
    snaps: number[],
  ): Promise<SnapshotItem[]> {
    if (snaps.length === 0) return [];
    const parsed = await this.sendToml(
      'POST',
      `/banquette/${encodeURIComponent(roomId)}/state/${encodeURIComponent(addrHex)}/snapshot/get`,
      { snaps },
    );
    const list = Array.isArray(parsed.snapshots) ? parsed.snapshots : [];
    return list.map((entry) => {
      const s = entry as TomlRecord;
      const item: SnapshotItem = {
        snap: toNumber(s.snap),
        entries: toStringRecord(s.entries),
      };
      if (s.entries_b64 && typeof s.entries_b64 === 'object') {
        item.entries_b64 = toStringRecord(s.entries_b64);
      }
      return item;
    });
  }

  /** `GET {base}/banquette/{room}/members` */
  async listRoomMembers(roomId: string): Promise<RoomMember[]> {
    const parsed = await this.getToml(`/banquette/${encodeURIComponent(roomId)}/members`);
    const list = Array.isArray(parsed.members) ? (parsed.members as TomlRecord[]) : [];
    return list
      .map((item) => ({
        user_id: String(item.user_id ?? '').trim().toLowerCase(),
        active: Boolean(item.active),
      }))
      .filter((m) => m.user_id.length > 0);
  }

  /** Synchronous URL builder for `GET {base}/banquette/{room}/backup`. */
  backupUrl(roomId: string): string {
    return this.url(`/banquette/${encodeURIComponent(roomId)}/backup`);
  }

  /**
   * Subscribes to `GET {base}/banquette/{room}/notify` via `EventSource`
   * with `withCredentials: true`. Returns an unsubscribe function.
   */
  subscribeNotify(
    roomId: string,
    onEvent: (event: BanquetteNotifyEvent) => void,
    onError?: (err: Event) => void,
    onReconnect?: () => void,
  ): () => void {
    const es = new EventSource(this.url(`/banquette/${encodeURIComponent(roomId)}/notify`), {
      withCredentials: true,
    });
    let hasOpened = false;

    const handleOpen = () => {
      if (hasOpened) {
        onReconnect?.();
      } else {
        hasOpened = true;
      }
    };

    const handleChannelHead = (evt: MessageEvent<string>) => {
      try {
        const data = JSON.parse(evt.data) as { channel?: string; head?: string };
        onEvent({
          type: 'channel_head',
          channel: String(data.channel ?? ''),
          head: String(data.head ?? ''),
        });
      } catch {
        // Ignore malformed SSE payload
      }
    };

    const handleStateDelta = (evt: MessageEvent<string>) => {
      try {
        const data = JSON.parse(evt.data) as {
          state?: string;
          incrn?: unknown;
          seq?: unknown;
          set?: unknown;
          delete?: unknown;
        };
        onEvent({
          type: 'state_delta',
          state: String(data.state ?? ''),
          incrn: normalizeIncrnHex(data.incrn),
          seq: toNumber(data.seq),
          set: decodeStateDeltaSet(data.set),
          delete: Array.isArray(data.delete) ? data.delete.map(String) : [],
        });
      } catch {
        // Ignore malformed SSE payload
      }
    };

    const handleManifestNew = (evt: MessageEvent<string>) => {
      try {
        const data = JSON.parse(evt.data) as { manifest_id?: string; timestamp?: unknown };
        onEvent({
          type: 'manifest_new',
          manifest_id: String(data.manifest_id ?? ''),
          timestamp: toNumber(data.timestamp),
        });
      } catch {
        // Ignore malformed SSE payload
      }
    };

    const handleManifestSet = (evt: MessageEvent<string>) => {
      try {
        const data = JSON.parse(evt.data) as { manifest_id?: string; timestamp?: unknown };
        onEvent({
          type: 'manifest_set',
          manifest_id: String(data.manifest_id ?? ''),
          timestamp: toNumber(data.timestamp),
        });
      } catch {
        // Ignore malformed SSE payload
      }
    };

    es.addEventListener('open', handleOpen);
    es.addEventListener('channel_head', handleChannelHead as EventListener);
    es.addEventListener('state_delta', handleStateDelta as EventListener);
    es.addEventListener('manifest_new', handleManifestNew as EventListener);
    es.addEventListener('manifest_set', handleManifestSet as EventListener);

    if (onError) {
      es.addEventListener('error', onError);
    }

    return () => {
      es.removeEventListener('open', handleOpen);
      es.removeEventListener('channel_head', handleChannelHead as EventListener);
      es.removeEventListener('state_delta', handleStateDelta as EventListener);
      es.removeEventListener('manifest_new', handleManifestNew as EventListener);
      es.removeEventListener('manifest_set', handleManifestSet as EventListener);
      if (onError) {
        es.removeEventListener('error', onError);
      }
      es.close();
    };
  }
}
