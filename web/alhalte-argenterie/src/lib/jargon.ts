import type { AlhalteApi } from './api';
import { serializeTinMeta } from './resolvers';
import type { GenerastNode } from './types';
import { resolveNodeWasmPath } from './wasmNode';

/** A Jargon Luau script passed to `jargon_declare` / `jargon_execute`. */
export interface JargonScript {
  name: string;
  code: string;
}

/** Official Jargon catalog identifiers bundled under `/jargon/official/<id>.luau`. */
export const OFFICIAL_JARGON_IDS = [
  'frozen_roll',
  'coc6',
  'coc7',
  'emoklore',
  'cccl',
  'aozora',
] as const;
export type OfficialJargonId = (typeof OFFICIAL_JARGON_IDS)[number];

/** Default official Jargon presets uploaded to `cellar` when creating a new room. */
export const DEFAULT_OFFICIAL_JARGON_IDS: readonly OfficialJargonId[] = [
  'coc6',
  'cccl',
  'aozora',
];

export interface JargonDeclareOptions {
  speaker_state_prefix?: string;
  scene_state_prefix?: string;
}

/** Input payload for `executeJargon` matching `jargon/vm/src/jargon_vm.cpp`. */
export interface JargonExecuteInput {
  input?: string;
  ast?: GenerastNode[];
  entropy?: string;
  speaker_state_prefix?: string;
  scene_state_prefix?: string;
  world?: Record<string, unknown>;
  denied_keys?: string[];
  denied_prefixes?: string[];
  writable_prefixes?: string[];
  step_limit?: number;
}

/** Output payload returned by `executeJargon`. */
export interface JargonExecuteOutput {
  ok: boolean;
  ast: GenerastNode[];
  deltas: Record<string, unknown>;
  attributes: Record<string, unknown>;
  error?: string;
}

/** Metadata self-introduced by a Jargon Luau module (`name`, `label`, `description`, SVG `iconUrl`). */
export interface JargonScriptMeta {
  name: string;
  label?: string;
  description?: string;
  /** `data:image/svg+xml` URL for safe rendering inside an `<img>` element. */
  iconUrl?: string;
}

interface EmscriptenJargonModule {
  _malloc: (size: number) => number;
  _free: (ptr: number) => void;
  _jargon_declare: (reqPtr: number) => number;
  _jargon_execute: (reqPtr: number) => number;
  _jargon_execute_batch: (reqPtr: number) => number;
  _jargon_inspect: (reqPtr: number) => number;
  lengthBytesUTF8: (str: string) => number;
  stringToUTF8: (str: string, outPtr: number, maxBytesToWrite: number) => void;
  UTF8ToString: (ptr: number) => string;
}

let jargonModulePromise: Promise<EmscriptenJargonModule> | null = null;
const officialSourceCache = new Map<OfficialJargonId, string>();
const officialTinCache = new Map<OfficialJargonId, string>();
const cellarScriptCache = new Map<string, JargonScript>();
const metaCache = new Map<string, JargonScriptMeta>();

async function getJargonModule(): Promise<EmscriptenJargonModule> {
  if (!jargonModulePromise) {
    jargonModulePromise = (async () => {
      // @ts-expect-error Emscripten generated ES6 module without .d.ts
      const factoryMod = (await import('../wasm/jargon/jargon.js')) as unknown as {
        default: (arg?: Record<string, unknown>) => Promise<EmscriptenJargonModule>;
      };
      const wasmPath = await resolveNodeWasmPath('src/wasm/jargon/jargon.wasm');
      return wasmPath ? factoryMod.default({ locateFile: () => wasmPath }) : factoryMod.default();
    })();
  }
  return jargonModulePromise;
}

