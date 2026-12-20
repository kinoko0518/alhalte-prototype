import {
  buildTabletopReplaceDiffSync,
  decodeTomlLeafSync,
  encodeTomlLeafSync,
  parseCharacterProfileSync,
  parseCharacterStatusSync,
  parseTabletopSync,
} from './orfevre';
import {
  BINDING_SCENE_TABLETOP,
  ROOT_MANIFEST_ID,
  SCHEME_SCENE,
  formatManifestId,
} from './roomAuth';
import type {
  BackdropImage,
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
// Canonical TOML State Leaf Parsers & Encoders (delegated to `carte::schema`)
// ============================================================================

/** Encodes a JS value into a canonical TOML leaf value literal string. */
export function encodeStateLeaf(val: unknown): string {
  return encodeTomlLeafSync(val);
}

/** Strictly parses a canonical `banquette` TOML state leaf literal into a JS value. */
export function parseStateLeaf(raw: string | undefined): unknown {
  if (raw === undefined || raw.trim() === '') return undefined;
  try {
    return decodeTomlLeafSync(raw);
  } catch {
    return undefined;
  }
}

/** Decodes a map of canonical TOML leaf strings into JS values ready for `api.mutateState`. */
export function decodeEntriesForMutate(
  entries: Record<string, string>,
): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const [k, raw] of Object.entries(entries)) {
    const decoded = parseStateLeaf(raw);
    if (decoded !== undefined) {
      out[k] = decoded;
    }
  }
  return out;
}

/** Unquotes a single TOML dotted-key segment if wrapped in double quotes. */
export function unquoteTomlSegment(seg: string): string {
  const s = seg.trim();
  if (s.startsWith('"') && s.endsWith('"')) {
    const decoded = parseStateLeaf(s);
    if (typeof decoded === 'string') return decoded;
    return s.slice(1, -1);
  }
  return s;
}

/** Reads `key` in `entries` as a string. */
export function asString(entries: Record<string, string>, key: string): string | undefined {
  if (!(key in entries)) return undefined;
  const v = parseStateLeaf(entries[key]);
  return typeof v === 'string' ? v : undefined;
}

/** Reads `key` in `entries` as a finite number. */
export function asNumber(entries: Record<string, string>, key: string): number | undefined {
  if (!(key in entries)) return undefined;
  const v = parseStateLeaf(entries[key]);
  return typeof v === 'number' && Number.isFinite(v) ? v : undefined;
}

/** Reads `key` in `entries` as a boolean. */
export function asBool(entries: Record<string, string>, key: string): boolean | undefined {
  if (!(key in entries)) return undefined;
  const v = parseStateLeaf(entries[key]);
  return typeof v === 'boolean' ? v : undefined;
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

// ============================================================================
// Tabletop State Parsers & Builders (Canonical v2 Keys via `carte::schema`)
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

/** Parses `argenterie.scene.tabletop` KV entries via `carte::parse_tabletop`. */
export function parseTabletopItems(entries: Record<string, string>): {
  panels: FieldPanelItem[];
  pieces: FieldPieceItem[];
  bgms: BgmTrack[];
  bgi?: BackgroundImage;
  bg?: BackdropImage;
} {
  const parsed = parseTabletopSync(entries);
  return {
    panels: parsed.panels,
    pieces: parsed.pieces,
    bgms: parsed.bgms,
    ...(parsed.bgi ? { bgi: parsed.bgi } : {}),
    ...(parsed.bg ? { bg: parsed.bg } : {}),
  };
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
  return buildTabletopReplaceDiffSync(currentEntries, sourceEntries);
}

// ============================================================================
// Character Profile & Status Parsers (Canonical v2 Keys via `carte::schema`)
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

/** Parsed canonical `argenterie.character.status` state fields. */
export interface ParsedCharacterStatus {
  initiative: number | null;
  statuses: CharacterStatusEntry[];
  parameters: CharacterParameterEntry[];
}

/** Parses canonical flat `argenterie.character.profile` KV entries via `carte::parse_character_profile`. */
export function parseCharacterProfile(
  entries: Record<string, string>,
  fallbackName: string,
): ParsedCharacterProfile {
  return parseCharacterProfileSync(entries, fallbackName);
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
  if (profile.chatPalette) entries.chatPalette = [...profile.chatPalette];
  if (profile.faces) {
    entries.faces = profile.faces.map((f) => ({
      label: f.label,
      ...(f.icon ? { icon: f.icon } : {}),
      ...(f.picture ? { picture: f.picture } : {}),
    }));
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
          deleteKeys.push(
            `argenterie.status.${prev.label}.value`,
            `argenterie.status.${prev.label}.max`,
          );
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

/** Parses canonical `argenterie.character.status` KV entries via `carte::parse_character_status`. */
export function parseCharacterStatus(entries: Record<string, string>): ParsedCharacterStatus {
  return parseCharacterStatusSync(entries);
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
    const parsedTt = parseTabletopSync(ttEntries);

    list.push({
      manifestId: m.manifestId,
      name: parsedTt.name,
      isLobby,
      tabletopStateAddr: tabletopAddr,
      parents: m.parents,
      userIds: parsedTt.userIds,
      localTabs: buildLocalTabs(m),
      panels: parsedTt.panels,
      pieces: parsedTt.pieces,
      bgms: parsedTt.bgms,
      ...(parsedTt.bgi ? { bgi: parsedTt.bgi } : {}),
      ...(parsedTt.bg ? { bg: parsedTt.bg } : {}),
    });
  }
  return list;
}
