import { parse as parseToml } from 'smol-toml';
import {
  BINDING_SCENE_TABLETOP,
  ROOT_MANIFEST_ID,
  SCHEME_SCENE,
  formatManifestId,
} from './roomAuth';
import type {
  BackgroundImage,
  BgmTrack,
  CharacterEmotionEntry,
  CharacterParameterEntry,
  CharacterStatusEntry,
  CharacterView,
  FieldPanelItem,
  FieldPieceItem,
  LogTabRef,
  ParsedManifest,
  SceneView,
  Vec2,
  Vec3,
} from './types';

export const PANEL_MUTATE_THROTTLE_MS = 200;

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
// Primitive & State Leaf Parsers
// ============================================================================

/** Parses a `banquette` state leaf value (JSON/TOML scalar or array) into a JS value. */
export function parseStateLeaf(raw: string | undefined): unknown {
  if (raw === undefined) return undefined;
  const trimmed = raw.trim();
  if (trimmed === 'true') return true;
  if (trimmed === 'false') return false;
  if (/^-?\d+(\.\d+)?$/.test(trimmed)) {
    const n = Number(trimmed);
    if (Number.isFinite(n)) return n;
  }
  if (trimmed.startsWith('[') || trimmed.startsWith('{')) {
    try {
      return JSON.parse(trimmed) as unknown;
    } catch {
      // Fall through to TOML inline value parsing
    }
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

/** Reads `key` in `entries` as a string. */
export function asString(entries: Record<string, string>, key: string): string | undefined {
  if (!(key in entries)) return undefined;
  const v = parseStateLeaf(entries[key]);
  if (typeof v === 'string') return v;
  return v !== undefined && v !== null ? String(v) : undefined;
}

/** Reads `key` in `entries` as a finite number. */
export function asNumber(entries: Record<string, string>, key: string): number | undefined {
  if (!(key in entries)) return undefined;
  const v = parseStateLeaf(entries[key]);
  if (typeof v === 'number' && Number.isFinite(v)) return v;
  if (typeof v === 'string' && v.trim() !== '') {
    const n = Number(v);
    if (Number.isFinite(n)) return n;
  }
  return undefined;
}

/** Reads `key` in `entries` as a boolean. */
export function asBool(entries: Record<string, string>, key: string): boolean | undefined {
  if (!(key in entries)) return undefined;
  const v = parseStateLeaf(entries[key]);
  if (typeof v === 'boolean') return v;
  if (v === 'true') return true;
  if (v === 'false') return false;
  return undefined;
}

/** Unquotes a single TOML dotted-key segment if wrapped in double quotes. */
export function unquoteTomlSegment(seg: string): string {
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

/** Generates a lowercase hex identifier of `byteLength * 2` characters. */
export function randomHex(byteLength: number): string {
  const bytes = new Uint8Array(byteLength);
  if (typeof crypto !== 'undefined' && crypto.getRandomValues) {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  return [...bytes].map((b) => b.toString(16).padStart(2, '0')).join('');
}

/** Generates an 8-character lowercase hex identifier. */
export function randomHex8(): string {
  return randomHex(4);
}

/** Generates a 32-character lowercase hex random salt/pepper. */
export function randomHex32(): string {
  return randomHex(16);
}

/** Decodes a Base64 string into a `Uint8Array`. */
export function decodeBase64Bytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) {
    bytes[i] = bin.charCodeAt(i);
  }
  return bytes;
}

// ============================================================================
// Tabletop State Parsers & Builders (Canonical v2 Keys Only)
// ============================================================================

const PANEL_FIELD_SUFFIXES = [
  'mimetype',
  'tin',
  'locked',
  'size.x',
  'size.y',
  'pos.x',
  'pos.y',
  'pos.z',
] as const;

const PIECE_FIELD_SUFFIXES = [
  'linkedTo',
  'locked',
  'size.x',
  'size.y',
  'pos.x',
  'pos.y',
  'pos.z',
] as const;

/** Parses `argenterie.scene.tabletop` KV entries into panels, pieces, BGMs, and BGI. */
export function parseTabletopItems(entries: Record<string, string>): {
  panels: FieldPanelItem[];
  pieces: FieldPieceItem[];
  bgms: BgmTrack[];
  bgi?: BackgroundImage;
} {
  const panelIds = new Set<string>();
  const pieceIds = new Set<string>();
  const bgmIds = new Set<string>();

  for (const key of Object.keys(entries)) {
    const pm = /^panels\.("[^"]+"|[^.]+)\./.exec(key);
    if (pm) panelIds.add(unquoteTomlSegment(pm[1]));
    const pcm = /^pieces\.("[^"]+"|[^.]+)\./.exec(key);
    if (pcm) pieceIds.add(unquoteTomlSegment(pcm[1]));
    const bm = /^bgms\.("[^"]+"|[^.]+)\./.exec(key);
    if (bm) bgmIds.add(unquoteTomlSegment(bm[1]));
  }

  const panels: FieldPanelItem[] = [...panelIds].sort().map((id) => ({
    id,
    mimetype: asString(entries, `panels.${id}.mimetype`) ?? 'image/png',
    tin: asString(entries, `panels.${id}.tin`) ?? '',
    locked: asBool(entries, `panels.${id}.locked`) ?? false,
    size: {
      x: asNumber(entries, `panels.${id}.size.x`) ?? 256,
      y: asNumber(entries, `panels.${id}.size.y`) ?? 256,
    },
    pos: {
      x: asNumber(entries, `panels.${id}.pos.x`) ?? 0,
      y: asNumber(entries, `panels.${id}.pos.y`) ?? 0,
      z: asNumber(entries, `panels.${id}.pos.z`) ?? 0,
    },
  }));

  const pieces: FieldPieceItem[] = [...pieceIds].sort().map((id) => ({
    id,
    linkedTo: asString(entries, `pieces.${id}.linkedTo`) ?? '',
    locked: asBool(entries, `pieces.${id}.locked`) ?? false,
    size: {
      x: asNumber(entries, `pieces.${id}.size.x`) ?? 128,
      y: asNumber(entries, `pieces.${id}.size.y`) ?? 128,
    },
    pos: {
      x: asNumber(entries, `pieces.${id}.pos.x`) ?? 0,
      y: asNumber(entries, `pieces.${id}.pos.y`) ?? 0,
      z: asNumber(entries, `pieces.${id}.pos.z`) ?? 10,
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

/** Builds canonical `panels.<id>.*` KV entries for `state/mutate`. */
export function buildPanelEntries(
  panelId: string,
  panel: Omit<FieldPanelItem, 'id'>,
): Record<string, unknown> {
  const prefix = `panels.${panelId}`;
  return {
    [`${prefix}.mimetype`]: panel.mimetype,
    [`${prefix}.tin`]: panel.tin,
    [`${prefix}.locked`]: panel.locked,
    [`${prefix}.size.x`]: panel.size.x,
    [`${prefix}.size.y`]: panel.size.y,
    [`${prefix}.pos.x`]: panel.pos.x,
    [`${prefix}.pos.y`]: panel.pos.y,
    [`${prefix}.pos.z`]: panel.pos.z,
  };
}

/** Builds canonical `pieces.<id>.*` KV entries for `state/mutate`. */
export function buildPieceEntries(
  pieceId: string,
  linkedTo: string,
  opts: { locked?: boolean; size?: Vec2; pos?: Vec3 } = {},
): Record<string, unknown> {
  const prefix = `pieces.${pieceId}`;
  return {
    [`${prefix}.linkedTo`]: linkedTo ? formatManifestId(linkedTo) : '',
    [`${prefix}.locked`]: opts.locked ?? false,
    [`${prefix}.size.x`]: opts.size?.x ?? 128,
    [`${prefix}.size.y`]: opts.size?.y ?? 128,
    [`${prefix}.pos.x`]: opts.pos?.x ?? 120,
    [`${prefix}.pos.y`]: opts.pos?.y ?? 120,
    [`${prefix}.pos.z`]: opts.pos?.z ?? 1,
  };
}

/** Returns canonical `panels.<id>.*` keys to delete when removing a panel. */
export function panelDeleteKeys(panelId: string): string[] {
  return PANEL_FIELD_SUFFIXES.map((s) => `panels.${panelId}.${s}`);
}

/** Returns canonical `pieces.<id>.*` keys to delete when removing a piece. */
export function pieceDeleteKeys(pieceId: string): string[] {
  return PIECE_FIELD_SUFFIXES.map((s) => `pieces.${pieceId}.${s}`);
}

/**
 * Returns `true` when `key` belongs to transferable tabletop board data
 * (panels, pieces, BGMs, BGI, etc.) rather than per-scene metadata (`name`, `argenterie.meta.*`).
 */
export function isTabletopDataKey(key: string): boolean {
  return key !== 'name' && !key.startsWith('argenterie.meta.');
}

/** Extracts only transferable tabletop data entries from a tabletop state KV map. */
export function extractTabletopDataEntries(
  entries: Record<string, string>,
): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(entries)) {
    if (isTabletopDataKey(k)) {
      out[k] = v;
    }
  }
  return out;
}

/**
 * Computes the minimal `{ set, deleteKeys }` mutation needed to replace all
 * transferable tabletop keys in `currentEntries` with those from `sourceEntries`,
 * while leaving per-scene metadata (`name`, `argenterie.meta.*`) intact.
 */
export function buildTabletopReplaceDiff(
  currentEntries: Record<string, string>,
  sourceEntries: Record<string, string>,
): { set: Record<string, string>; deleteKeys: string[] } {
  const nextData = extractTabletopDataEntries(sourceEntries);
  const set: Record<string, string> = {};
  for (const [k, v] of Object.entries(nextData)) {
    if (currentEntries[k] !== v) {
      set[k] = v;
    }
  }
  const deleteKeys: string[] = [];
  for (const k of Object.keys(currentEntries)) {
    if (isTabletopDataKey(k) && !(k in nextData)) {
      deleteKeys.push(k);
    }
  }
  return { set, deleteKeys };
}

// ============================================================================
// Character Profile & Status Parsers (Canonical v2 Keys Only)
// ============================================================================

/** Parsed canonical `argenterie.character.profile` state fields. */
export interface ParsedCharacterProfile {
  name: string;
  picture?: string;
  icon?: string;
  memo: string;
  refUrl: string;
  chatPalette: string[];
  emotions: CharacterEmotionEntry[];
}

/** Normalized character profile extracted from `orfevre`'s CCFOLIA TOML converter. */
export interface ParsedCcfoliaProfile {
  name: string;
  icon: string;
  memo: string;
  externalUrl: string;
  chatPalette: string[];
  faces: Array<{ label: string; icon?: string; picture?: string }>;
}

/** Parsed canonical `argenterie.character.status` state fields. */
export interface ParsedCharacterStatus {
  initiative: number | null;
  statuses: CharacterStatusEntry[];
  parameters: CharacterParameterEntry[];
}

/** Parses canonical flat `argenterie.character.profile` KV entries. */
export function parseCharacterProfile(
  entries: Record<string, string>,
  fallbackName: string,
): ParsedCharacterProfile {
  const name = asString(entries, 'name') ?? fallbackName;
  const picture = asString(entries, 'picture');
  const icon = asString(entries, 'icon');
  const memo = asString(entries, 'memo') ?? '';
  const refUrl = asString(entries, 'externalUrl') ?? '';

  const paletteRaw = parseStateLeaf(entries.chatPalette);
  let chatPalette: string[] = [];
  if (Array.isArray(paletteRaw)) {
    chatPalette = paletteRaw.map(String).filter((l) => l.length > 0);
  } else if (typeof paletteRaw === 'string' && paletteRaw.length > 0) {
    chatPalette = paletteRaw.split(/\r?\n/).filter((l) => l.length > 0);
  }

  const facesRaw = parseStateLeaf(entries.faces);
  const emotions: CharacterEmotionEntry[] = Array.isArray(facesRaw)
    ? facesRaw
        .filter((f): f is Record<string, unknown> => Boolean(f && typeof f === 'object'))
        .map((f) => {
          const iconVal =
            typeof f.icon === 'string' && f.icon
              ? f.icon
              : typeof f.picture === 'string' && f.picture
                ? f.picture
                : undefined;
          return {
            label: String(f.label ?? ''),
            ...(iconVal ? { icon: iconVal } : {}),
          };
        })
        .filter((e) => e.label.length > 0)
    : [];

  return { name, picture, icon, memo, refUrl, chatPalette, emotions };
}

/**
 * Normalizes `orfevre::convert_ccfolia_character()` TOML output
 * (`[argenterie.character]`, `[argenterie.profile]`, `[argenterie.chat-palette]`)
 * into canonical flat profile fields once at import time.
 */
export function parseCcfoliaProfileToml(
  profileToml: string,
  fallbackName: string,
): ParsedCcfoliaProfile {
  let doc: Record<string, unknown> = {};
  try {
    doc = parseToml(profileToml) as Record<string, unknown>;
  } catch {
    doc = {};
  }

  const argRoot =
    doc.argenterie && typeof doc.argenterie === 'object'
      ? (doc.argenterie as Record<string, unknown>)
      : {};
  const charTbl =
    argRoot.character && typeof argRoot.character === 'object'
      ? (argRoot.character as Record<string, unknown>)
      : {};
  const profTbl =
    argRoot.profile && typeof argRoot.profile === 'object'
      ? (argRoot.profile as Record<string, unknown>)
      : {};
  const paletteTbl =
    argRoot['chat-palette'] && typeof argRoot['chat-palette'] === 'object'
      ? (argRoot['chat-palette'] as Record<string, unknown>)
      : {};

  const name =
    typeof charTbl.name === 'string' && charTbl.name.trim() ? charTbl.name : fallbackName;
  const icon =
    typeof charTbl.icon_url === 'string' && charTbl.icon_url
      ? charTbl.icon_url
      : typeof profTbl.icon_url === 'string'
        ? profTbl.icon_url
        : '';
  const memo = typeof profTbl.memo === 'string' ? profTbl.memo : '';
  const externalUrl =
    typeof profTbl.external_url === 'string' && profTbl.external_url
      ? profTbl.external_url
      : typeof charTbl.external_url === 'string'
        ? charTbl.external_url
        : '';

  let chatPalette: string[] = [];
  if (Array.isArray(paletteTbl.lines)) {
    chatPalette = paletteTbl.lines.map(String).filter((l) => l.length > 0);
  } else if (typeof paletteTbl.commands === 'string' && paletteTbl.commands.length > 0) {
    chatPalette = paletteTbl.commands.split(/\r?\n/).filter((l) => l.length > 0);
  }

  const faces: Array<{ label: string; icon?: string; picture?: string }> = Array.isArray(
    profTbl.faces,
  )
    ? profTbl.faces
        .filter((f): f is Record<string, unknown> => Boolean(f && typeof f === 'object'))
        .map((f) => {
          const iconVal =
            typeof f.icon === 'string' && f.icon
              ? f.icon
              : typeof f.icon_url === 'string' && f.icon_url
                ? f.icon_url
                : undefined;
          const pictureVal =
            typeof f.picture === 'string' && f.picture ? f.picture : undefined;
          return {
            label: String(f.label ?? ''),
            ...(iconVal ? { icon: iconVal } : {}),
            ...(pictureVal ? { picture: pictureVal } : {}),
          };
        })
        .filter((f) => f.label.length > 0)
    : [];

  return { name, icon, memo, externalUrl, chatPalette, faces };
}

/** Builds canonical flat `argenterie.character.profile` KV entries for `state/mutate`. */
export function toCanonicalProfileEntries(profile: {
  name: string;
  picture?: string;
  icon?: string;
  memo?: string;
  externalUrl?: string;
  chatPalette?: string[];
  faces?: Array<{ label: string; icon?: string; picture?: string }>;
}): Record<string, unknown> {
  const entries: Record<string, unknown> = {
    name: profile.name,
    memo: profile.memo ?? '',
    externalUrl: profile.externalUrl ?? '',
  };
  if (profile.picture) entries.picture = profile.picture;
  if (profile.icon) entries.icon = profile.icon;
  if (profile.chatPalette) entries.chatPalette = JSON.stringify(profile.chatPalette);
  if (profile.faces) {
    entries.faces = JSON.stringify(
      profile.faces.map((f) => ({
        label: f.label,
        ...(f.icon ? { icon: f.icon } : {}),
        ...(f.picture ? { picture: f.picture } : {}),
      })),
    );
  }
  return entries;
}

/** Builds `{ set, deleteKeys }` for `argenterie.character.status` updates or full replacements. */
export function buildCharacterStatusMutation(
  updates: {
    initiative?: number | null;
    statuses?: CharacterStatusEntry[];
    parameters?: CharacterParameterEntry[];
  },
  previous?: { statuses: CharacterStatusEntry[]; parameters: CharacterParameterEntry[] },
): { set: Record<string, unknown>; deleteKeys: string[] } {
  const set: Record<string, unknown> = {};
  const deleteKeys: string[] = [];

  if (updates.initiative !== undefined) {
    if (updates.initiative === null) {
      deleteKeys.push('argenterie.status.initiative');
    } else {
      set['argenterie.status.initiative'] = updates.initiative;
    }
  }

  if (updates.statuses) {
    if (previous) {
      const nextLabels = new Set(updates.statuses.map((s) => s.label));
      for (const prev of previous.statuses) {
        if (!nextLabels.has(prev.label)) {
          deleteKeys.push(`argenterie.status.${prev.label}.value`, `argenterie.status.${prev.label}.max`);
        }
      }
    }
    for (const st of updates.statuses) {
      set[`argenterie.status.${st.label}.value`] = st.value;
      if (st.max !== undefined) {
        set[`argenterie.status.${st.label}.max`] = st.max;
      } else if (previous) {
        deleteKeys.push(`argenterie.status.${st.label}.max`);
      }
    }
  }

  if (updates.parameters) {
    if (previous) {
      const nextLabels = new Set(updates.parameters.map((p) => p.label));
      for (const prev of previous.parameters) {
        if (!nextLabels.has(prev.label)) {
          deleteKeys.push(`argenterie.parameter.${prev.label}`);
        }
      }
    }
    for (const pr of updates.parameters) {
      set[`argenterie.parameter.${pr.label}`] = pr.value;
    }
  }

  return { set, deleteKeys };
}

/** Parses canonical `argenterie.character.status` KV entries. */
export function parseCharacterStatus(entries: Record<string, string>): ParsedCharacterStatus {
  const initVal = asNumber(entries, 'argenterie.status.initiative');
  const initiative = initVal !== undefined ? initVal : null;

  const statuses: CharacterStatusEntry[] = [];
  const parameters: CharacterParameterEntry[] = [];
  const statusMap = new Map<string, { value?: number; max?: number }>();

  for (const [k, rawVal] of Object.entries(entries)) {
    if (k === 'argenterie.status.initiative') continue;

    if (k.startsWith('argenterie.status.')) {
      const rest = k.slice('argenterie.status.'.length);
      const dotMatch = /^(.+)\.(value|max)$/.exec(rest);
      if (dotMatch) {
        const label = unquoteTomlSegment(dotMatch[1]);
        const field = dotMatch[2] as 'value' | 'max';
        const parsedVal = parseStateLeaf(rawVal);
        const num =
          typeof parsedVal === 'number'
            ? parsedVal
            : typeof parsedVal === 'string' && /^-?\d+(\.\d+)?$/.test(parsedVal.trim())
              ? Number(parsedVal.trim())
              : Number.NaN;
        if (label && Number.isFinite(num)) {
          const cur = statusMap.get(label) ?? {};
          cur[field] = num;
          statusMap.set(label, cur);
        }
      }
      continue;
    }

    if (k.startsWith('argenterie.parameter.')) {
      const label = unquoteTomlSegment(k.slice('argenterie.parameter.'.length));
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

  return { initiative, statuses, parameters };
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

// ============================================================================
// Scene DAG Parsers
// ============================================================================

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

/** Returns deduplicated normalized character manifest IDs for pieces placed on `scene`. */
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

/** Builds resolved {@link SceneView} objects from parsed manifests and tabletop state entries. */
export function parseSceneDag(
  manifests: ParsedManifest[],
  getTabletopEntries: (addrHex: string) => Record<string, string>,
  buildLocalTabs: (manifest: ParsedManifest) => LogTabRef[],
): SceneView[] {
  const list: SceneView[] = [];
  for (const m of manifests) {
    const isLobby = m.manifestId === ROOT_MANIFEST_ID;
    if (!isLobby && m.scheme !== SCHEME_SCENE) continue;
    const tabletopEntry = m.states.find((s) => s.binding === BINDING_SCENE_TABLETOP);
    const tabletopAddr = tabletopEntry?.addrHex ?? '';
    const ttEntries = tabletopAddr ? getTabletopEntries(tabletopAddr) : {};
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

    const sceneName = asString(ttEntries, 'name') ?? '';

    list.push({
      manifestId: m.manifestId,
      name: sceneName,
      isLobby,
      tabletopStateAddr: tabletopAddr,
      parents: m.parents,
      userIds: [...userIdSet],
      localTabs: buildLocalTabs(m),
      panels: parsedTt.panels,
      pieces: parsedTt.pieces,
      bgms: parsedTt.bgms,
      bgi: parsedTt.bgi,
    });
  }
  return list;
}