function callWasmFn<T>(
  mod: EmscriptenJargonModule,
  fn: (ptr: number) => number,
  reqObj: unknown,
): T {
  const json = JSON.stringify(reqObj);
  const len = mod.lengthBytesUTF8(json) + 1;
  const ptr = mod._malloc(len);
  try {
    mod.stringToUTF8(json, ptr, len);
    const outPtr = fn(ptr);
    const outStr = mod.UTF8ToString(outPtr);
    return JSON.parse(outStr) as T;
  } finally {
    mod._free(ptr);
  }
}

function normalizeScripts(scripts: (string | JargonScript)[]): JargonScript[] {
  return scripts.map((s, idx) =>
    typeof s === 'string' ? { name: `script_${idx}`, code: s } : s,
  );
}

/**
 * Runs Jargon pre-send declaration (`_jargon_declare`) to discover all state keys
 * (`me.status.*`, `me.secret.pepper`, `here.*`, etc.) that must be snapshotted.
 */
export async function declareJargon(
  scripts: (string | JargonScript)[],
  content: string,
  options: JargonDeclareOptions = {},
): Promise<string[]> {
  if (scripts.length === 0) return [];
  const mod = await getJargonModule();
  const res = callWasmFn<{ ok: boolean; keys?: string[]; error?: string }>(
    mod,
    mod._jargon_declare,
    {
      scripts: normalizeScripts(scripts),
      input: content,
      ...options,
    },
  );
  if (!res.ok) {
    throw new Error(res.error ?? 'jargon_declare failed');
  }
  return Array.isArray(res.keys) ? res.keys : [];
}

/**
 * Executes a deterministic Jargon script pipeline (`_jargon_execute`) against
 * `(content/ast, lock world, entropy)` and returns `(ast, deltas, attributes)`.
 */
export async function executeJargon(
  scripts: (string | JargonScript)[],
  input: JargonExecuteInput,
): Promise<JargonExecuteOutput> {
  if (scripts.length === 0) {
    const ast: GenerastNode[] = input.ast ?? [{ type: 'Text', text: input.input ?? '' }];
    return {
      ok: true,
      ast,
      deltas: {},
      attributes: {},
    };
  }
  const mod = await getJargonModule();
  const res = callWasmFn<Partial<JargonExecuteOutput>>(mod, mod._jargon_execute, {
    scripts: normalizeScripts(scripts),
    ...input,
  });
  if (!res.ok) {
    throw new Error(res.error ?? 'jargon_execute failed');
  }
  return {
    ok: true,
    ast: Array.isArray(res.ast) ? res.ast : [],
    deltas: res.deltas && typeof res.deltas === 'object' ? res.deltas : {},
    attributes: res.attributes && typeof res.attributes === 'object' ? res.attributes : {},
  };
}

/**
 * Executes a deterministic Jargon script pipeline across a batch of inputs in a
 * single WASM call (`_jargon_execute_batch`), reusing one loaded Luau VM instance.
 */
export async function executeJargonBatch(
  scripts: (string | JargonScript)[],
  items: JargonExecuteInput[],
): Promise<JargonExecuteOutput[]> {
  if (items.length === 0) return [];
  if (scripts.length === 0) {
    return items.map((input) => ({
      ok: true,
      ast: input.ast ?? [{ type: 'Text', text: input.input ?? '' }],
      deltas: {},
      attributes: {},
    }));
  }
  const mod = await getJargonModule();
  const res = callWasmFn<{
    ok: boolean;
    results?: Array<Partial<JargonExecuteOutput>>;
    error?: string;
  }>(mod, mod._jargon_execute_batch, {
    scripts: normalizeScripts(scripts),
    items,
  });
  if (!res.ok || !Array.isArray(res.results)) {
    throw new Error(res.error ?? 'jargon_execute_batch failed');
  }
  return res.results.map((entry, idx) => {
    if (!entry.ok) {
      return {
        ok: false,
        ast: [{ type: 'Text', text: items[idx]?.input ?? '' }],
        deltas: {},
        attributes: {},
        error: entry.error ?? 'jargon_execute failed',
      };
    }
    return {
      ok: true,
      ast: Array.isArray(entry.ast) ? entry.ast : [],
      deltas: entry.deltas && typeof entry.deltas === 'object' ? entry.deltas : {},
      attributes:
        entry.attributes && typeof entry.attributes === 'object' ? entry.attributes : {},
    };
  });
}

