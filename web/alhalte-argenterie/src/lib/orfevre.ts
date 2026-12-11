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

interface OrfevreWasmModule {
  default: (input?: { module_or_path: Uint8Array } | Uint8Array) => Promise<unknown>;
  render_generast_html: (astJson: string) => string;
  build_metro_graph_json: (scenesJson: string) => string;
  convert_ccfolia_character_json: (ccfoliaJson: string) => string;
  flatten_toml_json: (tomlStr: string) => string;
  unflatten_toml_json: (entriesJson: string) => string;
  export_scene_html_json: (sceneJson: string, charactersJson: string) => string;
  export_room_html_json: (roomJson: string) => string;
  build_default_room_zip_bytes: (ownerHex: string, roomName: string) => Uint8Array;
  inspect_room_zip_accounts_json: (zipBytes: Uint8Array) => string;
  remap_room_zip_accounts_bytes: (
    zipBytes: Uint8Array,
    mappingJson: string,
    ensureOwnerHex?: string | null,
  ) => Uint8Array;
}

let wasmLoadPromise: Promise<OrfevreWasmModule> | null = null;

async function getOrfevreWasm(): Promise<OrfevreWasmModule> {
  if (!wasmLoadPromise) {
    wasmLoadPromise = (async () => {
      const mod = (await import('../wasm/orfevre/orfevre.js')) as unknown as OrfevreWasmModule;
      const isNode =
        typeof process !== 'undefined' && Boolean(process.versions && process.versions.node);
      if (isNode) {
        const fsName = 'node:fs';
        const pathName = 'node:path';
        const fs = (await import(/* @vite-ignore */ fsName)) as {
          existsSync: (p: string) => boolean;
          readFileSync: (p: string) => Uint8Array;
        };
        const path = (await import(/* @vite-ignore */ pathName)) as {
          resolve: (...parts: string[]) => string;
        };
        const candidates = [
          path.resolve(process.cwd(), 'src/wasm/orfevre/orfevre_bg.wasm'),
          path.resolve(process.cwd(), 'web/alhalte-argenterie/src/wasm/orfevre/orfevre_bg.wasm'),
        ];
        const wasmPath = candidates.find((p) => fs.existsSync(p));
        if (wasmPath) {
          await mod.default({ module_or_path: fs.readFileSync(wasmPath) });
          return mod;
        }
      }
      await mod.default();
      return mod;
    })();
  }
  return wasmLoadPromise;
}

/** Renders a `GenerastNode` or array of `GenerastNode`s into safe HTML. */
export async function renderGenerastHtml(node: GenerastNode | GenerastNode[]): Promise<string> {
  const wasm = await getOrfevreWasm();
  return wasm.render_generast_html(JSON.stringify(node));
}

/** Computes a git-log style `MetroGraph` from scene metadata. */
export async function buildMetroGraph(scenes: SceneMetroInput[]): Promise<MetroGraph> {
  const wasm = await getOrfevreWasm();
  return JSON.parse(wasm.build_metro_graph_json(JSON.stringify(scenes))) as MetroGraph;
}

/** Converts a CCFOLIA clipboard character JSON string or object into Alhalte character TOML payloads. */
export async function convertCcfoliaCharacter(
  json: string | Record<string, unknown>,
): Promise<CcfoliaCharacterOutput> {
  const rawJson = typeof json === 'string' ? json : JSON.stringify(json);
  const wasm = await getOrfevreWasm();
  return JSON.parse(wasm.convert_ccfolia_character_json(rawJson)) as CcfoliaCharacterOutput;
}

/** Flattens a TOML document into dotted leaf keys mapped to TOML value strings. */
export async function flattenToml(toml: string): Promise<Record<string, string>> {
  const wasm = await getOrfevreWasm();
  return JSON.parse(wasm.flatten_toml_json(toml)) as Record<string, string>;
}

/** Reconstructs a TOML document from dotted leaf keys and TOML value strings/bytes. */
export async function unflattenToml(
  entries: Record<string, string | number[]>,
): Promise<string> {
  const wasm = await getOrfevreWasm();
  return wasm.unflatten_toml_json(JSON.stringify(entries));
}

/** Exports a single scene and character roster into standalone HTML. */
export async function exportSceneHtml(
  scene: SceneExportInput,
  characters: CharacterExportInput[],
): Promise<string> {
  const wasm = await getOrfevreWasm();
  return wasm.export_scene_html_json(JSON.stringify(scene), JSON.stringify(characters));
}

/** Exports an entire room into standalone HTML with scene metro SVG and tab switcher. */
export async function exportRoomHtml(room: RoomExportInput): Promise<string> {
  const wasm = await getOrfevreWasm();
  return wasm.export_room_html_json(JSON.stringify(room));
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
  return wasm.build_default_room_zip_bytes(ownerHex, roomName);
}

/**
 * Inspects a room/backup ZIP archive and returns `old_user_id_hex -> dispname`.
 */
export async function inspectRoomZipAccounts(
  zipBytes: Uint8Array,
): Promise<Record<string, string>> {
  const wasm = await getOrfevreWasm();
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
  return wasm.remap_room_zip_accounts_bytes(
    zipBytes,
    JSON.stringify(mapping),
    ensureOwnerHex ?? null,
  );
}
