/* tslint:disable */
/* eslint-disable */

/**
 * Builds an uncompressed (`Stored`) default room ZIP ready for `POST /maitre-d/import-room`.
 */
export function build_default_room_zip_bytes(owner_hex: string, room_name: string, extensions_val: any): Uint8Array;

/**
 * Computes a `MetroGraph` from a JSON array of [`SceneInput`]s and returns it as JSON.
 */
export function build_metro_graph_json(scenes_json: string): string;

/**
 * Computes minimal `{ set, deleteKeys }` diff for replacing tabletop data entries.
 */
export function build_tabletop_replace_diff_val(current_val: any, source_val: any): any;

/**
 * Projects locked state snapshots into a Jargon `world` map and denial lists.
 */
export function build_world_from_locks_val(locks_val: any, speaker_val: any, denied_addrs_val: any): any;

/**
 * Converts a CCFOLIA character JSON string into a JSON-serialized [`CcfoliaCharacterOutput`].
 */
export function convert_ccfolia_character_json(ccfolia_json: string): string;

/**
 * Decodes a canonical TOML leaf literal string into a JS value.
 */
export function decode_toml_leaf(raw: string): any;

/**
 * Encodes a JS value into a canonical TOML leaf literal string.
 */
export function encode_toml_leaf(val: any): string;

/**
 * Evaluates effective `c-auth` permission bits against an 8-bit `postmask` (pure primitive FFI).
 */
export function eval_c_auth_bits(c_bits: number, postmask: number): number;

/**
 * Serializes a single scene's resolved messages into a canonical `[scene]` TOML document.
 */
export function export_scene_toml_val(scene_val: any): string;

/**
 * Renders a standalone Argenterie-styled HTML log document.
 */
export function export_standalone_html_val(req_val: any): string;

/**
 * Flattens a TOML string into a JSON object mapping dotted leaf keys to TOML value strings.
 */
export function flatten_toml_json(toml_str: string): string;

/**
 * Inspects a room/backup ZIP archive and returns a JSON map `old_user_id_hex -> dispname`.
 */
export function inspect_room_zip_accounts_json(zip_bytes: Uint8Array): string;

/**
 * Parses canonical `argenterie.character.profile` KV entries.
 */
export function parse_character_profile_val(entries_val: any, fallback_name: string): any;

/**
 * Parses canonical `argenterie.character.status` KV entries.
 */
export function parse_character_status_val(entries_val: any): any;

/**
 * Parses a manifest TOML body into a structured client-facing `ParsedManifestView` via `carte::manifest`.
 */
export function parse_manifest_val(manifest_id_raw: string, body: string, timestamp: number): any;

/**
 * Parses canonical `room_meta` TOML into `{ name, thumbnail? }`.
 */
export function parse_room_meta_val(raw: string): any;

/**
 * Parses canonical `argenterie.scene.tabletop` KV entries into a structured tabletop object.
 */
export function parse_tabletop_val(entries_val: any): any;

/**
 * Remaps user IDs across `manifests/*.toml`, `channels/*.toml`, and `account.toml` in a room
 * ZIP archive (`mapping_json` maps `old_user_id_hex -> new_user_id_hex` or `""` to remove),
 * optionally ensuring `ensure_owner_hex` holds room ownership in manifest 0.
 */
export function remap_room_zip_accounts_bytes(zip_bytes: Uint8Array, mapping_json: string, ensure_owner_hex?: string | null): Uint8Array;

/**
 * Renders a `Generast` AST JSON string (single node or array of nodes) into safe HTML.
 */
export function render_generast_html(ast_json: string): string;

/**
 * Renders a `Generast` AST JS value (array of nodes) directly into safe HTML.
 */
export function render_generast_nodes_val(nodes_val: any): string;

/**
 * Maps Jargon-declared status/parameter keys to canonical state leaf keys.
 */
export function resolve_character_status_snapshot_keys_val(declared_keys_val: any, char_manifest_id: string, all_status_keys_val: any): any;

/**
 * Resolves OverwrapMap (`Normal`/`Insert`/`Edit`/`Delete`) on raw catchup messages.
 */
export function resolve_overwrap_timeline_val(raw_items_val: any, channel_owner_ids_val: any, is_room_owner: boolean): any;

/**
 * Serializes a client-facing manifest object into canonical TOML via `carte::manifest`.
 */
export function serialize_manifest_val(manifest_val: any): string;

/**
 * Serializes a single resolved message into a canonical `[message]` TOML block.
 */
export function serialize_message_toml_val(msg_val: any): string;

/**
 * Serializes `{ name, thumbnail? }` into canonical `room_meta` TOML.
 */
export function serialize_room_meta_val(meta_val: any): string;

/**
 * Reconstructs a TOML document from a JSON object mapping dotted leaf keys to TOML value strings.
 */
export function unflatten_toml_json(entries_json: string): string;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly build_default_room_zip_bytes: (a: number, b: number, c: number, d: number, e: any) => [number, number, number, number];
    readonly build_metro_graph_json: (a: number, b: number) => [number, number, number, number];
    readonly build_tabletop_replace_diff_val: (a: any, b: any) => [number, number, number];
    readonly build_world_from_locks_val: (a: any, b: any, c: any) => [number, number, number];
    readonly convert_ccfolia_character_json: (a: number, b: number) => [number, number, number, number];
    readonly decode_toml_leaf: (a: number, b: number) => [number, number, number];
    readonly encode_toml_leaf: (a: any) => [number, number, number, number];
    readonly eval_c_auth_bits: (a: number, b: number) => number;
    readonly export_scene_toml_val: (a: any) => [number, number, number, number];
    readonly export_standalone_html_val: (a: any) => [number, number, number, number];
    readonly flatten_toml_json: (a: number, b: number) => [number, number, number, number];
    readonly inspect_room_zip_accounts_json: (a: number, b: number) => [number, number, number, number];
    readonly parse_character_profile_val: (a: any, b: number, c: number) => [number, number, number];
    readonly parse_character_status_val: (a: any) => [number, number, number];
    readonly parse_manifest_val: (a: number, b: number, c: number, d: number, e: number) => [number, number, number];
    readonly parse_room_meta_val: (a: number, b: number) => [number, number, number];
    readonly parse_tabletop_val: (a: any) => [number, number, number];
    readonly remap_room_zip_accounts_bytes: (a: number, b: number, c: number, d: number, e: number, f: number) => [number, number, number, number];
    readonly render_generast_html: (a: number, b: number) => [number, number, number, number];
    readonly render_generast_nodes_val: (a: any) => [number, number, number, number];
    readonly resolve_character_status_snapshot_keys_val: (a: any, b: number, c: number, d: any) => [number, number, number];
    readonly resolve_overwrap_timeline_val: (a: any, b: any, c: number) => [number, number, number];
    readonly serialize_manifest_val: (a: any) => [number, number, number, number];
    readonly serialize_message_toml_val: (a: any) => [number, number, number, number];
    readonly serialize_room_meta_val: (a: any) => [number, number, number, number];
    readonly unflatten_toml_json: (a: number, b: number) => [number, number, number, number];
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __wbindgen_exn_store: (a: number) => void;
    readonly __externref_table_alloc: () => number;
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