/** Fetches the bundled `.luau` source of an official Jargon catalog entry with caching. */
export async function fetchOfficialJargonSource(
  id: OfficialJargonId,
  fetchImpl: typeof fetch = globalThis.fetch,
): Promise<string> {
  const cached = officialSourceCache.get(id);
  if (cached !== undefined) return cached;

  const res = await fetchImpl(`/jargon/official/${id}.luau`, { credentials: 'include' });
  if (!res.ok) {
    throw new Error(`Failed to fetch official Jargon '${id}' (${res.status})`);
  }
  const code = await res.text();
  officialSourceCache.set(id, code);
  return code;
}

/**
 * Ensures an official Jargon catalog script is stored in `cellar` and returns its canonical
 * BLAKE3 `tin_id` (populating the local `cellarScriptCache` immediately).
 */
export async function ensureOfficialJargonTin(
  id: OfficialJargonId,
  api: Pick<AlhalteApi, 'store'>,
  fetchImpl: typeof fetch = globalThis.fetch,
): Promise<string> {
  const cachedTin = officialTinCache.get(id);
  if (cachedTin) return cachedTin;

  const code = await fetchOfficialJargonSource(id, fetchImpl);
  const bytes = new TextEncoder().encode(code);
  const meta = serializeTinMeta({
    filename: `${id}.luau`,
    mimetype: 'text/x-luau',
  });
  const stored = await api.store(bytes, meta);
  const tinId = stored.tin_id.toLowerCase();
  officialTinCache.set(id, tinId);
  cellarScriptCache.set(tinId, { name: id, code });
  return tinId;
}

/**
 * Stores all default official Jargon scripts (`coc6`, `cccl`, `aozora`) in `cellar`
 * and returns their canonical `tin_id` array for new rooms.
 */
export async function resolveDefaultJargonTins(
  api: Pick<AlhalteApi, 'store'>,
  fetchImpl: typeof fetch = globalThis.fetch,
): Promise<string[]> {
  return Promise.all(
    DEFAULT_OFFICIAL_JARGON_IDS.map((id) => ensureOfficialJargonTin(id, api, fetchImpl)),
  );
}

/**
 * Ensures all bundled official Jargon scripts are stored in `cellar` so rooms imported
 * from another instance can resolve their official `tin_id` references cleanly.
 */
export async function ensureAllOfficialJargonTins(
  api: Pick<AlhalteApi, 'store'>,
  fetchImpl: typeof fetch = globalThis.fetch,
): Promise<Record<OfficialJargonId, string>> {
  const entries = await Promise.all(
    OFFICIAL_JARGON_IDS.map(async (id) => [id, await ensureOfficialJargonTin(id, api, fetchImpl)] as const),
  );
  return Object.fromEntries(entries) as Record<OfficialJargonId, string>;
}

/** Loads a Jargon script from `cellar` by its canonical 64-hex `tin_id` with caching. */
export async function loadCellarJargon(
  tinId: string,
  api: Pick<AlhalteApi, 'download'>,
  name?: string,
): Promise<JargonScript> {
  const normTin = tinId.trim().toLowerCase();
  const cached = cellarScriptCache.get(normTin);
  if (cached) return cached;

  const bytes = await api.download(normTin);
  const code = new TextDecoder().decode(bytes);
  const script: JargonScript = { name: name ?? `tin_${normTin.slice(0, 8)}`, code };
  cellarScriptCache.set(normTin, script);
  return script;
}

