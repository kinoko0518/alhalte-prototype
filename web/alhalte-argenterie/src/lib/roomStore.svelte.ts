import { parse as parseToml, stringify as stringifyToml } from 'smol-toml';
import type { AlhalteApi } from './api';
import {
  declareJargon,
  executeJargon,
  loadCellarJargon,
  loadOfficialJargon,
  type JargonScript,
  type OfficialJargonId,
} from './jargon';
import { resolveCharacterIconUrl } from './resolvers';
import { applyMaterialYouFromImageUrl } from './materialYou';
import {
  convertCcfoliaCharacter,
  exportRoomHtml,
  exportSceneHtml,
  flattenToml,
  renderGenerastHtml,
  type CharacterExportInput,
  type SceneExportInput,
} from './orfevre';
import type {
  AuthMap,
  BackgroundImage,
  BanquetteNotifyEvent,
  BgmTrack,
  CatchupMessageItem,
  ChannelAppendResult,
  CharacterEmotionEntry,
  CharacterParameterEntry,
  CharacterStatusEntry,
  CharacterView,
  ChatMessage,
  FieldPanelItem,
  FieldPieceItem,
  GenerastNode,
  LogTabRef,
  ManifestRecord,
  ManifestResourceEntry,
  ParsedManifest,
  RoomRolePreset,
  SceneView,
  SessionInfo,
  UserProfile,
  Vec2,
  Vec3,
} from './types';

// ============================================================================
// Constants & Permission Helpers (spec: ARCHITECTURE.md / alhalte-core/auth)
// ============================================================================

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
export const PANEL_MUTATE_THROTTLE_MS = 200;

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

/** Evaluates room-level `r-auth` (`0..=7`, uncorrelated with `postmask`). */
export function evalRAuth(rAuth: AuthMap | undefined, userId: string | null): number {
  if (!rAuth) return 0;
  const raw = userId && userId in rAuth.users ? rAuth.users[userId] : rAuth.default;
  return raw & 0b111;
}

/** Evaluates the 8-bit `postmask` for `userId`. */
export function evalPostmask(postmask: AuthMap | undefined, userId: string | null): number {
  if (!postmask) return POSTMASK_PASSTHROUGH;
  const raw = userId && userId in postmask.users ? postmask.users[userId] : postmask.default;
  return raw & 0xff;
}

/**
 * Evaluates content-level `c-auth` followed by `room.postmask`:
 * `((c_auth | ((postmask >> 4) & 0b111)) & (postmask & 0b111)) & 0b111`.
 */
export function evalCAuth(
  cAuth: AuthMap | undefined,
  postmaskTable: AuthMap | undefined,
  userId: string | null,
): number {
  if (!cAuth) return 0;
  const base = (userId && userId in cAuth.users ? cAuth.users[userId] : cAuth.default) & 0b111;
  const mask = evalPostmask(postmaskTable, userId);
  const orBits = (mask >> 4) & 0b111;
  const andBits = mask & 0b111;
  return ((base | orBits) & andBits) & 0b111;
}

/** Returns `(r-auth, postmask)` values for a standard role preset. */
export function rolePresetValues(preset: RoomRolePreset): { rAuth: number; postmask: number } {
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

/** Sorts characters by initiative descending (null / unreadable last, tie-broken by manifestId). */
export function sortCharactersByInitiative(chars: CharacterView[]): CharacterView[] {
  return [...chars].sort((a, b) => {
    const aHas = a.canReadStatus && a.initiative !== null;
    const bHas = b.canReadStatus && b.initiative !== null;
    if (aHas && bHas) {
      if ((b.initiative as number) !== (a.initiative as number)) {
        return (b.initiative as number) - (a.initiative as number);
      }
      return a.manifestId.localeCompare(b.manifestId);
    }
    if (aHas) return -1;
    if (bHas) return 1;
    return a.manifestId.localeCompare(b.manifestId);
  });
}

/**
 * Returns head scenes in the scene DAG: scenes whose `manifestId` does not
 * appear in any other scene's `parents` array (normalized via `formatManifestId`).
 */
export function getHeadScenes(scenes: SceneView[]): SceneView[] {
  const referencedParents = new Set<string>();
  for (const scene of scenes) {
    const selfId = formatManifestId(scene.manifestId);
    for (const parentId of scene.parents) {
      const normParent = formatManifestId(parentId);
      if (normParent !== selfId) {
        referencedParents.add(normParent);
      }
    }
  }
  return scenes.filter((scene) => !referencedParents.has(formatManifestId(scene.manifestId)));
}

/**
 * Returns deduplicated normalized character manifest IDs for pieces placed on `scene`.
 */
export function getScenePieceCharacterIds(scene: SceneView | undefined): string[] {
  if (!scene) return [];
  const ids = new Set<string>();
  for (const piece of scene.pieces) {
    const raw = piece.linkedTo?.trim();
    if (!raw) continue;
    ids.add(formatManifestId(raw));
  }
  return [...ids];
}

/** Trailing-edge throttle helper (default 200ms) with `.flush()` and `.cancel()`. */
export function createThrottle<Args extends unknown[]>(
  fn: (...args: Args) => void,
  delayMs = PANEL_MUTATE_THROTTLE_MS,
): ((...args: Args) => void) & { flush: () => void; cancel: () => void } {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let lastArgs: Args | null = null;
  let lastRun = 0;

  const invoke = () => {
    if (lastArgs !== null) {
      const args = lastArgs;
      lastArgs = null;
      lastRun = Date.now();
      fn(...args);
    }
  };

  const throttled = (...args: Args) => {
    lastArgs = args;
    const now = Date.now();
    const remaining = delayMs - (now - lastRun);
    if (remaining <= 0) {
      if (timer !== null) {
        clearTimeout(timer);
        timer = null;
      }
      invoke();
    } else if (timer === null) {
      timer = setTimeout(() => {
        timer = null;
        invoke();
      }, remaining);
    }
  };

  throttled.flush = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    invoke();
  };

  throttled.cancel = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    lastArgs = null;
  };

  return throttled;
}

// ============================================================================
// Manifest Parsing & Serialization
// ============================================================================

