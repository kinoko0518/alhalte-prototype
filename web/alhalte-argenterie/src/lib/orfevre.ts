import { parse as parseToml, stringify as stringifyToml } from 'smol-toml';
import type { GenerastNode } from './types';

/** Scene metadata input for `buildMetroGraph`. */
export interface SceneMetroInput {
  manifest_id: string;
  name: string;
  parents: string[];
  first_message_timestamp: number;
}

/** Positioned node in a computed `MetroGraph`. */
export interface MetroNode extends SceneMetroInput {
  row: number;
  lane: number;
}

/** Directed edge connecting a parent scene to a child scene. */
export interface MetroEdge {
  from: string;
  to: string;
  from_lane: number;
  to_lane: number;
}

/** Git-log style DAG computed by `orfevre::hotesse`. */
export interface MetroGraph {
  lane_count: number;
  nodes: MetroNode[];
  edges: MetroEdge[];
}

/** Output of `convertCcfoliaCharacter`. */
export interface CcfoliaCharacterOutput {
  name: string;
  hide_status: boolean;
  profile_toml: string;
  status_toml: string;
}

/** Single message input for scene/room HTML export. */
export interface ExportMessageInput {
  head: string;
  timestamp: number;
  user_id: string;
  speaker: string;
  icon_url?: string | null;
  content_ast: GenerastNode[];
  raw_toml?: string;
}

/** Log tab input for scene/room HTML export. */
export interface LogTabExportInput {
  name: string;
  messages: ExportMessageInput[];
}

/** Scene export input matching `orfevre::emporter::SceneExportInput`. */
export interface SceneExportInput {
  manifest_id: string;
  name: string;
  parents?: string[];
  first_message_timestamp: number;
  manifest_toml?: string;
  tabletop_toml?: string;
  tabs?: LogTabExportInput[];
}

/** Character export input matching `orfevre::emporter::CharacterExport`. */
export interface CharacterExportInput {
  manifest_id: string;
  name: string;
  icon_url?: string | null;
  profile_toml?: string;
  status_toml?: string;
}

/** Room export input matching `orfevre::emporter::RoomExportInput`. */
export interface RoomExportInput {
  room_id: string;
  name: string;
  roomdata_toml?: string;
  scenes?: SceneExportInput[];
  characters?: CharacterExportInput[];
}

/** Raw message input for `reconcileChannelMessages`. */
export interface RawChannelMessageInput {
  head: string;
  timestamp: number;
  entropy: string;
  user_id: string;
  payload: number[];
}

/** Lock snapshot entry input for `reconcileChannelMessages`. */
export interface LockSnapshotEntryInput {
  address: string;
  snap: number;
  entries: Record<string, string>;
}

/** Resolved message output from `reconcileChannelMessages`. */
export interface ReconcileResolvedMessage {
  head: string;
  timestamp: number;
  entropy: string;
  user_id: string;
  locks: Record<string, Record<string, string>>;
  combined_toml: string;
}

/** Output from `reconcileChannelMessages`. */
export interface ReconcileChannelOutput {
  local_head_seq: number;
  resolved_cache: string;
  messages: ReconcileResolvedMessage[];
}

interface OrfevreWasmModule {
  default: () => Promise<unknown>;
  render_generast_html: (astJson: string) => string;
  build_metro_graph_json: (scenesJson: string) => string;
  convert_ccfolia_character_json: (ccfoliaJson: string) => string;
  flatten_toml_json: (tomlStr: string) => string;
  unflatten_toml_json: (entriesJson: string) => string;
  export_scene_html_json: (sceneJson: string, charactersJson: string) => string;
  export_room_html_json: (roomJson: string) => string;
  reconcile_channel_messages_json: (
    messagesJson: string,
    locksJson: string,
    ownersJson: string,
  ) => string;
  build_default_room_zip_bytes: (ownerHex: string, roomName: string) => Uint8Array;
  inspect_room_zip_accounts_json: (zipBytes: Uint8Array) => string;
  remap_room_zip_accounts_bytes: (
    zipBytes: Uint8Array,
    mappingJson: string,
    ensureOwnerHex?: string | null,
  ) => Uint8Array;
}

let wasmLoadPromise: Promise<OrfevreWasmModule | null> | null = null;

