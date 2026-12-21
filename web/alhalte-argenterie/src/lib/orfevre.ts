import * as wasmMod from '../wasm/orfevre/orfevre.js';
import type {
  BackdropImage,
  BackgroundImage,
  BgmTrack,
  CatchupMessageItem,
  CharacterEmotionEntry,
  CharacterParameterEntry,
  CharacterStatusEntry,
  FieldPanelItem,
  FieldPieceItem,
  GenerastNode,
  MessageAttachment,
  ParsedManifest,
} from './types';
import { readNodeFileBytes, resolveNodeWasmPath } from './wasmNode';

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
  icon_url: string;
  memo: string;
  external_url: string;
  chat_palette: string[];
  faces: Array<{ label: string; icon_url: string }>;
  initiative: number;
  statuses: Array<{ label: string; value: string; max?: string }>;
  params: Array<{ label: string; value: string }>;
  profile_toml: string;
  status_toml: string;
}

/** Canonical room metadata parsed/serialized by `carte::schema`. */
export interface CanonicalRoomMeta {
  name: string;
  thumbnail?: string;
}

/** Parsed tabletop payload returned by `carte::parse_tabletop`. */
export interface ParsedTabletopResult {
  name: string;
  panels: FieldPanelItem[];
  pieces: FieldPieceItem[];
  bgms: BgmTrack[];
  bgi?: BackgroundImage;
  bg?: BackdropImage;
  userIds: string[];
}

/** Parsed character profile returned by `carte::parse_character_profile`. */
export interface ParsedCharacterProfileResult {
  name: string;
  picture?: string;
  icon?: string;
  memo: string;
  refUrl: string;
  chatPalette: string[];
  emotions: CharacterEmotionEntry[];
}

/** Parsed character status returned by `carte::parse_character_status`. */
export interface ParsedCharacterStatusResult {
  initiative: number | null;
  statuses: CharacterStatusEntry[];
  parameters: CharacterParameterEntry[];
}

/** Resolved OverwrapMap message returned by `carte::resolve_overwrap_timeline`. */
export interface ResolvedOverwrapMessage {
  head: string;
  seq: number;
  timestamp: number;
  entropy: string;
  userId: string;
  characterId?: string;
  speaker?: string;
  icon?: string;
  picture?: string;
  emotion?: string;
  content: string;
  staging?: string;
  replyTo?: string;
  attachments: MessageAttachment[];
  snapRefs: Record<string, number>;
  extensions?: string[];
  edited: boolean;
  deleted: boolean;
}

/** Speaker lock metadata passed to `buildWorldFromLocksSync`. */
export interface SpeakerLockTarget {
  manifestId: string;
  statusStateAddr: string;
  secretStateAddr: string;
  canReadStatus: boolean;
}

/** Output of `buildWorldFromLocksSync`. */
export interface JargonWorldProjection {
  world: Record<string, unknown>;
  deniedKeys: string[];
  deniedPrefixes: string[];
}

/** Single message payload for `exportStandaloneHtmlSync`. */
export interface ExportedHtmlMessageInput {
  speaker: string;
  emotion?: string;
  timeText: string;
  edited: boolean;
  iconId?: string;
  iconUrl?: string;
  bodyHtml?: string;
  ast?: GenerastNode[];
  content: string;
}

/** Tab payload for `exportStandaloneHtmlSync`. */
export interface ExportedHtmlTabInput {
  id: string;
  name: string;
  messages: ExportedHtmlMessageInput[];
}

/** Scene payload for `exportStandaloneHtmlSync`. */
export interface ExportedHtmlSceneInput {
  manifestId: string;
  name: string;
  parents: string[];
  firstMessageTimestamp: number;
  localTabs: ExportedHtmlTabInput[];
}

/** Request payload for `exportStandaloneHtmlSync` (`orfevre::emporter`). */
export interface StandaloneHtmlExportRequest {
  pageTitle: string;
  initialSceneTitle: string;
  initialSceneId: string;
  initialTabId: string;
  fallbackTitle: string;
  includeMetro: boolean;
  themeTokens: Record<string, string>;
  logContentCss: string;
  scenes: ExportedHtmlSceneInput[];
  globalTabs: ExportedHtmlTabInput[];
  icons?: Record<string, string>;
}

