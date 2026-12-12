import { parse as parseToml, stringify as stringifyToml } from 'smol-toml';
import type {
  AuthMap,
  ManifestRecord,
  ManifestResourceEntry,
  ParsedManifest,
  RoomRolePreset,
} from './types';

// ============================================================================
// Constants & Permission Bitmasks (spec: ARCHITECTURE.md / alhalte-core/auth)
// ============================================================================

export const PERM_NONE = 0b000;
export const PERM_READ = 0b100;
export const PERM_WRITE = 0b010;
export const PERM_OWNERSHIP = 0b001;
export const PERM_READ_WRITE = 0b110;
export const PERM_ALL = 0b111;

export const POSTMASK_PASSTHROUGH = 0b00001111;
export const POSTMASK_ALLOW_ALL = 0b11111111;
export const POSTMASK_SPECTATOR = 0b00000100;
export const POSTMASK_OMNISCIENT_SPECTATOR = 0b01000100;

export const SCHEME_SCENE = 'argenterie.scene';
export const SCHEME_TEMPLATE = 'argenterie.template';
export const SCHEME_CHARACTER = 'argenterie.character';
export const SCHEME_TOMBSTONE = 'argenterie.tombstone';

export const BINDING_LOBBY_ROOMDATA = 'argenterie.lobby.roomdata';
export const BINDING_LOBBY_LOG_PREFIX = 'argenterie.lobby.log.';
export const BINDING_SCENE_TABLETOP = 'argenterie.scene.tabletop';
export const BINDING_SCENE_LOG_PREFIX = 'argenterie.scene.log.';
export const BINDING_CHARACTER_PROFILE = 'argenterie.character.profile';
export const BINDING_CHARACTER_STATUS = 'argenterie.character.status';
export const BINDING_CHARACTER_SECRET = 'argenterie.character.secret';

export const ROOT_MANIFEST_ID = '00000000';

export type { AuthMap };

/** Alias for an 8-bit `postmask` permission table. */
export type PostmaskTable = AuthMap;

/** Input structure accepted by {@link serializeManifestBody}. */
export interface ManifestSerializeInput {
  roomAuth?: AuthMap;
  postmask?: AuthMap;
  meta?: {
    scheme: string;
    auth: AuthMap;
    name?: string;
    parents?: string[];
    extra?: Record<string, unknown>;
  };
  states?: Array<{ binding: string; ptr: number; auth: AuthMap }>;
  channels?: Array<{ binding: string; ptr: number; auth: AuthMap }>;
}

// ============================================================================
// ID Formatting & Splitting
// ============================================================================

/** Formats a 32-bit manifest ID as 8 lowercase hex characters. */
export function formatManifestId(id: number | string): string {
  if (typeof id === 'number') {
    return (id >>> 0).toString(16).padStart(8, '0');
  }
  return id.toLowerCase().padStart(8, '0');
}

/** Formats a 64-bit `(manifest_id << 32) | local_id` address as 16 lowercase hex characters. */
export function formatAddress64(manifestId: string | number, ptr: number): string {
  const mHex = formatManifestId(manifestId);
  const pHex = (ptr >>> 0).toString(16).padStart(8, '0');
  return `${mHex}${pHex}`;
}

/** Splits a 16-hex `Address64` into `{ manifestId, localId }`. */
export function parseAddress64(addrHex: string): { manifestId: string; localId: number } {
  const norm = addrHex.toLowerCase().padStart(16, '0');
  return {
    manifestId: norm.slice(0, 8),
    localId: Number.parseInt(norm.slice(8, 16), 16) >>> 0,
  };
}

/** Splits a 24-hex `Head96` into `{ manifestId, channelId, channelAddr, seq }`. */
export function parseHead96(headHex: string): {
  manifestId: string;
  channelId: number;
  channelAddr: string;
  seq: number;
} {
  const norm = headHex.toLowerCase().padStart(24, '0');
  return {
    manifestId: norm.slice(0, 8),
    channelId: Number.parseInt(norm.slice(8, 16), 16) >>> 0,
    channelAddr: norm.slice(0, 16),
    seq: Number.parseInt(norm.slice(16, 24), 16) >>> 0,
  };
}

// ============================================================================
// r-auth / c-auth / postmask Evaluation
// ============================================================================