async function getOrfevreWasm(): Promise<OrfevreWasmModule | null> {
  if (wasmLoadPromise) return wasmLoadPromise;
  wasmLoadPromise = (async () => {
    // In Vitest/jsdom or Node environments without fetchable WASM URLs,
    // fall back gracefully to pure-TS implementations if WASM init fails.
    try {
      const mod = (await import('../wasm/orfevre/orfevre.js')) as unknown as OrfevreWasmModule;
      await mod.default();
      return mod;
    } catch {
      return null;
    }
  })();
  return wasmLoadPromise;
}

// ============================================================================
// Pure-TS fallbacks (used in jsdom/Node test environments when WASM unavailable)
// ============================================================================

function escapeHtmlText(str: string): string {
  return str
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function escapeHtmlAttr(str: string): string {
  return escapeHtmlText(str).replace(/"/g, '&quot;');
}

function formatRgba(rgba: number): string {
  const u = rgba >>> 0;
  const r = (u >>> 24) & 0xff;
  const g = (u >>> 16) & 0xff;
  const b = (u >>> 8) & 0xff;
  const a = u & 0xff;
  if (a === 0) return `rgba(${r}, ${g}, ${b}, 0)`;
  if (a === 0xff) return `rgba(${r}, ${g}, ${b}, 1)`;
  const alphaStr = (a / 255).toFixed(3).replace(/0+$/, '').replace(/\.$/, '');
  return `rgba(${r}, ${g}, ${b}, ${alphaStr})`;
}

function formatScale(scale: number): string {
  const safe = Number.isFinite(scale) && scale > 0 ? scale : 1;
  const trimmed = safe.toFixed(4).replace(/0+$/, '').replace(/\.$/, '');
  return trimmed === '' ? '1' : trimmed;
}

function renderNodeFallback(node: GenerastNode): string {
  switch (node.type) {
    case 'Text':
      return escapeHtmlText(node.text);
    case 'Bold':
      return `<strong>${node.children.map(renderNodeFallback).join('')}</strong>`;
    case 'Italic':
      return `<em>${node.children.map(renderNodeFallback).join('')}</em>`;
    case 'Size':
      return `<span style="${escapeHtmlAttr(`font-size:${formatScale(node.scale)}em`)}">${node.children.map(renderNodeFallback).join('')}</span>`;
    case 'TextColor':
      return `<span style="${escapeHtmlAttr(`color:${formatRgba(node.rgba)}`)}">${node.children.map(renderNodeFallback).join('')}</span>`;
    case 'Ruby':
      return `<ruby>${node.children.map(renderNodeFallback).join('')}<rt>${escapeHtmlText(node.ruby)}</rt></ruby>`;
    case 'Boten':
      return `<span class="alht-boten">${node.children.map(renderNodeFallback).join('')}</span>`;
    case 'Bosen':
      return `<span class="alht-bosen">${node.children.map(renderNodeFallback).join('')}</span>`;
    case 'Indent': {
      const c = Math.max(0, Math.trunc(node.count));
      return `<div class="alht-indent" style="${escapeHtmlAttr(`padding-inline-start:${c}em`)}">${node.children.map(renderNodeFallback).join('')}</div>`;
    }
    case 'LowFlying': {
      const c = Math.max(0, Math.trunc(node.count));
      return `<div class="alht-low-flying" style="${escapeHtmlAttr(`padding-inline-end:${c}em`)}">${node.children.map(renderNodeFallback).join('')}</div>`;
    }
    case 'Wrap': {
      const c = Math.max(0, Math.trunc(node.count));
      return `<div class="alht-wrap" style="${escapeHtmlAttr(`max-inline-size:${c}em`)}">${node.children.map(renderNodeFallback).join('')}</div>`;
    }
    case 'Pill':
      return `<span class="alht-pill" style="${escapeHtmlAttr(`background-color:${formatRgba(node.rgba)}`)}">${node.children.map(renderNodeFallback).join('')}</span>`;
    case 'Freeze':
      return node.children.map(renderNodeFallback).join('');
  }
}

function buildMetroGraphFallback(scenes: SceneMetroInput[]): MetroGraph {
  const sorted = [...scenes].sort((a, b) => {
    if (a.first_message_timestamp !== b.first_message_timestamp) {
      return a.first_message_timestamp - b.first_message_timestamp;
    }
    return a.manifest_id.localeCompare(b.manifest_id);
  });

  const laneTips: (string | null)[] = [];
  const nodeLanes = new Map<string, number>();
  const nodes: MetroNode[] = [];
  const edges: MetroEdge[] = [];

  for (let row = 0; row < sorted.length; row += 1) {
    const scene = sorted[row];
    let chosenLane: number | null = null;
    for (let idx = 0; idx < laneTips.length; idx += 1) {
      const tip = laneTips[idx];
      if (tip !== null && scene.parents.includes(tip)) {
        chosenLane = idx;
        break;
      }
    }

    let lane: number;
    if (chosenLane !== null) {
      lane = chosenLane;
    } else {
      const freeIdx = laneTips.indexOf(null);
      if (freeIdx !== -1) {
        lane = freeIdx;
      } else {
        laneTips.push(null);
        lane = laneTips.length - 1;
      }
    }

    for (let idx = 0; idx < laneTips.length; idx += 1) {
      const tip = laneTips[idx];
      if (idx !== lane && tip !== null && scene.parents.includes(tip)) {
        laneTips[idx] = null;
      }
    }

    laneTips[lane] = scene.manifest_id;
    nodeLanes.set(scene.manifest_id, lane);

    for (const parentId of scene.parents) {
      const fromLane = nodeLanes.get(parentId);
      if (fromLane !== undefined) {
        edges.push({
          from: parentId,
          to: scene.manifest_id,
          from_lane: fromLane,
          to_lane: lane,
        });
      }
    }

    nodes.push({
      manifest_id: scene.manifest_id,
      name: scene.name,
      parents: [...scene.parents],
      first_message_timestamp: scene.first_message_timestamp,
      row,
      lane,
    });
  }

  return {
    lane_count: laneTips.length,
    nodes,
    edges,
  };
}

function toFiniteNumber(val: unknown, fallback: number): number {
  return typeof val === 'number' && Number.isFinite(val) ? val : fallback;
}

function toSafeInt(val: unknown, fallback: number): number {
  if (typeof val === 'number' && Number.isFinite(val)) return Math.trunc(val);
  if (typeof val === 'string') {
    const parsed = Number.parseInt(val.trim(), 10);
    if (Number.isFinite(parsed)) return parsed;
  }
  return fallback;
}

function convertCcfoliaCharacterFallback(ccfoliaJson: string): CcfoliaCharacterOutput {
  const parsed = JSON.parse(ccfoliaJson) as Record<string, unknown>;
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error('ccfolia character JSON must be an object');
  }
  if (typeof parsed.kind === 'string' && parsed.kind !== 'character') {
    throw new Error(`expected ccfolia kind 'character', got '${parsed.kind}'`);
  }
  const data =
    parsed.data && typeof parsed.data === 'object' && !Array.isArray(parsed.data)
      ? (parsed.data as Record<string, unknown>)
      : parsed;

  if (typeof data.name !== 'string') {
    throw new Error("character JSON missing 'name'");
  }
  const name = data.name;
  const hideStatus = Boolean(data.hideStatus ?? false);
  const memo = typeof data.memo === 'string' ? data.memo : '';
  const externalUrl = typeof data.externalUrl === 'string' ? data.externalUrl : '';
  const iconUrl = typeof data.iconUrl === 'string' ? data.iconUrl : '';
  const color = typeof data.color === 'string' ? data.color : '#888888';
  const commands = typeof data.commands === 'string' ? data.commands : '';
  const initiative = toSafeInt(data.initiative, 0);

  const faces: Array<Record<string, string>> = [];
  if (Array.isArray(data.faces)) {
    for (const face of data.faces) {
      if (face && typeof face === 'object') {
        const f = face as Record<string, unknown>;
        const entry: Record<string, string> = {};
        if (typeof f.label === 'string') entry.label = f.label;
        if (typeof f.iconUrl === 'string') entry.icon_url = f.iconUrl;
        if (Object.keys(entry).length > 0) faces.push(entry);
      }
    }
  }

  const profileToml = stringifyToml({
    argenterie: {
      character: {
        name,
        color,
        icon_url: iconUrl,
        external_url: externalUrl,
        hide_status: hideStatus,
        x: toFiniteNumber(data.x, 0),
        y: toFiniteNumber(data.y, 0),
        width: toFiniteNumber(data.width, 4),
        height: toFiniteNumber(data.height, 4),
        angle: toFiniteNumber(data.angle, 0),
        active: typeof data.active === 'boolean' ? data.active : true,
        secret: Boolean(data.secret ?? false),
        invisible: Boolean(data.invisible ?? false),
      },
      profile: {
        memo,
        icon_url: iconUrl,
        external_url: externalUrl,
        faces,
      },
      'chat-palette': {
        commands,
        lines: commands ? commands.split(/\r?\n/) : [],
      },
    },
  });

  const statusTbl: Record<string, unknown> = {
    initiative,
  };
  if (Array.isArray(data.status)) {
    for (const item of data.status) {
      if (!item || typeof item !== 'object') continue;
      const st = item as Record<string, unknown>;
      if (typeof st.label !== 'string' || st.label === '') continue;
      const entry: Record<string, unknown> = {
        value:
          typeof st.value === 'number' || typeof st.value === 'string' || typeof st.value === 'boolean'
            ? st.value
            : 0,
      };
      if (typeof st.max === 'number' || typeof st.max === 'string' || typeof st.max === 'boolean') {
        entry.max = st.max;
      }
      statusTbl[st.label] = entry;
    }
  }

  const paramTbl: Record<string, unknown> = {};
  if (Array.isArray(data.params)) {
    for (const item of data.params) {
      if (!item || typeof item !== 'object') continue;
      const pr = item as Record<string, unknown>;
      if (typeof pr.label !== 'string' || pr.label === '') continue;
      paramTbl[pr.label] =
        typeof pr.value === 'number' || typeof pr.value === 'string' || typeof pr.value === 'boolean'
          ? pr.value
          : '';
    }
  }

  const statusToml = stringifyToml({
    argenterie: {
      status: statusTbl,
      parameter: paramTbl,
    },
  });

  return {
    name,
    hide_status: hideStatus,
    profile_toml: profileToml,
    status_toml: statusToml,
  };
}

function isBareTomlKey(seg: string): boolean {
  return /^[A-Za-z0-9_-]+$/.test(seg);
}

function formatTomlKeySeg(seg: string): string {
  return isBareTomlKey(seg) ? seg : JSON.stringify(seg);
}

function formatTomlScalarOrArray(val: unknown): string {
  if (typeof val === 'string') return JSON.stringify(val);
  if (typeof val === 'number' || typeof val === 'boolean') return String(val);
  if (typeof val === 'bigint') return val.toString();
  if (val instanceof Date) return val.toISOString();
  if (Array.isArray(val)) {
    return `[${val.map(formatTomlScalarOrArray).join(', ')}]`;
  }
  if (val && typeof val === 'object') {
    const pairs = Object.entries(val as Record<string, unknown>).map(
      ([k, v]) => `${formatTomlKeySeg(k)} = ${formatTomlScalarOrArray(v)}`,
    );
    return `{ ${pairs.join(', ')} }`;
  }
  return '""';
}

function flattenTomlFallback(tomlStr: string): Record<string, string> {
  const root = parseToml(tomlStr) as Record<string, unknown>;
  const out: Record<string, string> = {};

  const walk = (prefix: string, table: Record<string, unknown>) => {
    const keys = Object.keys(table);
    if (keys.length === 0 && prefix !== '') {
      out[prefix] = '{}';
      return;
    }
    for (const key of keys) {
      const seg = formatTomlKeySeg(key);
      const fullKey = prefix === '' ? seg : `${prefix}.${seg}`;
      const val = table[key];
      if (val && typeof val === 'object' && !Array.isArray(val) && !(val instanceof Date)) {
        walk(fullKey, val as Record<string, unknown>);
      } else {
        out[fullKey] = formatTomlScalarOrArray(val);
      }
    }
  };

  walk('', root);
  return out;
}

function mergeTables(
  dst: Record<string, unknown>,
  src: Record<string, unknown>,
): void {
  for (const [k, v] of Object.entries(src)) {
    const existing = dst[k];
    if (
      existing &&
      typeof existing === 'object' &&
      !Array.isArray(existing) &&
      v &&
      typeof v === 'object' &&
      !Array.isArray(v)
    ) {
      mergeTables(existing as Record<string, unknown>, v as Record<string, unknown>);
    } else {
      dst[k] = v;
    }
  }
}

function unflattenTomlFallback(entries: Record<string, string | number[]>): string {
  const root: Record<string, unknown> = {};
  const decoder = new TextDecoder();
  for (const [key, rawVal] of Object.entries(entries)) {
    if (!key.trim()) {
      throw new Error('leaf key cannot be empty');
    }
    const valStr = typeof rawVal === 'string' ? rawVal : decoder.decode(new Uint8Array(rawVal));
    const parsed = parseToml(`${key} = ${valStr}`) as Record<string, unknown>;
    mergeTables(root, parsed);
  }
  return stringifyToml(root);
}

function renderExportMessagesHtml(messages: ExportMessageInput[]): string {
  return messages
    .map((m) => {
      const body = m.content_ast.map(renderNodeFallback).join('');
      const ts = new Date(m.timestamp * 1000).toISOString().replace('T', ' ').slice(0, 19) + ' UTC';
      return `<article class="alht-msg" data-head="${escapeHtmlAttr(m.head)}"><header><strong>${escapeHtmlText(m.speaker)}</strong> <time>${escapeHtmlText(ts)}</time></header><div class="alht-msg-body">${body}</div></article>`;
    })
    .join('\n');
}

function exportSceneHtmlFallback(
  scene: SceneExportInput,
  characters: CharacterExportInput[],
): string {
  const tabsHtml = (scene.tabs ?? [])
    .map(
      (tab) =>
        `<section class="alht-tab" data-tab="${escapeHtmlAttr(tab.name)}"><h2>${escapeHtmlText(tab.name)}</h2>${renderExportMessagesHtml(tab.messages)}</section>`,
    )
    .join('\n');
  const charsHtml = characters
    .map((c) => `<li data-id="${escapeHtmlAttr(c.manifest_id)}">${escapeHtmlText(c.name)}</li>`)
    .join('');
  return `<!DOCTYPE html><html lang="ja"><head><meta charset="utf-8"><title>${escapeHtmlText(scene.name)}</title></head><body><h1>${escapeHtmlText(scene.name)}</h1><ul class="alht-roster">${charsHtml}</ul>${tabsHtml}</body></html>`;
}

function exportRoomHtmlFallback(room: RoomExportInput): string {
  const scenes = room.scenes ?? [];
  const metro = buildMetroGraphFallback(
    scenes.map((s) => ({
      manifest_id: s.manifest_id,
      name: s.name,
      parents: s.parents ?? [],
      first_message_timestamp: s.first_message_timestamp,
    })),
  );
  const svgNodes = metro.nodes
    .map((n) => `<circle cx="${20 + n.lane * 28}" cy="${20 + n.row * 32}" r="6" />`)
    .join('');
  const metroSvg = `<svg class="alht-metro" width="${Math.max(80, metro.lane_count * 28 + 40)}" height="${Math.max(60, metro.nodes.length * 32 + 40)}">${svgNodes}</svg>`;
  const scenesHtml = scenes
    .map((s) => {
      const tabs = (s.tabs ?? [])
        .map(
          (t) =>
            `<div class="alht-tab" data-tab="${escapeHtmlAttr(t.name)}"><h3>${escapeHtmlText(t.name)}</h3>${renderExportMessagesHtml(t.messages)}</div>`,
        )
        .join('\n');
      return `<section class="alht-scene" data-scene="${escapeHtmlAttr(s.manifest_id)}"><h2>${escapeHtmlText(s.name)}</h2>${tabs}</section>`;
    })
    .join('\n');
  return `<!DOCTYPE html><html lang="ja"><head><meta charset="utf-8"><title>${escapeHtmlText(room.name)}</title></head><body><h1>${escapeHtmlText(room.name)}</h1>${metroSvg}${scenesHtml}</body></html>`;
}

// ============================================================================
// Public async API
// ============================================================================

/** Renders a `GenerastNode` or array of `GenerastNode`s into safe HTML. */
export async function renderGenerastHtml(node: GenerastNode | GenerastNode[]): Promise<string> {
  const wasm = await getOrfevreWasm();
  if (wasm) {
    return wasm.render_generast_html(JSON.stringify(node));
  }
  return Array.isArray(node)
    ? node.map(renderNodeFallback).join('')
    : renderNodeFallback(node);
}

/** Computes a git-log style `MetroGraph` from scene metadata. */
export async function buildMetroGraph(scenes: SceneMetroInput[]): Promise<MetroGraph> {
  const wasm = await getOrfevreWasm();
  if (wasm) {
    return JSON.parse(wasm.build_metro_graph_json(JSON.stringify(scenes))) as MetroGraph;
  }
  return buildMetroGraphFallback(scenes);
}

/** Converts a CCFOLIA clipboard character JSON string or object into Alhalte character TOML payloads. */
export async function convertCcfoliaCharacter(
  json: string | Record<string, unknown>,
): Promise<CcfoliaCharacterOutput> {
  const rawJson = typeof json === 'string' ? json : JSON.stringify(json);
  const wasm = await getOrfevreWasm();
  if (wasm) {
    return JSON.parse(wasm.convert_ccfolia_character_json(rawJson)) as CcfoliaCharacterOutput;
  }
  return convertCcfoliaCharacterFallback(rawJson);
}

/** Flattens a TOML document into dotted leaf keys mapped to TOML value strings. */
export async function flattenToml(toml: string): Promise<Record<string, string>> {
  const wasm = await getOrfevreWasm();
  if (wasm) {
    return JSON.parse(wasm.flatten_toml_json(toml)) as Record<string, string>;
  }
  return flattenTomlFallback(toml);
}

/** Reconstructs a TOML document from dotted leaf keys and TOML value strings/bytes. */
export async function unflattenToml(
  entries: Record<string, string | number[]>,
): Promise<string> {
  const wasm = await getOrfevreWasm();
  if (wasm) {
    return wasm.unflatten_toml_json(JSON.stringify(entries));
  }
  return unflattenTomlFallback(entries);
}

/** Exports a single scene and character roster into standalone HTML. */
export async function exportSceneHtml(
  scene: SceneExportInput,
  characters: CharacterExportInput[],
): Promise<string> {
  const wasm = await getOrfevreWasm();
  if (wasm) {
    return wasm.export_scene_html_json(JSON.stringify(scene), JSON.stringify(characters));
  }
  return exportSceneHtmlFallback(scene, characters);
}

/** Exports an entire room into standalone HTML with scene metro SVG and tab switcher. */
export async function exportRoomHtml(room: RoomExportInput): Promise<string> {
  const wasm = await getOrfevreWasm();
  if (wasm) {
    return wasm.export_room_html_json(JSON.stringify(room));
  }
  return exportRoomHtmlFallback(room);
}

/**
 * Reconciles raw channel messages, lock snapshots, and channel owner IDs via `orfevre::garcon`
 * when WASM is loaded (or returns null when pure-TS caller handles reconciliation directly).
 */
export async function reconcileChannelMessages(
  messages: RawChannelMessageInput[],
  locks: Record<string, Record<string, string>> | LockSnapshotEntryInput[],
  owners: string[],
): Promise<ReconcileChannelOutput | null> {
  const wasm = await getOrfevreWasm();
  if (!wasm) return null;
  const raw = wasm.reconcile_channel_messages_json(
    JSON.stringify(messages),
    JSON.stringify(locks),
    JSON.stringify(owners),
  );
  return JSON.parse(raw) as ReconcileChannelOutput;
}

/**
 * Builds an uncompressed (`Stored`) default Argenterie room ZIP ready for `POST /maitre-d/import-room`
 * (contains manifest 0 with local tab `シーン` and global tabs `雑談` / `情報`).
 */
export async function buildDefaultRoomZip(
  ownerHex: string,
  roomName: string,
): Promise<Uint8Array> {
  const wasm = await getOrfevreWasm();
  if (!wasm) {
    throw new Error('orfevre WASM is required to build a room ZIP');
  }
  return wasm.build_default_room_zip_bytes(ownerHex, roomName);
}

/**
 * Inspects a room/backup ZIP archive and returns `old_user_id_hex -> dispname`.
 */
export async function inspectRoomZipAccounts(
  zipBytes: Uint8Array,
): Promise<Record<string, string>> {
  const wasm = await getOrfevreWasm();
  if (!wasm) {
    throw new Error('orfevre WASM is required to inspect a room ZIP');
  }
  return JSON.parse(wasm.inspect_room_zip_accounts_json(zipBytes)) as Record<string, string>;
}

/**
 * Rewrites `user_id` references across `manifests/*.toml` and `channels/*.toml` in a room ZIP
 * (`mapping` maps `old_user_id_hex -> new_user_id_hex` or `""` to delete from auth tables).
 */
export async function remapRoomZipAccounts(
  zipBytes: Uint8Array,
  mapping: Record<string, string>,
  ensureOwnerHex?: string,
): Promise<Uint8Array> {
  const wasm = await getOrfevreWasm();
  if (!wasm) {
    throw new Error('orfevre WASM is required to remap a room ZIP');
  }
  return wasm.remap_room_zip_accounts_bytes(
    zipBytes,
    JSON.stringify(mapping),
    ensureOwnerHex ?? null,
  );
}