/** Input payload for `serializeMessageTomlSync` (`orfevre::emporter`). */
export interface ExportMessageTomlInput {
  head: string;
  timestamp: number;
  entropy: string;
  userId: string;
  speaker: string;
  content: string;
  icon?: string;
  picture?: string;
  emotion?: string;
  replyTo?: string;
  attachments?: MessageAttachment[];
  staging?: string;
  locks?: Record<string, Record<string, string>>;
  extensions?: string[];
}

/** Tab entry for `exportSceneTomlSync`. */
export interface ExportSceneTomlTab {
  name: string;
  messages: ExportMessageTomlInput[];
}

/** Input payload for `exportSceneTomlSync` (`orfevre::emporter`). */
export interface ExportSceneTomlInput {
  manifestId: string;
  name: string;
  parents: string[];
  firstMessageTimestamp: number;
  tabs: ExportSceneTomlTab[];
}

let wasmReady = false;
let wasmLoadPromise: Promise<typeof wasmMod> | null = null;

/** Initializes the `orfevre` + `carte` WASM module once (idempotent). */
export async function initOrfevreWasm(): Promise<void> {
  await getOrfevreWasm();
}

/** Returns `true` once `initOrfevreWasm()` has completed. */
export function isOrfevreWasmReady(): boolean {
  return wasmReady;
}

async function getOrfevreWasm(): Promise<typeof wasmMod> {
  if (!wasmLoadPromise) {
    wasmLoadPromise = (async () => {
      const wasmPath = await resolveNodeWasmPath('src/wasm/orfevre/orfevre_bg.wasm');
      if (wasmPath) {
        await wasmMod.default({ module_or_path: await readNodeFileBytes(wasmPath) });
      } else {
        await wasmMod.default();
      }
      wasmReady = true;
      return wasmMod;
    })();
  }
  return wasmLoadPromise;
}

function requireOrfevreSync(): typeof wasmMod {
  if (!wasmReady) {
    throw new Error('orfevre WASM is not initialized; call await initOrfevreWasm() first');
  }
  return wasmMod;
}

// ============================================================================
// Synchronous FFI Wrappers (require `await initOrfevreWasm()` once at startup)
// ============================================================================

/** Evaluates effective `c-auth` permission bits against an 8-bit `postmask`. */
export function evalCAuthBitsSync(cBits: number, postmask: number): number {
  return requireOrfevreSync().eval_c_auth_bits(cBits & 0b111, postmask & 0xff);
}

/** Parses a manifest TOML body into a structured {@link ParsedManifest} via `carte::manifest`. */
export function parseManifestSync(
  manifestIdRaw: string,
  body: string,
  timestamp = 0,
): ParsedManifest {
  return requireOrfevreSync().parse_manifest_val(manifestIdRaw, body, timestamp) as ParsedManifest;
}

/** Serializes a client-facing manifest object into canonical TOML via `carte::manifest`. */
export function serializeManifestSync(doc: unknown): string {
  return requireOrfevreSync().serialize_manifest_val(doc);
}

/** Encodes a JS value into a canonical TOML leaf literal string. */
export function encodeTomlLeafSync(val: unknown): string {
  return requireOrfevreSync().encode_toml_leaf(val);
}

/** Decodes a canonical TOML leaf literal string into a JS value. */
export function decodeTomlLeafSync(raw: string): unknown {
  return requireOrfevreSync().decode_toml_leaf(raw);
}

/** Strictly parses canonical TOML `room_meta` into `{ name, thumbnail? }`. */
export function parseRoomMetaSync(raw: string): CanonicalRoomMeta {
  return requireOrfevreSync().parse_room_meta_val(raw) as CanonicalRoomMeta;
}

/** Serializes `{ name, thumbnail? }` into canonical `room_meta` TOML. */
export function serializeRoomMetaSync(meta: CanonicalRoomMeta): string {
  return requireOrfevreSync().serialize_room_meta_val(meta);
}

/** Parses canonical `argenterie.scene.tabletop` KV entries via `carte::parse_tabletop`. */
export function parseTabletopSync(entries: Record<string, string>): ParsedTabletopResult {
  return requireOrfevreSync().parse_tabletop_val(entries) as ParsedTabletopResult;
}

/** Computes minimal `{ set, deleteKeys }` diff for replacing tabletop data entries. */
export function buildTabletopReplaceDiffSync(
  current: Record<string, string>,
  source: Record<string, string>,
): { set: Record<string, string>; deleteKeys: string[] } {
  return requireOrfevreSync().build_tabletop_replace_diff_val(current, source) as {
    set: Record<string, string>;
    deleteKeys: string[];
  };
}