/** Evaluates room-level `r-auth` (`0..=7`, uncorrelated with `postmask`). */
export function evalRAuth(rAuth: AuthMap | undefined, userId: string | null): number {
  if (!rAuth) return 0;
  const uid = userId ? userId.toLowerCase() : null;
  const raw = uid && uid in rAuth.users ? rAuth.users[uid] : rAuth.default;
  return raw & 0b111;
}

/** Evaluates the 8-bit `postmask` for `userId`. */
export function evalPostmask(postmask: PostmaskTable | undefined, userId: string | null): number {
  if (!postmask) return POSTMASK_PASSTHROUGH;
  const uid = userId ? userId.toLowerCase() : null;
  const raw = uid && uid in postmask.users ? postmask.users[uid] : postmask.default;
  return raw & 0xff;
}

/**
 * Evaluates content-level `c-auth` followed by `room.postmask`:
 * `((c_auth | ((postmask >> 4) & 0b111)) & (postmask & 0b111)) & 0b111`.
 */
export function evalCAuth(
  cAuth: AuthMap | undefined,
  postmaskTable: PostmaskTable | undefined,
  userId: string | null,
): number {
  if (!cAuth) return 0;
  const uid = userId ? userId.toLowerCase() : null;
  const base = (uid && uid in cAuth.users ? cAuth.users[uid] : cAuth.default) & 0b111;
  const mask = evalPostmask(postmaskTable, uid);
  const orBits = (mask >> 4) & 0b111;
  const andBits = mask & 0b111;
  return ((base | orBits) & andBits) & 0b111;
}

/** Returns `(r-auth, postmask)` values for a standard role preset. */
export function rolePresetToAuth(preset: RoomRolePreset): { rAuth: number; postmask: number } {
  switch (preset) {
    case 'gm':
      return { rAuth: PERM_ALL, postmask: POSTMASK_ALLOW_ALL };
    case 'pl':
      return { rAuth: PERM_READ_WRITE, postmask: POSTMASK_PASSTHROUGH };
    case 'spectator':
      return { rAuth: PERM_READ, postmask: POSTMASK_SPECTATOR };
    case 'omniscient':
      return { rAuth: PERM_READ, postmask: POSTMASK_OMNISCIENT_SPECTATOR };
  }
}

/** Alias for {@link rolePresetToAuth}. */
export const rolePresetValues = rolePresetToAuth;

/** Detects which standard role preset matches `(rAuth, postmask)`, or `'custom'`. */
export function detectRolePreset(rAuth: number, postmask: number): RoomRolePreset | 'custom' {
  const r = rAuth & 0b111;
  const m = postmask & 0xff;
  if (r === PERM_ALL && m === POSTMASK_ALLOW_ALL) return 'gm';
  if (r === PERM_READ_WRITE && m === POSTMASK_PASSTHROUGH) return 'pl';
  if (r === PERM_READ && m === POSTMASK_SPECTATOR) return 'spectator';
  if (r === PERM_READ && m === POSTMASK_OMNISCIENT_SPECTATOR) return 'omniscient';
  return 'custom';
}

// ============================================================================
// Manifest Parsing & Serialization
// ============================================================================

/** Parses a TOML `[*.auth]` or `[room.postmask]` table into an {@link AuthMap}. */
export function parseAuthMap(tbl: unknown, fallbackDefault: number): AuthMap {
  const users: Record<string, number> = {};
  let def = fallbackDefault;
  if (tbl && typeof tbl === 'object' && !Array.isArray(tbl)) {
    for (const [k, v] of Object.entries(tbl as Record<string, unknown>)) {
      const num = typeof v === 'bigint' ? Number(v) : Number(v);
      if (!Number.isFinite(num)) continue;
      if (k === 'default') {
        def = num;
      } else {
        users[k.toLowerCase()] = num;
      }
    }
  }
  return { default: def, users };
}

/** Serializes an {@link AuthMap} with deterministic sorted user keys. */
export function serializeAuthMap(map: AuthMap): Record<string, number> {
  const out: Record<string, number> = { default: map.default };
  for (const uid of Object.keys(map.users).sort()) {
    out[uid] = map.users[uid];
  }
  return out;
}

