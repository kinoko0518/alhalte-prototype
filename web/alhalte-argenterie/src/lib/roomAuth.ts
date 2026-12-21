import { evalCAuthBitsSync, parseManifestSync, serializeManifestSync } from './orfevre';
import type {
  AuthMap,
  ManifestRecord,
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
export const BINDING_SCENE_EPHEMERAL = 'argenterie.scene.ephemeral';
export const BINDING_LOG_EPHEMERAL_PREFIX = 'argenterie.log.ephemeral.';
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
    parents?: string[];
    extra?: Record<string, unknown>;
  };
  states?: Array<{ binding: string; ptr: number; auth: AuthMap }>;
  channels?: Array<{ binding: string; ptr: number; auth: AuthMap }>;
  ephemerals?: Array<{ binding: string; ptr: number; auth: AuthMap }>;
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
 * Evaluates content-level `c-auth` followed by `room.postmask` via `carte::auth` WASM.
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
  return evalCAuthBitsSync(base, mask);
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
// Manifest Parsing & Serialization (delegated to `carte::manifest` via WASM)
// ============================================================================

/** Parses a manifest TOML body string into a structured {@link ParsedManifest}. */
export function parseManifestBody(
  manifestIdRaw: string | number,
  body: string,
  timestamp = 0,
): ParsedManifest {
  return parseManifestSync(formatManifestId(manifestIdRaw), body, timestamp);
}

/** Parses a `ManifestRecord` TOML body into a structured {@link ParsedManifest}. */
export function parseManifestRecord(record: ManifestRecord): ParsedManifest {
  return parseManifestBody(record.manifest_id, record.body, record.timestamp);
}

/** Serializes a manifest back to canonical TOML compatible with `carte::ManifestDoc::parse`. */
export function serializeManifestBody(doc: ManifestSerializeInput): string {
  return serializeManifestSync({
    ...(doc.roomAuth ? { roomAuth: doc.roomAuth } : {}),
    ...(doc.postmask ? { postmask: doc.postmask } : {}),
    ...(doc.meta
      ? {
          meta: {
            scheme: doc.meta.scheme,
            auth: doc.meta.auth,
            parents: doc.meta.parents ?? [],
            extra: doc.meta.extra ?? {},
          },
        }
      : {}),
    states: doc.states ?? [],
    channels: doc.channels ?? [],
    ephemerals: doc.ephemerals ?? [],
  });
}
