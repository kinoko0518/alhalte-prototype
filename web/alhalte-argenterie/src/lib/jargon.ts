import type { AlhalteApi } from './api';
import type { GenerastNode } from './types';
import { resolveNodeWasmPath } from './wasmNode';

/** A Jargon Luau script passed to `jargon_declare` / `jargon_execute`. */
export interface JargonScript {
  name: string;
  code: string;
}

/** Supported official Jargon preset identifiers (metadata is self-introduced by each `.luau` file). */
export const OFFICIAL_JARGON_IDS = [
  'frozen_roll',
  'coc6',
  'coc7',
  'emoklore',
  'cccl',
  'aozora',
] as const;
export type OfficialJargonId = (typeof OFFICIAL_JARGON_IDS)[number];

/** Returns true when `entry` is a built-in official Jargon preset identifier. */
export function isOfficialJargonId(entry: string): entry is OfficialJargonId {
  return (OFFICIAL_JARGON_IDS as readonly string[]).includes(entry);
}

/** URL entry for an official Jargon script bundled under `/jargon/official/`. */
export interface OfficialJargonPreset {
  id: OfficialJargonId;
  name: string;
  url: string;
}

/** Official Jargon preset URL registry matching `jargon/official/*.luau`. */
export const OFFICIAL_JARGON_PRESETS: Record<OfficialJargonId, OfficialJargonPreset> =
  Object.fromEntries(
    OFFICIAL_JARGON_IDS.map((id) => [
      id,
      { id, name: id, url: `/jargon/official/${id}.luau` },
    ]),
  ) as Record<OfficialJargonId, OfficialJargonPreset>;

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
  _jargon_execute_batch?: (reqPtr: number) => number;
  _jargon_inspect?: (reqPtr: number) => number;
  lengthBytesUTF8: (str: string) => number;
  stringToUTF8: (str: string, outPtr: number, maxBytesToWrite: number) => void;
  UTF8ToString: (ptr: number) => string;
}

let jargonModulePromise: Promise<EmscriptenJargonModule> | null = null;
const officialCache = new Map<OfficialJargonId, JargonScript>();
const cellarCache = new Map<string, JargonScript>();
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
  if (typeof mod._jargon_execute_batch !== 'function') {
    const out: JargonExecuteOutput[] = [];
    for (const item of items) {
      try {
        out.push(await executeJargon(scripts, item));
      } catch (err) {
        out.push({
          ok: false,
          ast: [{ type: 'Text', text: item.input ?? '' }],
          deltas: {},
          attributes: {},
          error: err instanceof Error ? err.message : String(err),
        });
      }
    }
    return out;
  }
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

/** Loads an official Jargon preset from `/jargon/official/<id>.luau` with caching. */
export async function loadOfficialJargon(
  preset: OfficialJargonId,
  fetchImpl: typeof fetch = globalThis.fetch,
): Promise<JargonScript> {
  const cached = officialCache.get(preset);
  if (cached) return cached;

  const info = OFFICIAL_JARGON_PRESETS[preset];
  if (!info) {
    throw new Error(`Unknown official Jargon preset: ${preset}`);
  }
  const res = await fetchImpl(info.url, { credentials: 'include' });
  if (!res.ok) {
    throw new Error(`Failed to fetch official Jargon '${preset}' (${res.status})`);
  }
  const code = await res.text();
  const script: JargonScript = { name: info.name, code };
  officialCache.set(preset, script);
  return script;
}

/** Loads a custom Jargon script stored as a `cellar` tin with caching. */
export async function loadCellarJargon(
  tinId: string,
  api: AlhalteApi,
  name?: string,
): Promise<JargonScript> {
  const cached = cellarCache.get(tinId);
  if (cached) return cached;

  const bytes = await api.download(tinId);
  const code = new TextDecoder().decode(bytes);
  const script: JargonScript = { name: name ?? `tin_${tinId.slice(0, 8)}`, code };
  cellarCache.set(tinId, script);
  return script;
}

/**
 * Loads a single Jargon entry from a unified pipeline list:
 * official preset IDs (e.g. `coc6`) and cellar `tin_id` strings are resolved
 * identically in list order without special priority.
 */
export async function loadJargonEntry(
  entry: string,
  api: AlhalteApi,
  fetchImpl: typeof fetch = globalThis.fetch,
): Promise<JargonScript> {
  if (isOfficialJargonId(entry)) {
    return loadOfficialJargon(entry, fetchImpl);
  }
  return loadCellarJargon(entry, api);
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
  if (typeof mod._jargon_inspect !== 'function') {
    return normalized.map((s) => ({ name: s.name }));
  }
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

/** Loads and inspects an official Jargon preset's self-introduced metadata with caching. */
export function inspectOfficialJargon(
  preset: OfficialJargonId,
  fetchImpl: typeof fetch = globalThis.fetch,
): Promise<JargonScriptMeta> {
  return inspectCachedJargon(`official:${preset}`, preset, () =>
    loadOfficialJargon(preset, fetchImpl),
  );
}

/** Loads and inspects a custom Cellar Jargon script's self-introduced metadata with caching. */
export function inspectCellarJargon(
  tinId: string,
  api: AlhalteApi,
  fallbackName?: string,
): Promise<JargonScriptMeta> {
  const name = fallbackName ?? `tin_${tinId.slice(0, 8)}`;
  return inspectCachedJargon(`cellar:${tinId}`, name, () =>
    loadCellarJargon(tinId, api, fallbackName),
  );
}