/** Parses a manifest TOML body string into a structured {@link ParsedManifest}. */
export function parseManifestBody(
  manifestIdRaw: string | number,
  body: string,
  timestamp = 0,
): ParsedManifest {
  const manifestId = formatManifestId(manifestIdRaw);
  const manifestNum = Number.parseInt(manifestId, 16) >>> 0;
  let root: Record<string, unknown> = {};
  try {
    root = parseToml(body) as Record<string, unknown>;
  } catch {
    root = {};
  }

  const roomTbl =
    root.room && typeof root.room === 'object' ? (root.room as Record<string, unknown>) : undefined;
  const roomAuth = roomTbl?.auth ? parseAuthMap(roomTbl.auth, PERM_READ_WRITE) : undefined;
  const postmask = roomTbl?.postmask ? parseAuthMap(roomTbl.postmask, POSTMASK_PASSTHROUGH) : undefined;

  const metaTbl =
    root.meta && typeof root.meta === 'object' ? (root.meta as Record<string, unknown>) : undefined;
  const scheme = typeof metaTbl?.scheme === 'string' ? metaTbl.scheme : undefined;
  const name = typeof metaTbl?.name === 'string' ? metaTbl.name : undefined;
  const parents = Array.isArray(metaTbl?.parents)
    ? metaTbl.parents.map((p) => formatManifestId(String(p)))
    : [];
  const metaAuth = metaTbl?.auth ? parseAuthMap(metaTbl.auth, PERM_READ) : undefined;

  const extraMeta: Record<string, unknown> = {};
  if (metaTbl) {
    for (const [k, v] of Object.entries(metaTbl)) {
      if (k !== 'scheme' && k !== 'auth' && k !== 'name' && k !== 'parents') {
        extraMeta[k] = v;
      }
    }
  }

  const parseResources = (raw: unknown): ManifestResourceEntry[] => {
    if (!Array.isArray(raw)) return [];
    const list: ManifestResourceEntry[] = [];
    for (const item of raw) {
      if (!item || typeof item !== 'object') continue;
      const obj = item as Record<string, unknown>;
      const ptr = typeof obj.ptr === 'bigint' ? Number(obj.ptr) : Number(obj.ptr ?? 0);
      const binding = String(obj.binding ?? '');
      const auth = parseAuthMap(obj.auth, PERM_READ_WRITE);
      list.push({
        binding,
        ptr,
        auth,
        addrHex: formatAddress64(manifestId, ptr),
      });
    }
    return list;
  };

  return {
    manifestId,
    manifestNum,
    timestamp,
    rawBody: body,
    scheme,
    name,
    parents,
    metaAuth,
    roomAuth,
    postmask,
    states: parseResources(root.state),
    channels: parseResources(root.channel),
    extraMeta,
  };
}

/** Parses a `ManifestRecord` TOML body into a structured {@link ParsedManifest}. */
export function parseManifestRecord(record: ManifestRecord): ParsedManifest {
  return parseManifestBody(record.manifest_id, record.body, record.timestamp);
}

/** Serializes a manifest back to TOML compatible with `alhalte-core::ManifestDoc::parse`. */
export function serializeManifestBody(doc: ManifestSerializeInput): string {
  const root: Record<string, unknown> = {};
  if (doc.roomAuth || doc.postmask) {
    root.room = {
      auth: serializeAuthMap(doc.roomAuth ?? { default: PERM_READ_WRITE, users: {} }),
      postmask: serializeAuthMap(doc.postmask ?? { default: POSTMASK_PASSTHROUGH, users: {} }),
    };
  }
  if (doc.meta) {
    const metaObj: Record<string, unknown> = {
      scheme: doc.meta.scheme,
      ...(doc.meta.name !== undefined ? { name: doc.meta.name } : {}),
      ...(doc.meta.parents && doc.meta.parents.length > 0 ? { parents: doc.meta.parents } : {}),
      ...(doc.meta.extra ?? {}),
      auth: serializeAuthMap(doc.meta.auth),
    };
    root.meta = metaObj;
  }
  if (doc.states && doc.states.length > 0) {
    root.state = doc.states.map((s) => ({
      binding: s.binding,
      ptr: s.ptr,
      auth: serializeAuthMap(s.auth),
    }));
  }
  if (doc.channels && doc.channels.length > 0) {
    root.channel = doc.channels.map((c) => ({
      binding: c.binding,
      ptr: c.ptr,
      auth: serializeAuthMap(c.auth),
    }));
  }
  return stringifyToml(root);
}

/** Alias for {@link serializeManifestBody}. */
export const serializeManifest = serializeManifestBody;