/** Parses canonical `argenterie.character.profile` KV entries. */
export function parseCharacterProfileSync(
  entries: Record<string, string>,
  fallbackName: string,
): ParsedCharacterProfileResult {
  return requireOrfevreSync().parse_character_profile_val(
    entries,
    fallbackName,
  ) as ParsedCharacterProfileResult;
}

/** Parses canonical `argenterie.character.status` KV entries. */
export function parseCharacterStatusSync(
  entries: Record<string, string>,
): ParsedCharacterStatusResult {
  return requireOrfevreSync().parse_character_status_val(entries) as ParsedCharacterStatusResult;
}

/** Resolves OverwrapMap (`Normal`/`Insert`/`Edit`/`Delete`) on raw catchup messages. */
export function resolveOverwrapTimelineSync(
  rawItems: CatchupMessageItem[],
  channelOwnerIds: string[],
  isRoomOwner: boolean,
): ResolvedOverwrapMessage[] {
  return requireOrfevreSync().resolve_overwrap_timeline_val(
    rawItems,
    channelOwnerIds,
    isRoomOwner,
  ) as ResolvedOverwrapMessage[];
}

/** Maps Jargon-declared status/parameter keys to canonical state leaf keys. */
export function resolveCharacterStatusSnapshotKeysSync(
  declaredKeys: string[],
  charManifestId: string,
  allStatusKeys: string[],
): string[] {
  return requireOrfevreSync().resolve_character_status_snapshot_keys_val(
    declaredKeys,
    charManifestId,
    allStatusKeys,
  ) as string[];
}

/** Projects locked state snapshots into a Jargon `world` map and denial lists. */
export function buildWorldFromLocksSync(
  locks: Record<string, Record<string, string>>,
  speaker: SpeakerLockTarget | null,
  deniedAddrs: string[],
): JargonWorldProjection {
  return requireOrfevreSync().build_world_from_locks_val(
    locks,
    speaker,
    deniedAddrs,
  ) as JargonWorldProjection;
}

/** Renders an array of `GenerastNode`s into safe HTML synchronously via `orfevre::cuisinier`. */
export function renderGenerastNodesSync(nodes: GenerastNode[]): string {
  return requireOrfevreSync().render_generast_nodes_val(nodes);
}

/** Renders a standalone Argenterie-styled HTML log document via `orfevre::emporter`. */
export function exportStandaloneHtmlSync(req: StandaloneHtmlExportRequest): string {
  return requireOrfevreSync().export_standalone_html_val(req);
}

/** Serializes a single resolved message into a canonical `[message]` TOML block. */
export function serializeMessageTomlSync(msg: ExportMessageTomlInput): string {
  return requireOrfevreSync().serialize_message_toml_val(msg);
}

/** Serializes a single scene's resolved messages into a canonical `[scene]` TOML document. */
export function exportSceneTomlSync(scene: ExportSceneTomlInput): string {
  return requireOrfevreSync().export_scene_toml_val(scene);
}

// ============================================================================
// Async FFI Wrappers (auto-initialize WASM on demand)
// ============================================================================

/** Renders a `GenerastNode` or array of `GenerastNode`s into safe HTML. */
export async function renderGenerastHtml(node: GenerastNode | GenerastNode[]): Promise<string> {
  const wasm = await getOrfevreWasm();
  if (Array.isArray(node)) {
    return wasm.render_generast_nodes_val(node);
  }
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

/** Reconstructs a TOML document from dotted leaf keys and TOML value strings. */
export async function unflattenToml(
  entries: Record<string, string | number[]>,
): Promise<string> {
  const wasm = await getOrfevreWasm();
  return wasm.unflatten_toml_json(JSON.stringify(entries));
}

/**
 * Builds an uncompressed (`Stored`) default Argenterie room ZIP ready for `POST /maitre-d/import-room`
 * (contains manifest 0 with local tab `シーン` and global tabs `雑談` / `情報`).
 */
export async function buildDefaultRoomZip(
  ownerHex: string,
  roomName: string,
  extensions: string[] = [],
): Promise<Uint8Array> {
  const wasm = await getOrfevreWasm();
  return wasm.build_default_room_zip_bytes(ownerHex, roomName, extensions);
}

/** Inspects a room/backup ZIP archive and returns `old_user_id_hex -> dispname`. */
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