function parseAuthMap(tbl: unknown, fallbackDefault: number): AuthMap {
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

function serializeAuthMap(map: AuthMap): Record<string, number> {
  const out: Record<string, number> = { default: map.default };
  for (const uid of Object.keys(map.users).sort()) {
    out[uid] = map.users[uid];
  }
  return out;
}

/** Parses a `ManifestRecord` TOML body into a structured `ParsedManifest`. */
export function parseManifestRecord(record: ManifestRecord): ParsedManifest {
  const manifestId = formatManifestId(record.manifest_id);
  const manifestNum = Number.parseInt(manifestId, 16) >>> 0;
  let root: Record<string, unknown> = {};
  try {
    root = parseToml(record.body) as Record<string, unknown>;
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
    timestamp: record.timestamp,
    rawBody: record.body,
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

/** Serializes a manifest back to TOML compatible with `alhalte-core::ManifestDoc::parse`. */
export function serializeManifest(doc: {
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
}): string {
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

// ============================================================================
// State Leaf Helpers
// ============================================================================

function parseStateLeaf(raw: string | undefined): unknown {
  if (raw === undefined) return undefined;
  const trimmed = raw.trim();
  if (trimmed === 'true') return true;
  if (trimmed === 'false') return false;
  if (/^-?\d+(\.\d+)?$/.test(trimmed)) {
    const n = Number(trimmed);
    if (Number.isFinite(n)) return n;
  }
  if (
    trimmed.startsWith('"') ||
    trimmed.startsWith("'") ||
    trimmed.startsWith('[') ||
    trimmed.startsWith('{')
  ) {
    try {
      const parsed = parseToml(`_v = ${trimmed}`) as { _v?: unknown };
      if ('_v' in parsed) {
        return parsed._v;
      }
    } catch {
      // Fall through to raw string
    }
  }
  return raw;
}

function asString(entries: Record<string, string>, ...keys: string[]): string | undefined {
  for (const key of keys) {
    if (key in entries) {
      const v = parseStateLeaf(entries[key]);
      if (typeof v === 'string') return v;
      if (v !== undefined && v !== null) return String(v);
    }
  }
  return undefined;
}

function asNumber(entries: Record<string, string>, ...keys: string[]): number | undefined {
  for (const key of keys) {
    if (key in entries) {
      const v = parseStateLeaf(entries[key]);
      if (typeof v === 'number' && Number.isFinite(v)) return v;
      if (typeof v === 'string' && v.trim() !== '') {
        const n = Number(v);
        if (Number.isFinite(n)) return n;
      }
    }
  }
  return undefined;
}

function asBool(entries: Record<string, string>, ...keys: string[]): boolean | undefined {
  for (const key of keys) {
    if (key in entries) {
      const v = parseStateLeaf(entries[key]);
      if (typeof v === 'boolean') return v;
      if (v === 'true') return true;
      if (v === 'false') return false;
    }
  }
  return undefined;
}

function parseTabletopItems(entries: Record<string, string>): {
  panels: FieldPanelItem[];
  pieces: FieldPieceItem[];
  bgms: BgmTrack[];
  bgi?: BackgroundImage;
} {
  const panelIds = new Set<string>();
  const pieceIds = new Set<string>();
  const bgmIds = new Set<string>();

  for (const key of Object.keys(entries)) {
    const pm = /^(?:argenterie\.field\.panel|panels)\.([^.]+)\./.exec(key);
    if (pm) panelIds.add(unquoteTomlSegment(pm[1]));
    const pcm = /^(?:argenterie\.field\.piece|pieces)\.([^.]+)\./.exec(key);
    if (pcm) pieceIds.add(unquoteTomlSegment(pcm[1]));
    const bm = /^bgms\.([^.]+)\./.exec(key);
    if (bm) bgmIds.add(unquoteTomlSegment(bm[1]));
  }

  const panels: FieldPanelItem[] = [...panelIds].sort().map((id) => ({
    id,
    mimetype:
      asString(entries, `argenterie.field.panel.${id}.mimetype`, `panels.${id}.mimetype`) ??
      'image/png',
    tin: asString(entries, `argenterie.field.panel.${id}.tin`, `panels.${id}.tin`) ?? '',
    locked:
      asBool(entries, `argenterie.field.panel.${id}.locked`, `panels.${id}.locked`) ?? false,
    size: {
      x: asNumber(entries, `argenterie.field.panel.${id}.size.x`, `panels.${id}.size.x`) ?? 200,
      y: asNumber(entries, `argenterie.field.panel.${id}.size.y`, `panels.${id}.size.y`) ?? 200,
    },
    pos: {
      x: asNumber(entries, `argenterie.field.panel.${id}.pos.x`, `panels.${id}.pos.x`) ?? 0,
      y: asNumber(entries, `argenterie.field.panel.${id}.pos.y`, `panels.${id}.pos.y`) ?? 0,
      z: asNumber(entries, `argenterie.field.panel.${id}.pos.z`, `panels.${id}.pos.z`) ?? 0,
    },
  }));

  const pieces: FieldPieceItem[] = [...pieceIds].sort().map((id) => ({
    id,
    linkedTo:
      asString(
        entries,
        `argenterie.field.piece.${id}.linked-to`,
        `argenterie.field.piece.${id}.linkedTo`,
        `argenterie.field.piece.${id}.linked_to`,
        `pieces.${id}.linkedTo`,
        `pieces.${id}.linked_to`,
        `pieces.${id}.linked-to`,
      ) ?? '',
    locked:
      asBool(entries, `argenterie.field.piece.${id}.locked`, `pieces.${id}.locked`) ?? false,
    size: {
      x: asNumber(entries, `argenterie.field.piece.${id}.size.x`, `pieces.${id}.size.x`) ?? 80,
      y: asNumber(entries, `argenterie.field.piece.${id}.size.y`, `pieces.${id}.size.y`) ?? 80,
    },
    pos: {
      x: asNumber(entries, `argenterie.field.piece.${id}.pos.x`, `pieces.${id}.pos.x`) ?? 0,
      y: asNumber(entries, `argenterie.field.piece.${id}.pos.y`, `pieces.${id}.pos.y`) ?? 0,
      z: asNumber(entries, `argenterie.field.piece.${id}.pos.z`, `pieces.${id}.pos.z`) ?? 10,
    },
  }));

  const bgms: BgmTrack[] = [...bgmIds]
    .sort()
    .map((id) => ({
      id,
      mimetype: asString(entries, `bgms.${id}.mimetype`) ?? 'audio/mpeg',
      tin: asString(entries, `bgms.${id}.tin`) ?? '',
      name: asString(entries, `bgms.${id}.name`),
    }))
    .filter((b) => b.tin !== '');

  const bgiTin = asString(entries, 'bgi.tin');
  const bgi: BackgroundImage | undefined = bgiTin
    ? {
        mimetype: asString(entries, 'bgi.mimetype') ?? 'image/png',
        tin: bgiTin,
        size: {
          x: asNumber(entries, 'bgi.size.x') ?? 1920,
          y: asNumber(entries, 'bgi.size.y') ?? 1080,
        },
      }
    : undefined;

  return { panels, pieces, bgms, bgi };
}

function decodeBase64Bytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) {
    bytes[i] = bin.charCodeAt(i);
  }
  return bytes;
}

function unquoteTomlSegment(seg: string): string {
  const s = seg.trim();
  if (s.startsWith('"') && s.endsWith('"')) {
    try {
      return JSON.parse(s) as string;
    } catch {
      return s.slice(1, -1);
    }
  }
  return s;
}

function randomHex8(): string {
  const bytes = new Uint8Array(4);
  if (typeof crypto !== 'undefined' && crypto.getRandomValues) {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  return [...bytes].map((b) => b.toString(16).padStart(2, '0')).join('');
}

function buildPieceEntries(
  pieceId: string,
  linkedTo: string,
  opts: { locked?: boolean; size?: Vec2; pos?: Vec3 } = {},
): Record<string, unknown> {
  const prefix = `argenterie.field.piece.${pieceId}`;
  return {
    [`${prefix}.linked-to`]: linkedTo ? formatManifestId(linkedTo) : '',
    [`${prefix}.locked`]: opts.locked ?? false,
    [`${prefix}.size.x`]: opts.size?.x ?? 256,
    [`${prefix}.size.y`]: opts.size?.y ?? 256,
    [`${prefix}.pos.x`]: opts.pos?.x ?? 120,
    [`${prefix}.pos.y`]: opts.pos?.y ?? 120,
    [`${prefix}.pos.z`]: opts.pos?.z ?? 1,
  };
}

// ============================================================================
// Room Store (Svelte 5 Runes)
// ============================================================================

export interface SendMessageOptions {
  speaker?: string;
  characterId?: string;
  emotion?: string;
  replyTo?: string;
  attachments?: string[];
  se?: string;
  cutin?: string;
  staging?: string;
  scripts?: JargonScript[];
}

export interface CreateSceneOptions {
  parents?: string[];
  copyTabletopFrom?: string;
  tabs?: string[];
  isSecret?: boolean;
  allowedUserIds?: string[];
  assignedUserIds?: string[];
  initialPieces?: FieldPieceItem[];
}

export interface SplitSceneTargetSpec {
  name?: string;
  isSecret?: boolean;
  templateSceneId?: string | null;
  userIds: string[];
}

export interface CreateCharacterInput {
  name: string;
  picture?: string;
  icon?: string;
  initiative?: number | null;
  hideStatus?: boolean;
  memo?: string;
  refUrl?: string;
  chatPalette?: string[];
  statuses?: CharacterStatusEntry[];
  parameters?: CharacterParameterEntry[];
  emotions?: CharacterEmotionEntry[];
}

export interface UpdateCharacterStatusInput {
  initiative?: number | null;
  statuses?:
    | CharacterStatusEntry[]
    | Record<string, { current?: number; value?: number; max?: number }>;
  parameters?: CharacterParameterEntry[];
}

export interface UpdateRoomAuthInput {
  rAuth?: AuthMap;
  postmask?: AuthMap;
}

export interface CreateTabOptions {
  defaultAuth?: number;
}

export interface ExportLogOptions {
  scope?: 'scene' | 'room';
  sceneManifestId?: string;
  format?: 'html' | 'toml';
}

interface StateCacheEntry {
  incrn: string;
  seq: number;
  entries: Record<string, string>;
  awaitingRead: boolean;
  pendingDeltas: Array<{
    incrn: string;
    seq: number;
    set: Record<string, string>;
    delete: string[];
  }>;
}

interface ChannelCacheEntry {
  localHeadSeq: number;
  rawItems: Map<number, CatchupMessageItem>;
  messages: ChatMessage[];
}

/** Creates a Svelte 5 runes-based reactive room store for a given `roomId`. */
export function createRoomStore(roomId: string, api: AlhalteApi) {
  let loading = $state(false);
  let error = $state<string | null>(null);
  let currentUser = $state<SessionInfo | null>(null);
  let manifests = $state<ParsedManifest[]>([]);
  let stateCache = $state<Record<string, StateCacheEntry>>({});
  let channelCache = $state<Record<string, ChannelCacheEntry>>({});
  let userProfiles = $state<Record<string, UserProfile>>({});
  let snapshotCache = new Map<string, Record<string, string>>();
  let activeSceneId = $state<string>(ROOT_MANIFEST_ID);
  let activeTabAddr = $state<string>('');
  let lastAppliedBgiTin = '';

  let unsubscribeNotify: (() => void) | null = null;
  const panelThrottleMap = new Map<
    string,
    ReturnType<typeof createThrottle<[Record<string, unknown>, string[]]>>
  >();

  const currentUserId = $derived(currentUser?.user_id ?? null);

  const rootManifest = $derived(manifests.find((m) => m.manifestId === ROOT_MANIFEST_ID));
  const rAuthTable = $derived(rootManifest?.roomAuth);
  const postmaskTable = $derived(rootManifest?.postmask);

  const userRAuthBits = $derived(evalRAuth(rAuthTable, currentUserId));
  const userPostmaskBits = $derived(evalPostmask(postmaskTable, currentUserId));

  const canReadRoom = $derived((userRAuthBits & PERM_READ) !== 0);
  const canWriteRoom = $derived((userRAuthBits & PERM_WRITE) !== 0);
  const isRoomOwner = $derived((userRAuthBits & PERM_OWNERSHIP) !== 0);
  const effectiveRole = $derived(detectRolePreset(userRAuthBits, userPostmaskBits));

  const lobbyRoomDataAddr = $derived(
    rootManifest?.states.find((s) => s.binding === BINDING_LOBBY_ROOMDATA)?.addrHex ?? '',
  );
  const roomData = $derived(
    lobbyRoomDataAddr ? (stateCache[lobbyRoomDataAddr]?.entries ?? {}) : {},
  );
  const roomName = $derived(
    asString(roomData, 'name', 'argenterie.lobby.roomdata.name') ?? 'Alhalte Room',
  );

  const activeJargonPresets = $derived.by<OfficialJargonId[]>(() => {
    const raw = parseStateLeaf(roomData['jargon.presets']);
    if (Array.isArray(raw)) {
      return raw.filter((v): v is OfficialJargonId => typeof v === 'string');
    }
    return ['coc6', 'cccl', 'aozora'];
  });

  const activeJargonCustomTins = $derived.by<string[]>(() => {
    const raw = parseStateLeaf(roomData['jargon.custom_tins']);
    if (Array.isArray(raw)) {
      return raw.filter((v): v is string => typeof v === 'string' && v.length > 0);
    }
    return [];
  });

  function buildTabRef(
    manifestId: string,
    ch: ManifestResourceEntry,
    isGlobal: boolean,
  ): LogTabRef {
    const cBits = evalCAuth(ch.auth, postmaskTable, currentUserId);
    const prefix = isGlobal ? BINDING_LOBBY_LOG_PREFIX : BINDING_SCENE_LOG_PREFIX;
    const rawName = ch.binding.startsWith(prefix) ? ch.binding.slice(prefix.length) : ch.binding;
    return {
      name: rawName || (isGlobal ? '雑談' : 'シーン'),
      addrHex: ch.addrHex,
      binding: ch.binding,
      isGlobal,
      manifestId,
      channelPtr: ch.ptr,
      canRead: canReadRoom && (cBits & PERM_READ) !== 0,
      canWrite: canWriteRoom && (cBits & PERM_WRITE) !== 0,
      isOwner: (cBits & PERM_OWNERSHIP) !== 0,
    };
  }

  const globalTabs = $derived.by<LogTabRef[]>(() => {
    if (!rootManifest) return [];
    return rootManifest.channels
      .filter((ch) => ch.binding.startsWith(BINDING_LOBBY_LOG_PREFIX))
      .map((ch) => buildTabRef(rootManifest.manifestId, ch, true));
  });

  const scenes = $derived.by<SceneView[]>(() => {
    const list: SceneView[] = [];
    for (const m of manifests) {
      const isLobby = m.manifestId === ROOT_MANIFEST_ID;
      if (!isLobby && m.scheme !== SCHEME_SCENE) continue;
      const tabletopEntry = m.states.find((s) => s.binding === BINDING_SCENE_TABLETOP);
      const tabletopAddr = tabletopEntry?.addrHex ?? '';
      const ttEntries = tabletopAddr ? (stateCache[tabletopAddr]?.entries ?? {}) : {};
      const parsedTt = parseTabletopItems(ttEntries);

      const userIdSet = new Set<string>();
      for (const [k, rawVal] of Object.entries(ttEntries)) {
        const match = /^argenterie\.meta\.users\.(.+)$/.exec(k);
        if (match) {
          const parsed = parseStateLeaf(rawVal);
          if (parsed === true || parsed === 'true') {
            const rawUid = unquoteTomlSegment(match[1]).trim().toLowerCase();
            if (rawUid) {
              userIdSet.add(rawUid);
            }
          }
        }
      }
      const userIds = [...userIdSet];

      const sceneName =
        m.name ??
        asString(ttEntries, 'name', 'argenterie.scene.tabletop.name') ??
        '';

      const localTabs = m.channels
        .filter((ch) => ch.binding.startsWith(BINDING_SCENE_LOG_PREFIX))
        .map((ch) => buildTabRef(m.manifestId, ch, false));

      list.push({
        manifestId: m.manifestId,
        name: sceneName,
        isLobby,
        tabletopStateAddr: tabletopAddr,
        parents: m.parents,
        userIds,
        localTabs,
        panels: parsedTt.panels,
        pieces: parsedTt.pieces,
        bgms: parsedTt.bgms,
        bgi: parsedTt.bgi,
      });
    }
    return list;
  });

  const lobbyScene = $derived(scenes.find((s) => s.isLobby));
  const activeScene = $derived(
    scenes.find((s) => s.manifestId === activeSceneId) ?? scenes[0],
  );

  const characters = $derived.by<CharacterView[]>(() => {
    const list: CharacterView[] = [];
    for (const m of manifests) {
      if (m.scheme !== SCHEME_CHARACTER) continue;
      const profileEntry = m.states.find((s) => s.binding === BINDING_CHARACTER_PROFILE);
      const statusEntry = m.states.find((s) => s.binding === BINDING_CHARACTER_STATUS);
      const secretEntry = m.states.find((s) => s.binding === BINDING_CHARACTER_SECRET);

      const profileAddr = profileEntry?.addrHex ?? formatAddress64(m.manifestId, 1);
      const statusAddr = statusEntry?.addrHex ?? formatAddress64(m.manifestId, 2);
      const secretAddr = secretEntry?.addrHex ?? formatAddress64(m.manifestId, 3);

      const statusBits = statusEntry
        ? evalCAuth(statusEntry.auth, postmaskTable, currentUserId)
        : 0;
      const canReadStatus = canReadRoom && (statusBits & PERM_READ) !== 0;
      const canWriteStatus = canWriteRoom && (statusBits & PERM_WRITE) !== 0;

      const pEntries = stateCache[profileAddr]?.entries ?? {};
      const sEntries = canReadStatus ? (stateCache[statusAddr]?.entries ?? {}) : {};

      const name =
        asString(pEntries, 'argenterie.character.name', 'name') ??
        m.name ??
        `Character ${m.manifestId}`;
      const picture = asString(
        pEntries,
        'picture',
        'argenterie.character.picture',
      );
      const icon = asString(
        pEntries,
        'icon',
        'argenterie.character.icon_url',
        'argenterie.profile.icon_url',
      );
      const memo =
        asString(
          pEntries,
          'memo',
          'argenterie.profile.memo',
          'argenterie.profile.character-memo',
        ) ?? '';
      const refUrl =
        asString(
          pEntries,
          'refUrl',
          'argenterie.profile.external_url',
          'argenterie.character.external_url',
          'argenterie.profile.ref-url',
        ) ?? '';

      const paletteRaw = parseStateLeaf(
        pEntries['argenterie.chat-palette.lines'] ??
          pEntries['argenterie.chat-palette.chplt'] ??
          pEntries.chatPalette,
      );
      let chatPalette: string[] = [];
      if (Array.isArray(paletteRaw)) {
        chatPalette = paletteRaw.map(String);
      } else if (typeof paletteRaw === 'string' && paletteRaw.length > 0) {
        chatPalette = paletteRaw.split(/\r?\n/).filter((l) => l.length > 0);
      } else {
        const cmds = asString(
          pEntries,
          'argenterie.chat-palette.commands',
          'argenterie.chat-palette.chplt',
        );
        if (cmds) chatPalette = cmds.split(/\r?\n/).filter((l) => l.length > 0);
      }

      const facesRaw = parseStateLeaf(pEntries['argenterie.profile.faces'] ?? pEntries.emotions);
      const emotions: CharacterEmotionEntry[] = Array.isArray(facesRaw)
        ? facesRaw
            .filter((f): f is Record<string, unknown> => Boolean(f && typeof f === 'object'))
            .map((f) => ({
              label: String(f.label ?? ''),
              icon: typeof f.icon_url === 'string' ? f.icon_url : typeof f.icon === 'string' ? f.icon : undefined,
            }))
            .filter((e) => e.label.length > 0)
        : [];

      let initiative: number | null = null;
      const statuses: CharacterStatusEntry[] = [];
      const parameters: CharacterParameterEntry[] = [];

      if (canReadStatus) {
        const initVal =
          asNumber(
            sEntries,
            'argenterie.status.initiative',
            'argenterie.profile.initiative',
            'initiative',
          ) ?? asNumber(pEntries, 'argenterie.profile.initiative', 'initiative');
        initiative = initVal !== undefined ? initVal : null;

        const statusMap = new Map<string, { value?: number; max?: number }>();
        for (const [k, rawVal] of Object.entries(sEntries)) {
          if (
            k === 'argenterie.status.initiative' ||
            k === 'argenterie.profile.initiative' ||
            k === 'initiative'
          ) {
            continue;
          }
          if (k.startsWith('argenterie.status.') || k.startsWith('status.')) {
            const rest = k.startsWith('argenterie.status.')
              ? k.slice('argenterie.status.'.length)
              : k.slice('status.'.length);

            let label: string | undefined;
            let field: 'value' | 'max' | undefined;

            const dotMatch = /^(.+)\.(value|max)$/.exec(rest);
            if (dotMatch) {
              label = unquoteTomlSegment(dotMatch[1]);
              field = dotMatch[2] as 'value' | 'max';
            } else {
              const dashMatch = /^(.+)-(current|max)$/.exec(rest);
              if (dashMatch) {
                label = unquoteTomlSegment(dashMatch[1]);
                field = dashMatch[2] === 'current' ? 'value' : 'max';
              } else {
                const unquoted = unquoteTomlSegment(rest);
                const quotedDashMatch = /^(.+)-(current|max)$/.exec(unquoted);
                if (quotedDashMatch) {
                  label = quotedDashMatch[1];
                  field = quotedDashMatch[2] === 'current' ? 'value' : 'max';
                }
              }
            }

            if (label && field) {
              const parsedVal = parseStateLeaf(rawVal);
              const num =
                typeof parsedVal === 'number'
                  ? parsedVal
                  : typeof parsedVal === 'string' && /^-?\d+(\.\d+)?$/.test(parsedVal.trim())
                    ? Number(parsedVal.trim())
                    : Number.NaN;
              if (Number.isFinite(num)) {
                const cur = statusMap.get(label) ?? {};
                if (dotMatch || cur[field] === undefined) {
                  cur[field] = num;
                }
                statusMap.set(label, cur);
              }
            }
            continue;
          }
          const prMatch = /^(?:argenterie\.)?parameter\.(.+)$/.exec(k);
          if (prMatch) {
            const label = unquoteTomlSegment(prMatch[1]);
            const val = parseStateLeaf(rawVal);
            parameters.push({
              label,
              value:
                typeof val === 'number' || typeof val === 'boolean' || typeof val === 'string'
                  ? val
                  : String(val ?? ''),
            });
          }
        }
        for (const [label, st] of statusMap.entries()) {
          statuses.push({
            label,
            value: st.value ?? 0,
            ...(st.max !== undefined ? { max: st.max } : {}),
          });
        }
      }

      const ownerUserIdSet = new Set<string>();
      if (m.metaAuth?.users) {
        for (const [uid, bits] of Object.entries(m.metaAuth.users)) {
          if ((bits & PERM_OWNERSHIP) !== 0) {
            const norm = uid.trim().toLowerCase();
            if (norm) ownerUserIdSet.add(norm);
          }
        }
      }
      const ownerUserIds = [...ownerUserIdSet];

      list.push({
        manifestId: m.manifestId,
        profileStateAddr: profileAddr,
        statusStateAddr: statusAddr,
        secretStateAddr: secretAddr,
        ownerUserIds,
        name,
        picture,
        icon,
        canReadStatus,
        canWriteStatus,
        initiative,
        statuses,
        parameters,
        emotions,
        memo,
        refUrl,
        chatPalette,
      });
    }
    return sortCharactersByInitiative(list);
  });

  const messagesByChannel = $derived.by<Record<string, ChatMessage[]>>(() => {
    const out: Record<string, ChatMessage[]> = {};
    for (const [addr, entry] of Object.entries(channelCache)) {
      out[addr] = entry.messages;
    }
    return out;
  });

  const activeTabMessages = $derived(
    activeTabAddr ? (channelCache[activeTabAddr]?.messages ?? []) : [],
  );

  const activeBgms = $derived(activeScene?.bgms ?? []);
  const activeBgi = $derived(activeScene?.bgi);

  const roomMemberUserIds = $derived.by<string[]>(() => {
    const ids = new Set<string>();
    if (rootManifest?.roomAuth?.users) {
      for (const uid of Object.keys(rootManifest.roomAuth.users)) {
        const norm = uid.trim().toLowerCase();
        if (norm) ids.add(norm);
      }
    }
    for (const s of scenes) {
      for (const uid of s.userIds) {
        const norm = uid.trim().toLowerCase();
        if (norm) ids.add(norm);
      }
    }
    if (currentUserId) {
      const norm = currentUserId.trim().toLowerCase();
      if (norm) ids.add(norm);
    }
    return [...ids];
  });

  // -------------------------------------------------------------------------
  // Internal helpers
  // -------------------------------------------------------------------------

  function applyBgiMaterialYouIfNeeded(bgi: BackgroundImage | undefined): void {
    const tin = bgi?.tin ?? '';
    if (tin === lastAppliedBgiTin) return;
    lastAppliedBgiTin = tin;
    const url = tin ? api.downloadUrl(tin) : null;
    void applyMaterialYouFromImageUrl(url);
  }

  async function resolveActiveJargonScripts(): Promise<JargonScript[]> {
    const scripts: JargonScript[] = [];
    for (const preset of activeJargonPresets) {
      try {
        scripts.push(await loadOfficialJargon(preset));
      } catch {
        // Ignore unavailable preset in offline/test environments
      }
    }
    for (const tin of activeJargonCustomTins) {
      try {
        scripts.push(await loadCellarJargon(tin, api));
      } catch {
        // Ignore missing cellar tin
      }
    }
    return scripts;
  }

  function buildWorldFromLocks(
    locks: Record<string, Record<string, string>>,
    speakerChar: CharacterView | undefined,
  ): {
    world: Record<string, unknown>;
    deniedKeys: string[];
    deniedPrefixes: string[];
  } {
    const world: Record<string, unknown> = {};
    const deniedKeys: string[] = [];
    const deniedPrefixes: string[] = [];

    for (const [addrHex, kv] of Object.entries(locks)) {
      const { manifestId } = parseAddress64(addrHex);
      const isCharStatus = speakerChar && addrHex === speakerChar.statusStateAddr;
      const isCharSecret = speakerChar && addrHex === speakerChar.secretStateAddr;

      for (const [k, rawVal] of Object.entries(kv)) {
        const parsedVal = parseStateLeaf(rawVal);
        world[`${addrHex}.${k}`] = parsedVal;
        if (isCharStatus) {
          if (k.startsWith('argenterie.status.')) {
            world[`${manifestId}.status.${k.slice('argenterie.status.'.length)}`] = parsedVal;
          } else if (k.startsWith('status.')) {
            world[`${manifestId}.${k}`] = parsedVal;
          } else if (k.startsWith('argenterie.parameter.')) {
            world[`${manifestId}.parameter.${k.slice('argenterie.parameter.'.length)}`] = parsedVal;
          } else {
            world[`${manifestId}.status.${k}`] = parsedVal;
          }
        } else if (isCharSecret) {
          const clean = k.startsWith('secret.') ? k.slice('secret.'.length) : k;
          world[`${manifestId}.secret.${clean}`] = parsedVal;
        } else {
          world[`${manifestId}.${k}`] = parsedVal;
        }
      }
    }

    if (speakerChar) {
      const hasSecretLock = speakerChar.secretStateAddr in locks;
      if (!hasSecretLock) {
        deniedPrefixes.push(`${speakerChar.manifestId}.secret.`);
        deniedKeys.push(`${speakerChar.manifestId}.secret.pepper`);
      }
    }

    return { world, deniedKeys, deniedPrefixes };
  }

  async function resolveChannelTimeline(
    channelAddrHex: string,
    entry: ChannelCacheEntry,
  ): Promise<ChatMessage[]> {
    const { manifestId, localId } = parseAddress64(channelAddrHex);
    const chManifest = manifests.find((m) => m.manifestId === manifestId);
    const chResource = chManifest?.channels.find((c) => c.ptr === localId);
    const channelOwnerIds = new Set<string>();
    if (chResource) {
      for (const [uid, bits] of Object.entries(chResource.auth.users)) {
        const eff = evalCAuth(
          { default: bits, users: { [uid]: bits } },
          postmaskTable,
          uid,
        );
        if ((eff & PERM_OWNERSHIP) !== 0) {
          channelOwnerIds.add(uid);
        }
      }
    }

    const decoder = new TextDecoder();
    const sortedRaw = [...entry.rawItems.values()].sort((a, b) => a.seq - b.seq);

    // 1. Parse raw message TOML payloads and collect missing lock snapshots.
    const parsedItems: Array<{
      raw: CatchupMessageItem;
      msgTbl: Record<string, unknown>;
      op: 'normal' | 'edit' | 'delete' | 'insert';
      target?: string;
      snapRefs: Record<string, number>;
    }> = [];
    const missingByState = new Map<string, Set<number>>();

    for (const raw of sortedRaw) {
      const text =
        raw.payload !== undefined
          ? raw.payload
          : decoder.decode(decodeBase64Bytes(raw.payload_b64));
      let rootTbl: Record<string, unknown> = {};
      try {
        rootTbl = parseToml(text) as Record<string, unknown>;
      } catch {
        rootTbl = {};
      }
      const msgTbl =
        rootTbl.message && typeof rootTbl.message === 'object'
          ? (rootTbl.message as Record<string, unknown>)
          : {};

      let op: 'normal' | 'edit' | 'delete' | 'insert' = 'normal';
      let target: string | undefined;
      if (typeof msgTbl.op === 'string' && typeof msgTbl.target === 'string') {
        if (msgTbl.op === 'edit' || msgTbl.op === 'delete' || msgTbl.op === 'insert') {
          op = msgTbl.op;
          target = msgTbl.target.toLowerCase();
        }
      } else if (typeof msgTbl.edit === 'string') {
        op = 'edit';
        target = msgTbl.edit.toLowerCase();
      } else if (typeof msgTbl.delete === 'string') {
        op = 'delete';
        target = msgTbl.delete.toLowerCase();
      } else if (typeof msgTbl.insert === 'string') {
        op = 'insert';
        target = msgTbl.insert.toLowerCase();
      }

      const snapRefs: Record<string, number> = {};
      const lockTbl =
        msgTbl.lock && typeof msgTbl.lock === 'object'
          ? (msgTbl.lock as Record<string, unknown>)
          : undefined;
      const snapTbl =
        lockTbl?.snap && typeof lockTbl.snap === 'object'
          ? (lockTbl.snap as Record<string, unknown>)
          : undefined;
      if (snapTbl) {
        for (const [addrHex, snapVal] of Object.entries(snapTbl)) {
          const normAddr = addrHex.toLowerCase();
          const snapNum = typeof snapVal === 'bigint' ? Number(snapVal) : Number(snapVal);
          if (Number.isFinite(snapNum) && snapNum > 0) {
            snapRefs[normAddr] = snapNum;
            const cacheKey = `${normAddr}:${snapNum}`;
            if (!snapshotCache.has(cacheKey)) {
              let set = missingByState.get(normAddr);
              if (!set) {
                set = new Set<number>();
                missingByState.set(normAddr, set);
              }
              set.add(snapNum);
            }
          }
        }
      }

      parsedItems.push({ raw, msgTbl, op, target, snapRefs });
    }

    // Batch-fetch missing snapshots
    for (const [addrHex, snapsSet] of missingByState.entries()) {
      try {
        const fetched = await api.getSnapshots(roomId, addrHex, [...snapsSet]);
        for (const item of fetched) {
          snapshotCache.set(`${addrHex}:${item.snap}`, item.entries);
        }
      } catch {
        // State snapshot may be unreadable (e.g. secret state denied to current viewer);
        // cache empty denial marker so Jargon treats it as denied.
        for (const s of snapsSet) {
          snapshotCache.set(`${addrHex}:${s}`, {});
        }
      }
    }

    // 2. Apply OverwrapMap rules (Normal / Insert / Edit / Delete)
    interface OverwrapEntry {
      head: string;
      seq: number;
      timestamp: number;
      entropy: string;
      userId: string;
      msgTbl: Record<string, unknown>;
      locks: Record<string, Record<string, string>>;
      edited: boolean;
      deleted: boolean;
    }

    const timeline: string[] = [];
    const entriesByHead = new Map<string, OverwrapEntry>();

    const collectLocks = (snapRefs: Record<string, number>): Record<string, Record<string, string>> => {
      const locks: Record<string, Record<string, string>> = {};
      for (const [addrHex, snapNum] of Object.entries(snapRefs)) {
        const entries = snapshotCache.get(`${addrHex}:${snapNum}`);
        if (entries && Object.keys(entries).length > 0) {
          locks[addrHex] = entries;
        }
      }
      return locks;
    };

    for (const item of parsedItems) {
      const head = item.raw.head.toLowerCase();
      const author = (item.raw.account_id ?? '').toLowerCase();

      if (item.op === 'normal') {
        entriesByHead.set(head, {
          head,
          seq: item.raw.seq,
          timestamp: item.raw.timestamp,
          entropy: item.raw.entropy,
          userId: author,
          msgTbl: item.msgTbl,
          locks: collectLocks(item.snapRefs),
          edited: false,
          deleted: false,
        });
        timeline.push(head);
      } else if (item.op === 'insert' && item.target) {
        const targetEntry = entriesByHead.get(item.target);
        if (!targetEntry || targetEntry.seq >= item.raw.seq) continue;
        entriesByHead.set(head, {
          head,
          seq: item.raw.seq,
          timestamp: item.raw.timestamp,
          entropy: item.raw.entropy,
          userId: author,
          msgTbl: item.msgTbl,
          locks: collectLocks(item.snapRefs),
          edited: false,
          deleted: false,
        });
        const pos = timeline.indexOf(item.target);
        if (pos !== -1) timeline.splice(pos, 0, head);
      } else if (item.op === 'edit' && item.target) {
        const orig = entriesByHead.get(item.target);
        if (!orig || orig.seq >= item.raw.seq || orig.deleted) continue;
        const canMod =
          (author !== '' && author === orig.userId) ||
          channelOwnerIds.has(author) ||
          isRoomOwner;
        if (!canMod) continue;
        orig.entropy = item.raw.entropy;
        orig.msgTbl = item.msgTbl;
        orig.locks = collectLocks(item.snapRefs);
        orig.edited = true;
      } else if (item.op === 'delete' && item.target) {
        const orig = entriesByHead.get(item.target);
        if (!orig || orig.seq >= item.raw.seq) continue;
        const canMod =
          (author !== '' && author === orig.userId) ||
          channelOwnerIds.has(author) ||
          isRoomOwner;
        if (!canMod) continue;
        orig.deleted = true;
      }
    }

    // 3. Resolve missing speaker UserProfiles
    const unknownUids = new Set<string>();
    for (const e of entriesByHead.values()) {
      if (e.userId && !(e.userId in userProfiles)) {
        unknownUids.add(e.userId);
      }
    }
    if (unknownUids.size > 0) {
      try {
        const profiles = await api.resolveUsers([...unknownUids]);
        const nextProfiles = { ...userProfiles };
        for (const p of profiles) {
          nextProfiles[p.user_id.toLowerCase()] = p;
        }
        userProfiles = nextProfiles;
      } catch {
        // Ignore profile resolution failure
      }
    }

    // 4. Execute Jargon + orfevre HTML rendering per message
    const jargonScripts = await resolveActiveJargonScripts();
    const sceneManifestId = manifestId;
    const msgScene = scenes.find((s) => s.manifestId === sceneManifestId) ?? activeScene;

    const resolved: ChatMessage[] = [];
    for (const head of timeline) {
      const e = entriesByHead.get(head);
      if (!e) continue;

      if (e.deleted) {
        resolved.push({
          head: e.head,
          seq: e.seq,
          timestamp: e.timestamp,
          entropy: e.entropy,
          userId: e.userId,
          speaker: '',
          content: '',
          renderedHtml: '',
          attachments: [],
          deleted: true,
          edited: e.edited,
        });
        continue;
      }

      const content = typeof e.msgTbl.content === 'string' ? e.msgTbl.content : '';
      const charId =
        typeof e.msgTbl.character_id === 'string'
          ? formatManifestId(e.msgTbl.character_id)
          : undefined;
      const speakerChar = charId ? characters.find((c) => c.manifestId === charId) : undefined;
      const speaker =
        typeof e.msgTbl.speaker === 'string' && e.msgTbl.speaker.length > 0
          ? e.msgTbl.speaker
          : speakerChar?.name ??
            userProfiles[e.userId]?.dispname ??
            userProfiles[e.userId]?.username ??
            '匿名';

      let ast: GenerastNode[] = [{ type: 'Text', text: content }];
      let jargonAttrs: Record<string, unknown> = {};

      if (jargonScripts.length > 0 && content.length > 0) {
        try {
          const { world, deniedKeys, deniedPrefixes } = buildWorldFromLocks(e.locks, speakerChar);
          const out = await executeJargon(jargonScripts, {
            input: content,
            entropy: e.entropy,
            speaker_state_prefix: speakerChar?.manifestId,
            scene_state_prefix: msgScene?.manifestId,
            world,
            denied_keys: deniedKeys,
            denied_prefixes: deniedPrefixes,
          });
          ast = out.ast;
          jargonAttrs = out.attributes;
        } catch {
          ast = [{ type: 'Text', text: content }];
        }
      }

      const renderedHtml = await renderGenerastHtml(ast);
      const attachments = Array.isArray(e.msgTbl.attachments)
        ? e.msgTbl.attachments.map(String)
        : [];
      const staging =
        typeof e.msgTbl.staging === 'string'
          ? e.msgTbl.staging
          : typeof jargonAttrs['staging.diceroll'] === 'string'
            ? jargonAttrs['staging.diceroll']
            : undefined;

      resolved.push({
        head: e.head,
        seq: e.seq,
        timestamp: e.timestamp,
        entropy: e.entropy,
        userId: e.userId,
        speaker,
        emotion: typeof e.msgTbl.emotion === 'string' ? e.msgTbl.emotion : undefined,
        content,
        renderedHtml,
        staging,
        se: typeof e.msgTbl.se === 'string' ? e.msgTbl.se : undefined,
        cutin: typeof e.msgTbl.cutin === 'string' ? e.msgTbl.cutin : undefined,
        replyTo: typeof e.msgTbl.reply_to === 'string' ? e.msgTbl.reply_to : undefined,
        attachments,
        deleted: false,
        edited: e.edited,
      });
    }

    return resolved;
  }

  async function loadAllReadableStates(): Promise<void> {
    const tasks: Promise<void>[] = [];
    for (const m of manifests) {
      for (const st of m.states) {
        const eff = evalCAuth(st.auth, postmaskTable, currentUserId);
        if (canReadRoom && (eff & PERM_READ) !== 0) {
          tasks.push(refreshState(st.addrHex));
        }
      }
    }
    await Promise.allSettled(tasks);
  }

  async function reloadManifests(): Promise<void> {
    const records = await api.listManifests(roomId);
    manifests = records.map(parseManifestRecord);

    // Ensure activeSceneId remains valid
    if (!manifests.some((m) => m.manifestId === activeSceneId)) {
      const firstScene = manifests.find((m) => m.scheme === SCHEME_SCENE) ?? manifests[0];
      if (firstScene) activeSceneId = firstScene.manifestId;
    }

    await loadAllReadableStates();

    // Ensure activeTabAddr points to a readable tab
    const candidateTabs = [
      ...(activeScene?.localTabs ?? []),
      ...globalTabs,
    ].filter((t) => t.canRead);
    if (
      candidateTabs.length > 0 &&
      (!activeTabAddr || !candidateTabs.some((t) => t.addrHex === activeTabAddr))
    ) {
      activeTabAddr = candidateTabs[0].addrHex;
    }
    if (activeTabAddr) {
      await catchupChannel(activeTabAddr);
    }
    applyBgiMaterialYouIfNeeded(activeScene?.bgi);
  }

  function handleNotifyEvent(evt: BanquetteNotifyEvent): void {
    if (evt.type === 'channel_head') {
      const { channelAddr, seq } = parseHead96(evt.head);
      const addr = (evt.channel || channelAddr).toLowerCase();
      const curSeq = channelCache[addr]?.localHeadSeq ?? 0;
      if (seq > curSeq || addr === activeTabAddr) {
        void catchupChannel(addr);
      }
      return;
    }

    if (evt.type === 'state_delta') {
      const addr = evt.state.toLowerCase();
      const decoder = new TextDecoder();
      const decodedSet: Record<string, string> = {};
      for (const [k, rawVal] of Object.entries(evt.set)) {
        if (rawVal instanceof Uint8Array) {
          decodedSet[k] = decoder.decode(rawVal);
        } else if (Array.isArray(rawVal)) {
          decodedSet[k] = decoder.decode(new Uint8Array(rawVal));
        } else {
          decodedSet[k] = String(rawVal);
        }
      }

      const existing = stateCache[addr];
      if (!existing) {
        void refreshState(addr);
        return;
      }

      if (existing.awaitingRead) {
        existing.pendingDeltas.push({
          incrn: evt.incrn,
          seq: evt.seq,
          set: decodedSet,
          delete: evt.delete,
        });
        return;
      }

      if (evt.incrn === existing.incrn && evt.seq === existing.seq + 1) {
        const nextEntries = { ...existing.entries, ...decodedSet };
        for (const k of evt.delete) {
          delete nextEntries[k];
        }
        stateCache = {
          ...stateCache,
          [addr]: {
            ...existing,
            seq: evt.seq,
            entries: nextEntries,
          },
        };
        if (addr === activeScene?.tabletopStateAddr) {
          applyBgiMaterialYouIfNeeded(activeScene.bgi);
        }
      } else if (evt.incrn === existing.incrn && evt.seq <= existing.seq) {
        // Duplicate or already-applied delta
      } else {
        // Incarnation mismatch or sequence gap -> full state/read
        void refreshState(addr);
      }
      return;
    }

    if (evt.type === 'manifest_new' || evt.type === 'manifest_set') {
      void reloadManifests();
    }
  }

  // -------------------------------------------------------------------------
  // Public Actions
  // -------------------------------------------------------------------------

  async function initialize(): Promise<void> {
    loading = true;
    error = null;
    try {
      try {
        currentUser = await api.current();
      } catch {
        currentUser = null;
      }
      await reloadManifests();

      if (unsubscribeNotify) unsubscribeNotify();
      unsubscribeNotify = api.subscribeNotify(roomId, handleNotifyEvent);
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
      throw err;
    } finally {
      loading = false;
    }
  }

  function dispose(): void {
    if (unsubscribeNotify) {
      unsubscribeNotify();
      unsubscribeNotify = null;
    }
    for (const throttled of panelThrottleMap.values()) {
      throttled.flush();
    }
    panelThrottleMap.clear();
  }

  async function refreshState(addrHex: string): Promise<void> {
    const addr = addrHex.toLowerCase();
    const prev = stateCache[addr];
    const entry: StateCacheEntry = prev
      ? { ...prev, awaitingRead: true, pendingDeltas: [] }
      : { incrn: '', seq: 0, entries: {}, awaitingRead: true, pendingDeltas: [] };
    stateCache = { ...stateCache, [addr]: entry };

    try {
      const res = await api.readState(roomId, addr);
      const merged = { ...res.entries };
      let latestSeq = res.seq;

      const cur = stateCache[addr];
      const pending = (cur?.pendingDeltas ?? [])
        .filter((d) => d.incrn === res.incrn && d.seq > res.seq)
        .sort((a, b) => a.seq - b.seq);

      for (const delta of pending) {
        if (delta.seq === latestSeq + 1) {
          Object.assign(merged, delta.set);
          for (const delKey of delta.delete) {
            delete merged[delKey];
          }
          latestSeq = delta.seq;
        }
      }

      stateCache = {
        ...stateCache,
        [addr]: {
          incrn: res.incrn,
          seq: latestSeq,
          entries: merged,
          awaitingRead: false,
          pendingDeltas: [],
        },
      };
      if (addr === activeScene?.tabletopStateAddr) {
        applyBgiMaterialYouIfNeeded(activeScene.bgi);
      }
    } catch (err) {
      const current = stateCache[addr];
      if (current) {
        stateCache = {
          ...stateCache,
          [addr]: { ...current, awaitingRead: false, pendingDeltas: [] },
        };
      }
      throw err;
    }
  }

  async function catchupChannel(channelAddrHex: string): Promise<ChatMessage[]> {
    const addr = channelAddrHex.toLowerCase();
    const existing = channelCache[addr] ?? {
      localHeadSeq: 0,
      rawItems: new Map<number, CatchupMessageItem>(),
      messages: [],
    };
    const items = await api.catchupChannel(roomId, addr, existing.localHeadSeq);
    if (items.length === 0 && addr in channelCache) {
      return existing.messages;
    }

    const nextRaw = new Map(existing.rawItems);
    let maxSeq = existing.localHeadSeq;
    for (const item of items) {
      nextRaw.set(item.seq, item);
      if (item.seq > maxSeq) maxSeq = item.seq;
    }

    const updatedEntry: ChannelCacheEntry = {
      localHeadSeq: maxSeq,
      rawItems: nextRaw,
      messages: existing.messages,
    };
    const messages = await resolveChannelTimeline(addr, updatedEntry);
    updatedEntry.messages = messages;

    channelCache = {
      ...channelCache,
      [addr]: updatedEntry,
    };
    return messages;
  }

  async function setActiveScene(sceneManifestId: string): Promise<void> {
    const id = formatManifestId(sceneManifestId);
    activeSceneId = id;
    const scene = scenes.find((s) => s.manifestId === id);
    if (scene) {
      const readableLocal = scene.localTabs.find((t) => t.canRead);
      if (readableLocal) {
        await setActiveTab(readableLocal.addrHex);
      }
      applyBgiMaterialYouIfNeeded(scene.bgi);
    }
  }

  async function setActiveTab(channelAddrHex: string): Promise<void> {
    const addr = channelAddrHex.toLowerCase();
    activeTabAddr = addr;
    await catchupChannel(addr);
  }

  async function mutateState(
    addrHex: string,
    setMap: Record<string, unknown>,
    deleteKeys: string[] = [],
  ): Promise<void> {
    const addr = addrHex.toLowerCase();
    const res = await api.mutateState(roomId, addr, setMap, deleteKeys);
    const existing = stateCache[addr];
    const nextEntries: Record<string, string> = { ...(existing?.entries ?? {}) };
    for (const [k, v] of Object.entries(setMap)) {
      if (v !== undefined) {
        nextEntries[k] = typeof v === 'string' ? v : JSON.stringify(v);
      }
    }
    for (const k of deleteKeys) {
      delete nextEntries[k];
    }
    stateCache = {
      ...stateCache,
      [addr]: {
        incrn: res.incrn,
        seq: res.seq,
        entries: nextEntries,
        awaitingRead: false,
        pendingDeltas: [],
      },
    };
  }

  async function sendMessage(
    channelAddrHex: string,
    content: string,
    options: SendMessageOptions = {},
  ): Promise<ChannelAppendResult> {
    const addr = channelAddrHex.toLowerCase();
    const { manifestId } = parseAddress64(addr);
    const msgScene = scenes.find((s) => s.manifestId === manifestId) ?? activeScene;
    const speakerChar = options.characterId
      ? characters.find((c) => c.manifestId === formatManifestId(options.characterId!))
      : undefined;

    const scripts = options.scripts ?? (await resolveActiveJargonScripts());
    const snapMap: Record<string, number> = {};
    let declaredKeys: string[] = [];

    if (scripts.length > 0 && content.length > 0) {
      try {
        declaredKeys = await declareJargon(scripts, content, {
          speaker_state_prefix: speakerChar?.manifestId,
          scene_state_prefix: msgScene?.manifestId,
        });
      } catch {
        declaredKeys = [];
      }
    }

    // Take snapshots for referenced states
    if (declaredKeys.length > 0) {
      if (speakerChar) {
        const statusKeys: string[] = [];
        const secretKeys: string[] = [];
        for (const k of declaredKeys) {
          if (k.startsWith('me.secret.') || k.startsWith(`${speakerChar.manifestId}.secret.`)) {
            secretKeys.push(k);
          } else if (
            k.startsWith('me.status.') ||
            k.startsWith('me.parameter.') ||
            k.startsWith(`${speakerChar.manifestId}.status.`) ||
            k.startsWith(`${speakerChar.manifestId}.parameter.`)
          ) {
            statusKeys.push(k);
          }
        }
        if (statusKeys.length > 0 && speakerChar.canReadStatus) {
          const allStatusKeys = Object.keys(stateCache[speakerChar.statusStateAddr]?.entries ?? {});
          const takeKeys = statusKeys.some((k) => k.endsWith('*'))
            ? allStatusKeys
            : statusKeys;
          if (takeKeys.length > 0) {
            const snap = await api.takeSnapshot(roomId, speakerChar.statusStateAddr, takeKeys);
            snapMap[speakerChar.statusStateAddr] = snap.snap;
          }
        }
        if (secretKeys.length > 0) {
          try {
            const secretSnapKeys = Object.keys(
              stateCache[speakerChar.secretStateAddr]?.entries ?? { pepper: '' },
            );
            const snap = await api.takeSnapshot(
              roomId,
              speakerChar.secretStateAddr,
              secretSnapKeys.length > 0 ? secretSnapKeys : ['pepper'],
            );
            snapMap[speakerChar.secretStateAddr] = snap.snap;
          } catch {
            // Viewer/sender lacks secret read permission; omit snap so Jargon sees 'denied'
          }
        }
      }

      if (msgScene && declaredKeys.some((k) => k.startsWith('here.'))) {
        const ttKeys = Object.keys(stateCache[msgScene.tabletopStateAddr]?.entries ?? {});
        if (ttKeys.length > 0) {
          const snap = await api.takeSnapshot(roomId, msgScene.tabletopStateAddr, ttKeys);
          snapMap[msgScene.tabletopStateAddr] = snap.snap;
        }
      }
    }

    const msgTable: Record<string, unknown> = {
      content,
      ...(options.speaker ? { speaker: options.speaker } : {}),
      ...(speakerChar ? { character_id: speakerChar.manifestId } : {}),
      ...(options.emotion ? { emotion: options.emotion } : {}),
      ...(options.replyTo ? { reply_to: options.replyTo } : {}),
      ...(options.attachments && options.attachments.length > 0
        ? { attachments: options.attachments }
        : {}),
      ...(options.se ? { se: options.se } : {}),
      ...(options.cutin ? { cutin: options.cutin } : {}),
      ...(options.staging ? { staging: options.staging } : {}),
    };
    if (Object.keys(snapMap).length > 0) {
      msgTable.lock = { snap: snapMap };
    }

    const payloadToml = stringifyToml({ message: msgTable });
    const appendRes = await api.appendChannel(roomId, addr, payloadToml);

    // Sender writes back Jargon deltas (e.g. cccl :HP-3)
    if (scripts.length > 0 && speakerChar && speakerChar.canWriteStatus && content.length > 0) {
      try {
        const locksForRun: Record<string, Record<string, string>> = {};
        for (const [stAddr, snapNum] of Object.entries(snapMap)) {
          if (stateCache[stAddr]?.entries) {
            locksForRun[stAddr] = stateCache[stAddr].entries;
          } else {
            const fetched = await api.getSnapshots(roomId, stAddr, [snapNum]);
            if (fetched[0]) locksForRun[stAddr] = fetched[0].entries;
          }
        }
        const { world, deniedKeys, deniedPrefixes } = buildWorldFromLocks(
          locksForRun,
          speakerChar,
        );
        const execOut = await executeJargon(scripts, {
          input: content,
          entropy: appendRes.entropy,
          speaker_state_prefix: speakerChar.manifestId,
          scene_state_prefix: msgScene?.manifestId,
          world,
          denied_keys: deniedKeys,
          denied_prefixes: deniedPrefixes,
        });

        const statusMutateSet: Record<string, unknown> = {};
        const prefix = `${speakerChar.manifestId}.status.`;
        for (const [k, v] of Object.entries(execOut.deltas)) {
          if (k.startsWith(prefix)) {
            const rawStatusKey = k.slice(prefix.length);
            if (rawStatusKey.endsWith('-current')) {
              const label = rawStatusKey.slice(0, -'-current'.length);
              statusMutateSet[`argenterie.status.${label}.value`] = v;
            } else {
              statusMutateSet[`argenterie.status.${rawStatusKey}.value`] = v;
            }
          }
        }
        if (Object.keys(statusMutateSet).length > 0) {
          await mutateState(speakerChar.statusStateAddr, statusMutateSet);
        }
      } catch {
        // Ignore Jargon delta writeback error after append succeeded
      }
    }

    await catchupChannel(addr);
    return appendRes;
  }

  async function editMessage(
    channelAddrHex: string,
    targetHeadHex: string,
    newContent: string,
  ): Promise<ChannelAppendResult> {
    const addr = channelAddrHex.toLowerCase();
    const payload = stringifyToml({
      message: {
        op: 'edit',
        target: targetHeadHex.toLowerCase(),
        content: newContent,
      },
    });
    const res = await api.appendChannel(roomId, addr, payload);
    await catchupChannel(addr);
    return res;
  }

  async function deleteMessage(
    channelAddrHex: string,
    targetHeadHex: string,
  ): Promise<ChannelAppendResult> {
    const addr = channelAddrHex.toLowerCase();
    const payload = stringifyToml({
      message: {
        op: 'delete',
        target: targetHeadHex.toLowerCase(),
      },
    });
    const res = await api.appendChannel(roomId, addr, payload);
    await catchupChannel(addr);
    return res;
  }

  async function createScene(
    name: string,
    options: CreateSceneOptions = {},
  ): Promise<string> {
    const creatorUid = currentUserId ? currentUserId.toLowerCase() : null;
    const isSecret = Boolean(options.isSecret);
    const allowedSet = new Set(
      (options.allowedUserIds ?? [])
        .map((u) => u.trim().toLowerCase())
        .filter((u) => u.length > 0),
    );

    let metaAuth: AuthMap;
    let stateAuth: AuthMap;
    let channelAuth: AuthMap;

    if (isSecret) {
      const metaUsers: Record<string, number> = {};
      const rwUsers: Record<string, number> = {};
      for (const allowedUid of allowedSet) {
        if (allowedUid !== creatorUid) {
          metaUsers[allowedUid] = PERM_READ;
          rwUsers[allowedUid] = PERM_READ_WRITE;
        }
      }
      if (creatorUid) {
        metaUsers[creatorUid] = PERM_ALL;
        rwUsers[creatorUid] = PERM_ALL;
      }
      metaAuth = { default: PERM_NONE_VALUE, users: metaUsers };
      stateAuth = { default: PERM_NONE_VALUE, users: { ...rwUsers } };
      channelAuth = { default: PERM_NONE_VALUE, users: { ...rwUsers } };
    } else {
      metaAuth = {
        default: PERM_READ_WRITE,
        users: creatorUid ? { [creatorUid]: PERM_ALL } : {},
      };
      stateAuth = {
        default: PERM_READ_WRITE,
        users: creatorUid ? { [creatorUid]: PERM_ALL } : {},
      };
      channelAuth = {
        default: PERM_READ_WRITE,
        users: creatorUid ? { [creatorUid]: PERM_ALL } : {},
      };
    }

    const trimmedName = name.trim();
    const hasName = trimmedName.length > 0;
    const tabs = options.tabs && options.tabs.length > 0 ? options.tabs : ['シーン'];
    const parents = (options.parents ?? []).map(formatManifestId);

    const manifestBody = serializeManifest({
      meta: {
        scheme: SCHEME_SCENE,
        ...(hasName ? { name: trimmedName } : {}),
        parents,
        auth: metaAuth,
      },
      states: [
        {
          binding: BINDING_SCENE_TABLETOP,
          ptr: 1,
          auth: stateAuth,
        },
      ],
      channels: tabs.map((tab, idx) => ({
        binding: `${BINDING_SCENE_LOG_PREFIX}${tab}`,
        ptr: idx + 1,
        auth: { default: channelAuth.default, users: { ...channelAuth.users } },
      })),
    });

    const { manifest_id } = await api.newManifest(roomId, manifestBody);
    const newId = formatManifestId(manifest_id);
    const tabletopAddr = formatAddress64(newId, 1);

    const initialSet: Record<string, unknown> = {};
    if (options.copyTabletopFrom) {
      const src = scenes.find((s) => s.manifestId === formatManifestId(options.copyTabletopFrom!));
      if (src && stateCache[src.tabletopStateAddr]) {
        for (const [k, v] of Object.entries(stateCache[src.tabletopStateAddr].entries)) {
          if (
            k === 'name' ||
            k === 'argenterie.scene.tabletop.name' ||
            k.startsWith('argenterie.meta.users.') ||
            k.startsWith('argenterie.meta.characters.')
          ) {
            continue;
          }
          if (
            options.initialPieces !== undefined &&
            (k.startsWith('pieces.') || k.startsWith('argenterie.field.piece.'))
          ) {
            continue;
          }
          initialSet[k] = v;
        }
      }
    }
    if (hasName) {
      initialSet.name = trimmedName;
    }
    for (const rawUid of options.assignedUserIds ?? []) {
      const assignedUid = rawUid.trim().toLowerCase();
      if (assignedUid) {
        initialSet[`argenterie.meta.users.${assignedUid}`] = true;
      }
    }
    for (const piece of options.initialPieces ?? []) {
      const pid = piece.id || randomHex8();
      Object.assign(
        initialSet,
        buildPieceEntries(pid, piece.linkedTo, {
          locked: piece.locked,
          size: piece.size,
          pos: piece.pos,
        }),
      );
    }
    if (Object.keys(initialSet).length > 0) {
      await api.mutateState(roomId, tabletopAddr, initialSet);
    }
    await reloadManifests();
    return newId;
  }

  async function splitScenes(
    sourceSceneManifestId: string,
    targets: SplitSceneTargetSpec[],
    options: { remainingUsersByExistingScene?: Record<string, string[]> } = {},
  ): Promise<string[]> {
    const parentId = formatManifestId(sourceSceneManifestId);
    const sourceScene = scenes.find((s) => s.manifestId === parentId);
    const sourcePieces = sourceScene?.pieces ?? [];

    const createdIds: string[] = [];
    for (const target of targets) {
      const targetUserIds = [
        ...new Set(
          target.userIds.map((u) => u.trim().toLowerCase()).filter((u) => u.length > 0),
        ),
      ];
      const targetUserSet = new Set(targetUserIds);
      const piecesToCopy = sourcePieces.filter((p) => {
        if (!p.linkedTo) return false;
        const linkedCharId = formatManifestId(p.linkedTo);
        const ch = characters.find((c) => c.manifestId === linkedCharId);
        if (!ch) return false;
        return ch.ownerUserIds.some((uid) => targetUserSet.has(uid.toLowerCase()));
      });

      const id = await createScene(target.name ?? '', {
        parents: [parentId],
        isSecret: target.isSecret,
        allowedUserIds: targetUserIds,
        assignedUserIds: targetUserIds,
        copyTabletopFrom: target.templateSceneId ?? undefined,
        initialPieces: piecesToCopy,
      });
      createdIds.push(id);
    }

    if (options.remainingUsersByExistingScene) {
      for (const [rawSceneId, remainingList] of Object.entries(
        options.remainingUsersByExistingScene,
      )) {
        const sceneId = formatManifestId(rawSceneId);
        const existingScene = scenes.find((s) => s.manifestId === sceneId);
        if (!existingScene || !existingScene.tabletopStateAddr) continue;

        const remainingSet = new Set(
          remainingList.map((u) => u.trim().toLowerCase()).filter((u) => u.length > 0),
        );
        const existingEntries = stateCache[existingScene.tabletopStateAddr]?.entries ?? {};
        const deleteKeys: string[] = [];
        for (const k of Object.keys(existingEntries)) {
          const match = /^argenterie\.meta\.users\.(.+)$/.exec(k);
          if (match) {
            const uid = unquoteTomlSegment(match[1]).trim().toLowerCase();
            if (!remainingSet.has(uid)) {
              deleteKeys.push(k);
            }
          }
        }
        const setMap: Record<string, unknown> = {};
        for (const uid of remainingSet) {
          setMap[`argenterie.meta.users.${uid}`] = true;
        }
        if (Object.keys(setMap).length > 0 || deleteKeys.length > 0) {
          await mutateState(existingScene.tabletopStateAddr, setMap, deleteKeys);
        }
      }
    }

    return createdIds;
  }

  async function createCharacter(input: CreateCharacterInput): Promise<string> {
    const uid = currentUserId;
    const ownerMap: Record<string, number> = uid ? { [uid]: PERM_ALL } : {};
    const statusDefault = input.hideStatus ? PERM_NONE_VALUE : PERM_READ_WRITE;

    const manifestBody = serializeManifest({
      meta: {
        scheme: SCHEME_CHARACTER,
        name: input.name,
        auth: { default: PERM_READ, users: { ...ownerMap } },
      },
      states: [
        {
          binding: BINDING_CHARACTER_PROFILE,
          ptr: 1,
          auth: { default: PERM_READ_WRITE, users: { ...ownerMap } },
        },
        {
          binding: BINDING_CHARACTER_STATUS,
          ptr: 2,
          auth: { default: statusDefault, users: { ...ownerMap } },
        },
        {
          binding: BINDING_CHARACTER_SECRET,
          ptr: 3,
          auth: { default: PERM_NONE_VALUE, users: { ...ownerMap } },
        },
      ],
    });

    const { manifest_id } = await api.newManifest(roomId, manifestBody);
    const charId = formatManifestId(manifest_id);

    const profileSet: Record<string, unknown> = {
      'argenterie.character.name': input.name,
      memo: input.memo ?? '',
      refUrl: input.refUrl ?? '',
    };
    if (input.picture) profileSet.picture = input.picture;
    if (input.icon) profileSet['argenterie.character.icon_url'] = input.icon;
    if (input.chatPalette) profileSet['argenterie.chat-palette.lines'] = JSON.stringify(input.chatPalette);
    if (input.emotions) profileSet['argenterie.profile.faces'] = JSON.stringify(input.emotions);
    await api.mutateState(roomId, formatAddress64(charId, 1), profileSet);

    const statusSet: Record<string, unknown> = {};
    if (input.initiative !== undefined && input.initiative !== null) {
      statusSet['argenterie.status.initiative'] = input.initiative;
    }
    for (const st of input.statuses ?? []) {
      statusSet[`argenterie.status.${st.label}.value`] = st.value;
      if (st.max !== undefined) statusSet[`argenterie.status.${st.label}.max`] = st.max;
    }
    for (const pr of input.parameters ?? []) {
      statusSet[`argenterie.parameter.${pr.label}`] = pr.value;
    }
    if (Object.keys(statusSet).length > 0) {
      await api.mutateState(roomId, formatAddress64(charId, 2), statusSet);
    }

    const pepperBytes = new Uint8Array(16);
    if (typeof crypto !== 'undefined' && crypto.getRandomValues) {
      crypto.getRandomValues(pepperBytes);
    }
    const pepper = [...pepperBytes].map((b) => b.toString(16).padStart(2, '0')).join('');
    await api.mutateState(roomId, formatAddress64(charId, 3), { pepper });

    if (activeScene?.tabletopStateAddr) {
      await api.mutateState(
        roomId,
        activeScene.tabletopStateAddr,
        buildPieceEntries(randomHex8(), charId),
      );
    }

    await reloadManifests();
    await loadAllReadableStates();
    return charId;
  }

  async function importCcfoliaCharacter(
    ccfoliaJson: string | Record<string, unknown>,
  ): Promise<string> {
    const converted = await convertCcfoliaCharacter(ccfoliaJson);
    const uid = currentUserId;
    const ownerMap: Record<string, number> = uid ? { [uid]: PERM_ALL } : {};

    const manifestBody = serializeManifest({
      meta: {
        scheme: SCHEME_CHARACTER,
        name: converted.name,
        auth: { default: PERM_READ, users: { ...ownerMap } },
      },
      states: [
        {
          binding: BINDING_CHARACTER_PROFILE,
          ptr: 1,
          auth: { default: PERM_READ_WRITE, users: { ...ownerMap } },
        },
        {
          binding: BINDING_CHARACTER_STATUS,
          ptr: 2,
          auth: {
            default: converted.hide_status ? PERM_NONE_VALUE : PERM_READ_WRITE,
            users: { ...ownerMap },
          },
        },
        {
          binding: BINDING_CHARACTER_SECRET,
          ptr: 3,
          auth: { default: PERM_NONE_VALUE, users: { ...ownerMap } },
        },
      ],
    });

    const { manifest_id } = await api.newManifest(roomId, manifestBody);
    const charId = formatManifestId(manifest_id);

    const profileFlat = await flattenToml(converted.profile_toml);
    const statusFlat = await flattenToml(converted.status_toml);
    await api.mutateState(roomId, formatAddress64(charId, 1), profileFlat);
    await api.mutateState(roomId, formatAddress64(charId, 2), statusFlat);

    if (activeScene?.tabletopStateAddr) {
      await api.mutateState(
        roomId,
        activeScene.tabletopStateAddr,
        buildPieceEntries(randomHex8(), charId),
      );
    }

    await reloadManifests();
    await loadAllReadableStates();
    return charId;
  }

  async function updateCharacterStatus(
    characterManifestId: string,
    updates: UpdateCharacterStatusInput,
  ): Promise<void> {
    const charId = formatManifestId(characterManifestId);
    const ch = characters.find((c) => c.manifestId === charId);
    const statusAddr = ch?.statusStateAddr ?? formatAddress64(charId, 2);

    const setMap: Record<string, unknown> = {};
    const deleteKeys: string[] = [];

    if (updates.initiative !== undefined) {
      if (updates.initiative === null) {
        deleteKeys.push('argenterie.status.initiative', 'argenterie.profile.initiative', 'initiative');
      } else {
        setMap['argenterie.status.initiative'] = updates.initiative;
      }
    }
    const existingEntries = stateCache[statusAddr]?.entries ?? {};
    const applyStatusEntry = (label: string, val: number, max?: number) => {
      setMap[`argenterie.status.${label}.value`] = val;
      if (`argenterie.status.${label}-current` in existingEntries) {
        setMap[`argenterie.status.${label}-current`] = val;
      }
      if (max !== undefined) {
        setMap[`argenterie.status.${label}.max`] = max;
        if (`argenterie.status.${label}-max` in existingEntries) {
          setMap[`argenterie.status.${label}-max`] = max;
        }
      }
    };
    if (updates.statuses) {
      if (Array.isArray(updates.statuses)) {
        for (const st of updates.statuses) {
          applyStatusEntry(st.label, st.value, st.max);
        }
      } else {
        for (const [label, st] of Object.entries(updates.statuses)) {
          const val = st.value ?? st.current;
          if (val !== undefined) {
            applyStatusEntry(label, val, st.max);
          }
        }
      }
    }
    if (updates.parameters) {
      for (const pr of updates.parameters) {
        setMap[`argenterie.parameter.${pr.label}`] = pr.value;
      }
    }

    await mutateState(statusAddr, setMap, deleteKeys);
  }

  async function deleteCharacter(characterManifestId: string): Promise<void> {
    const charId = formatManifestId(characterManifestId);
    const existing = manifests.find((m) => m.manifestId === charId);
    const ownerUsers: Record<string, number> = {};
    if (existing?.metaAuth?.users) {
      for (const [uid, bits] of Object.entries(existing.metaAuth.users)) {
        if ((bits & PERM_OWNERSHIP) !== 0) {
          const norm = uid.trim().toLowerCase();
          if (norm) ownerUsers[norm] = bits;
        }
      }
    }
    if (currentUserId) {
      const normSelf = currentUserId.trim().toLowerCase();
      if (normSelf) ownerUsers[normSelf] = PERM_ALL;
    }

    const tombstoneBody = serializeManifest({
      meta: {
        scheme: SCHEME_TOMBSTONE,
        auth: { default: PERM_READ, users: ownerUsers },
      },
      states: [],
      channels: [],
    });

    await api.setManifest(roomId, charId, tombstoneBody);

    for (const scene of scenes) {
      if (!scene.tabletopStateAddr) continue;
      const linkedPieces = scene.pieces.filter(
        (piece) => piece.linkedTo && formatManifestId(piece.linkedTo) === charId,
      );
      if (linkedPieces.length === 0) continue;

      const sceneManifest = manifests.find((m) => m.manifestId === scene.manifestId);
      const tabletopEntry = sceneManifest?.states.find(
        (s) => s.binding === BINDING_SCENE_TABLETOP,
      );
      const canWriteScene =
        canWriteRoom &&
        (!tabletopEntry ||
          (evalCAuth(tabletopEntry.auth, postmaskTable, currentUserId) & PERM_WRITE) !== 0);
      if (!canWriteScene) continue;

      const curEntries = stateCache[scene.tabletopStateAddr]?.entries ?? {};
      const deleteKeys = new Set<string>();
      for (const piece of linkedPieces) {
        const argPrefix = `argenterie.field.piece.${piece.id}`;
        const legacyPrefix = `pieces.${piece.id}`;
        for (const k of Object.keys(curEntries)) {
          if (k.startsWith(`${argPrefix}.`) || k.startsWith(`${legacyPrefix}.`)) {
            deleteKeys.add(k);
          }
        }
        for (const suffix of [
          'linked-to',
          'linkedTo',
          'linked_to',
          'locked',
          'size.x',
          'size.y',
          'pos.x',
          'pos.y',
          'pos.z',
        ]) {
          deleteKeys.add(`${argPrefix}.${suffix}`);
          deleteKeys.add(`${legacyPrefix}.${suffix}`);
        }
      }

      if (deleteKeys.size > 0) {
        try {
          await mutateState(scene.tabletopStateAddr, {}, [...deleteKeys]);
        } catch {
          // Best-effort cleanup if caller lacks write permission on that scene
        }
      }
    }

    await reloadManifests();
    await loadAllReadableStates();
  }

  async function updateRoomAuth(updates: UpdateRoomAuthInput): Promise<void> {
    const root = rootManifest;
    if (!root) throw new Error('Root manifest 0 is not loaded');
    const body = serializeManifest({
      roomAuth: updates.rAuth ?? root.roomAuth ?? { default: PERM_READ_WRITE, users: {} },
      postmask: updates.postmask ?? root.postmask ?? { default: POSTMASK_PASSTHROUGH, users: {} },
      states: root.states.map((s) => ({ binding: s.binding, ptr: s.ptr, auth: s.auth })),
      channels: root.channels.map((c) => ({ binding: c.binding, ptr: c.ptr, auth: c.auth })),
    });
    await api.setManifest(roomId, ROOT_MANIFEST_ID, body);
    await reloadManifests();
  }

  async function setUserRole(userId: string, preset: RoomRolePreset): Promise<void> {
    const root = rootManifest;
    if (!root) throw new Error('Root manifest 0 is not loaded');
    const uid = userId.toLowerCase();
    const { rAuth, postmask } = rolePresetValues(preset);
    const curRAuth: AuthMap = {
      default: root.roomAuth?.default ?? PERM_READ_WRITE,
      users: { ...(root.roomAuth?.users ?? {}), [uid]: rAuth },
    };
    const curPostmask: AuthMap = {
      default: root.postmask?.default ?? POSTMASK_PASSTHROUGH,
      users: { ...(root.postmask?.users ?? {}), [uid]: postmask },
    };
    await updateRoomAuth({ rAuth: curRAuth, postmask: curPostmask });
  }

  async function createTab(
    sceneManifestId: string | null,
    tabName: string,
    options: CreateTabOptions = {},
  ): Promise<string> {
    const isGlobal = sceneManifestId === null;
    const targetId = isGlobal ? ROOT_MANIFEST_ID : formatManifestId(sceneManifestId);
    const target = manifests.find((m) => m.manifestId === targetId);
    if (!target) throw new Error(`Manifest ${targetId} not found`);

    const nextPtr =
      target.channels.reduce((max, c) => (c.ptr > max ? c.ptr : max), 0) + 1;
    const uid = currentUserId;
    const bindingPrefix = isGlobal ? BINDING_LOBBY_LOG_PREFIX : BINDING_SCENE_LOG_PREFIX;
    const newChannel = {
      binding: `${bindingPrefix}${tabName}`,
      ptr: nextPtr,
      auth: {
        default: options.defaultAuth ?? PERM_READ_WRITE,
        users: uid ? { [uid]: PERM_ALL } : {},
      },
    };

    const body = serializeManifest({
      ...(targetId === ROOT_MANIFEST_ID
        ? {
            roomAuth: target.roomAuth,
            postmask: target.postmask,
          }
        : {
            meta: {
              scheme: target.scheme ?? SCHEME_SCENE,
              name: target.name,
              parents: target.parents,
              extra: target.extraMeta,
              auth: target.metaAuth ?? { default: PERM_READ_WRITE, users: {} },
            },
          }),
      states: target.states.map((s) => ({ binding: s.binding, ptr: s.ptr, auth: s.auth })),
      channels: [
        ...target.channels.map((c) => ({ binding: c.binding, ptr: c.ptr, auth: c.auth })),
        newChannel,
      ],
    });

    await api.setManifest(roomId, targetId, body);
    await reloadManifests();
    return formatAddress64(targetId, nextPtr);
  }

  async function addPanel(
    sceneManifestId: string,
    panel: Omit<FieldPanelItem, 'id'> & { id?: string },
  ): Promise<string> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);
    const id = panel.id ?? `panel_${Date.now().toString(36)}`;
    await mutateState(scene.tabletopStateAddr, {
      [`panels.${id}.mimetype`]: panel.mimetype,
      [`panels.${id}.tin`]: panel.tin,
      [`panels.${id}.locked`]: panel.locked,
      [`panels.${id}.size.x`]: panel.size.x,
      [`panels.${id}.size.y`]: panel.size.y,
      [`panels.${id}.pos.x`]: panel.pos.x,
      [`panels.${id}.pos.y`]: panel.pos.y,
      [`panels.${id}.pos.z`]: panel.pos.z,
    });
    return id;
  }

  function updatePanelOrPiece(
    sceneManifestId: string,
    kind: 'panel' | 'piece',
    itemId: string,
    patch: Partial<FieldPanelItem & FieldPieceItem>,
    immediate = false,
  ): void {
    const sceneId = formatManifestId(sceneManifestId);
    const scene = scenes.find((s) => s.manifestId === sceneId);
    if (!scene || !scene.tabletopStateAddr) return;

    const curEntries = stateCache[scene.tabletopStateAddr]?.entries ?? {};
    const argPrefix = `argenterie.field.${kind}.${itemId}`;
    const hasArgPrefix = Object.keys(curEntries).some((k) => k.startsWith(`${argPrefix}.`));
    const prefix = hasArgPrefix ? argPrefix : kind === 'panel' ? `panels.${itemId}` : `pieces.${itemId}`;
    const setMap: Record<string, unknown> = {};
    if (patch.mimetype !== undefined) setMap[`${prefix}.mimetype`] = patch.mimetype;
    if (patch.tin !== undefined) setMap[`${prefix}.tin`] = patch.tin;
    if (patch.linkedTo !== undefined) {
      setMap[hasArgPrefix ? `${prefix}.linked-to` : `${prefix}.linkedTo`] = patch.linkedTo;
    }
    if (patch.locked !== undefined) setMap[`${prefix}.locked`] = patch.locked;
    if (patch.size) {
      setMap[`${prefix}.size.x`] = patch.size.x;
      setMap[`${prefix}.size.y`] = patch.size.y;
    }
    if (patch.pos) {
      setMap[`${prefix}.pos.x`] = patch.pos.x;
      setMap[`${prefix}.pos.y`] = patch.pos.y;
      setMap[`${prefix}.pos.z`] = patch.pos.z;
    }

    // Optimistic local state update for smooth 60fps dragging
    const curState = stateCache[scene.tabletopStateAddr];
    if (curState) {
      const nextEntries = { ...curState.entries };
      for (const [k, v] of Object.entries(setMap)) {
        nextEntries[k] = typeof v === 'string' ? v : JSON.stringify(v);
      }
      stateCache = {
        ...stateCache,
        [scene.tabletopStateAddr]: {
          ...curState,
          entries: nextEntries,
        },
      };
    }

    const throttleKey = `${scene.tabletopStateAddr}:${prefix}`;
    let throttled = panelThrottleMap.get(throttleKey);
    if (!throttled) {
      throttled = createThrottle((sMap: Record<string, unknown>, dKeys: string[]) => {
        void mutateState(scene.tabletopStateAddr, sMap, dKeys);
      }, PANEL_MUTATE_THROTTLE_MS);
      panelThrottleMap.set(throttleKey, throttled);
    }

    throttled(setMap, []);
    if (immediate) {
      throttled.flush();
    }
  }

  async function placeCharacterPiece(
    sceneManifestId: string,
    characterManifestId: string,
    pos: Partial<Vec3> = {},
    size: Partial<Vec2> = {},
  ): Promise<string> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);
    const pieceId = randomHex8();
    await mutateState(
      scene.tabletopStateAddr,
      buildPieceEntries(pieceId, characterManifestId, {
        locked: false,
        size: { x: size.x ?? 256, y: size.y ?? 256 },
        pos: { x: pos.x ?? 120, y: pos.y ?? 120, z: pos.z ?? 1 },
      }),
    );
    return pieceId;
  }

  async function setBgi(sceneManifestId: string, bgi: BackgroundImage | null): Promise<void> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);

    if (bgi === null) {
      await mutateState(scene.tabletopStateAddr, {}, [
        'bgi.mimetype',
        'bgi.tin',
        'bgi.size.x',
        'bgi.size.y',
      ]);
      if (scene.manifestId === activeScene?.manifestId) {
        applyBgiMaterialYouIfNeeded(undefined);
      }
      return;
    }

    await mutateState(scene.tabletopStateAddr, {
      'bgi.mimetype': bgi.mimetype,
      'bgi.tin': bgi.tin,
      'bgi.size.x': bgi.size.x,
      'bgi.size.y': bgi.size.y,
    });
    if (scene.manifestId === activeScene?.manifestId) {
      applyBgiMaterialYouIfNeeded(bgi);
    }
  }

  async function setBgm(sceneManifestId: string, bgms: BgmTrack[]): Promise<void> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);

    const existingEntries = stateCache[scene.tabletopStateAddr]?.entries ?? {};
    const deleteKeys = Object.keys(existingEntries).filter((k) => k.startsWith('bgms.'));
    const setMap: Record<string, unknown> = {};
    for (const track of bgms) {
      setMap[`bgms.${track.id}.mimetype`] = track.mimetype;
      setMap[`bgms.${track.id}.tin`] = track.tin;
      if (track.name) setMap[`bgms.${track.id}.name`] = track.name;
    }
    const filteredDeletes = deleteKeys.filter((k) => !(k in setMap));
    await mutateState(scene.tabletopStateAddr, setMap, filteredDeletes);
  }

  async function setRoomJargon(
    presets: OfficialJargonId[],
    customTins: string[] = [],
  ): Promise<void> {
    if (!lobbyRoomDataAddr) throw new Error('Lobby roomdata state is not declared');
    await mutateState(lobbyRoomDataAddr, {
      'jargon.presets': JSON.stringify(presets),
      'jargon.custom_tins': JSON.stringify(customTins),
    });
  }

  async function exportLog(
    options: ExportLogOptions = {},
  ): Promise<{ filename: string; mimeType: string; content: string }> {
    const scope = options.scope ?? 'scene';
    const format = options.format ?? 'html';
    const targetSceneId = options.sceneManifestId
      ? formatManifestId(options.sceneManifestId)
      : activeScene?.manifestId ?? ROOT_MANIFEST_ID;

    const toSceneExport = async (scene: SceneView): Promise<SceneExportInput> => {
      const sceneCharSet = new Set(getScenePieceCharacterIds(scene));
      const tabs = [...scene.localTabs, ...(scene.isLobby ? [] : globalTabs)].filter((t) => t.canRead);
      const tabExports = [];
      for (const tab of tabs) {
        const msgs = await catchupChannel(tab.addrHex);
        tabExports.push({
          name: tab.name,
          messages: msgs
            .filter((m) => !m.deleted)
            .map((m) => {
              const matchedChar =
                characters.find((c) => sceneCharSet.has(c.manifestId) && c.name === m.speaker) ??
                characters.find((c) => c.name === m.speaker);
              const iconUrl = matchedChar ? resolveCharacterIconUrl(matchedChar, api) || null : null;
              return {
                head: m.head,
                timestamp: m.timestamp,
                user_id: m.userId || '00000000000000000000000000000000',
                speaker: m.speaker,
                ...(iconUrl ? { icon_url: iconUrl } : {}),
                content_ast: [{ type: 'Text', text: m.content } as GenerastNode],
              };
            }),
        });
      }
      const firstTs = tabExports
        .flatMap((t) => t.messages)
        .reduce((min, m) => (m.timestamp < min ? m.timestamp : min), Number.MAX_SAFE_INTEGER);
      return {
        manifest_id: scene.manifestId,
        name: scene.name,
        parents: scene.parents,
        first_message_timestamp: firstTs === Number.MAX_SAFE_INTEGER ? 0 : firstTs,
        tabs: tabExports,
      };
    };

    const charExports: CharacterExportInput[] = characters.map((c) => ({
      manifest_id: c.manifestId,
      name: c.name,
      icon_url: resolveCharacterIconUrl(c, api) || null,
    }));

    if (scope === 'room') {
      const sceneInputs = await Promise.all(scenes.map(toSceneExport));
      if (format === 'toml') {
        const tomlOut = stringifyToml({
          room: {
            room_id: roomId,
            name: roomName,
            scenes: sceneInputs,
          },
        });
        return {
          filename: `${roomName}-room.toml`,
          mimeType: 'application/toml',
          content: tomlOut,
        };
      }
      const html = await exportRoomHtml({
        room_id: roomId,
        name: roomName,
        scenes: sceneInputs,
        characters: charExports,
      });
      return {
        filename: `${roomName}-room.html`,
        mimeType: 'text/html',
        content: html,
      };
    }

    const scene = scenes.find((s) => s.manifestId === targetSceneId) ?? activeScene;
    if (!scene) throw new Error(`Scene ${targetSceneId} not found`);
    const sceneInput = await toSceneExport(scene);
    const exportBaseName = scene.name || (scene.isLobby ? roomName : scene.manifestId);
    if (format === 'toml') {
      return {
        filename: `${exportBaseName}.toml`,
        mimeType: 'application/toml',
        content: stringifyToml({ scene: sceneInput }),
      };
    }
    const html = await exportSceneHtml(sceneInput, charExports);
    return {
      filename: `${exportBaseName}.html`,
      mimeType: 'text/html',
      content: html,
    };
  }

  return {
    get roomId() {
      return roomId;
    },
    get loading() {
      return loading;
    },
    get error() {
      return error;
    },
    get currentUser() {
      return currentUser;
    },
    get currentUserId() {
      return currentUserId;
    },
    get manifests() {
      return manifests;
    },
    get rootManifest() {
      return rootManifest;
    },
    get roomData() {
      return roomData;
    },
    get roomName() {
      return roomName;
    },
    get activeJargonPresets() {
      return activeJargonPresets;
    },
    get activeJargonCustomTins() {
      return activeJargonCustomTins;
    },
    get scenes() {
      return scenes;
    },
    get lobbyScene() {
      return lobbyScene;
    },
    get activeSceneId() {
      return activeSceneId;
    },
    get activeScene() {
      return activeScene;
    },
    get characters() {
      return characters;
    },
    get globalTabs() {
      return globalTabs;
    },
    get activeTabAddr() {
      return activeTabAddr;
    },
    get activeTabMessages() {
      return activeTabMessages;
    },
    get messagesByChannel() {
      return messagesByChannel;
    },
    get userProfiles() {
      return userProfiles;
    },
    get roomMemberUserIds() {
      return roomMemberUserIds;
    },
    get activeBgms() {
      return activeBgms;
    },
    get activeBgi() {
      return activeBgi;
    },
    get canReadRoom() {
      return canReadRoom;
    },
    get canWriteRoom() {
      return canWriteRoom;
    },
    get isRoomOwner() {
      return isRoomOwner;
    },
    get effectiveRole() {
      return effectiveRole;
    },
    initialize,
    dispose,
    setActiveScene,
    setActiveTab,
    catchupChannel,
    refreshState,
    sendMessage,
    editMessage,
    deleteMessage,
    mutateState,
    createScene,
    splitScenes,
    createCharacter,
    importCcfoliaCharacter,
    updateCharacterStatus,
    deleteCharacter,
    updateRoomAuth,
    setUserRole,
    createTab,
    addPanel,
    updatePanelOrPiece,
    placeCharacterPiece,
    setBgi,
    setBgm,
    setRoomJargon,
    exportLog,
  };
}

const PERM_NONE_VALUE = 0b000;

export type RoomStore = ReturnType<typeof createRoomStore>;