/** Loads an ordered list of Jargon `tin_id`s from `cellar` (skipping unavailable tins). */
export async function loadJargonPipeline(
  tinIds: readonly string[],
  api: Pick<AlhalteApi, 'download'>,
): Promise<JargonScript[]> {
  const out: JargonScript[] = [];
  for (const tinId of tinIds) {
    const clean = tinId.trim().toLowerCase();
    if (!clean) continue;
    try {
      out.push(await loadCellarJargon(clean, api));
    } catch {
      // Ignore unavailable cellar tin
    }
  }
  return out;
}

/** Converts a raw `<svg ...>...</svg>` string into a `data:image/svg+xml` URL for `<img>`. */
export function svgToDataUrl(raw: string | undefined | null): string | undefined {
  const trimmed = raw?.trim();
  if (!trimmed || !/^<svg[\s>]/i.test(trimmed)) return undefined;
  const withNs = /\bxmlns\s*=/i.test(trimmed)
    ? trimmed
    : trimmed.replace(/^<svg/i, '<svg xmlns="http://www.w3.org/2000/svg"');
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(withNs)}`;
}

/**
 * Inspects Jargon scripts (`_jargon_inspect`) to extract self-introduced metadata
 * (`name`, `label`, `description`, and `iconUrl` for `<img>`).
 */
export async function inspectJargon(
  scripts: (string | JargonScript)[],
): Promise<JargonScriptMeta[]> {
  if (scripts.length === 0) return [];
  const normalized = normalizeScripts(scripts);
  const mod = await getJargonModule();
  const res = callWasmFn<{
    ok: boolean;
    scripts?: Array<{ name?: string; label?: string; description?: string; icon?: string }>;
    error?: string;
  }>(mod, mod._jargon_inspect, {
    scripts: normalized,
  });
  if (!res.ok || !Array.isArray(res.scripts)) {
    return normalized.map((s) => ({ name: s.name }));
  }
  return res.scripts.map((entry, idx) => {
    const iconUrl = svgToDataUrl(entry.icon);
    return {
      name: entry.name || normalized[idx]?.name || `script_${idx}`,
      ...(entry.label ? { label: entry.label } : {}),
      ...(entry.description ? { description: entry.description } : {}),
      ...(iconUrl ? { iconUrl } : {}),
    };
  });
}

async function inspectCachedJargon(
  cacheKey: string,
  fallbackName: string,
  loadScript: () => Promise<JargonScript>,
): Promise<JargonScriptMeta> {
  const cached = metaCache.get(cacheKey);
  if (cached) return cached;
  const script = await loadScript();
  const [meta] = await inspectJargon([script]);
  const resolved: JargonScriptMeta = {
    name: meta?.name ?? fallbackName,
    ...(meta?.label ? { label: meta.label } : {}),
    ...(meta?.description ? { description: meta.description } : {}),
    ...(meta?.iconUrl ? { iconUrl: meta.iconUrl } : {}),
  };
  metaCache.set(cacheKey, resolved);
  return resolved;
}

/** Inspects a bundled official Jargon catalog entry (for the Room Settings "Add official" menu). */
export function inspectOfficialCatalogJargon(
  id: OfficialJargonId,
  fetchImpl: typeof fetch = globalThis.fetch,
): Promise<JargonScriptMeta> {
  return inspectCachedJargon(`catalog:${id}`, id, async () => ({
    name: id,
    code: await fetchOfficialJargonSource(id, fetchImpl),
  }));
}

/** Loads and inspects a `cellar`-stored Jargon script's self-introduced metadata with caching. */
export function inspectCellarJargon(
  tinId: string,
  api: Pick<AlhalteApi, 'download'>,
  fallbackName?: string,
): Promise<JargonScriptMeta> {
  const normTin = tinId.trim().toLowerCase();
  const name = fallbackName ?? `tin_${normTin.slice(0, 8)}`;
  return inspectCachedJargon(`cellar:${normTin}`, name, () =>
    loadCellarJargon(normTin, api, fallbackName),
  );
}
