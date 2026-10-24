/**
 * Types and interfaces for `@alhalte/pantry`.
 *
 * References:
 * - ARCHITECTURE.md: `## tin-rs`, `## alhalte-pantry`, `## alhalte-canner`
 * - Issue #302: pantryの役割の変更 (State管理・Log管理・Tin管理)
 */

/**
 * Encryption mode representation in the upper 4 bits of the Opener.
 */
export enum Encryption {
  /** 0000: Plaintext (unencrypted payload). */
  Plaintext = 0x0,
  /** 0001: Convergent encryption (BLAKE3 XOF 512, zero nonce AES-256-GCM-SIV). */
  Convergent = 0x1,
  /** 0010: Room key encryption (random 96-bit Nonce, AES-256-GCM-SIV). */
  RoomKey = 0x2,
}

/**
 * Compression algorithm representation in the lower 4 bits of the Opener.
 */
export enum Compression {
  /** 0000: No compression. */
  None = 0x0,
  /** 0001: Zstandard compression. */
  Zstd = 0x1,
  /** 0010: LZ4 block compression with prepended uncompressed size (u32 LE). */
  Lz4 = 0x2,
  /** 0011: Brotli compression. */
  Brotli = 0x3,
}

/**
 * Parsed Opener header (1 byte).
 */
export interface Opener {
  /** Upper 4 bits: encryption mode. */
  encryption: Encryption;
  /** Lower 4 bits: compression algorithm. */
  compression: Compression;
}

/**
 * Decrypted and decompressed Tin container.
 */
export interface DecryptedTin {
  /** 256-bit Tin ID as 64-character lowercase hex string. */
  tinId: string;
  /** Format identifier as 64-bit unsigned integer (u64 LE). */
  label: bigint;
  /** Raw payload bytes. */
  payload: Uint8Array;
  /** Opener metadata specifying original encryption and compression. */
  opener: Opener;
}

/**
 * Status of a Tin managed by `Pantry`.
 * - `"putted"`: Successfully stored in `alhalte-cellar` (or confirmed present).
 * - `"put-failed"`: Upload to `alhalte-cellar` failed; queued for retry when online recovers.
 */
export type ManagedTinStatus = 'putted' | 'put-failed';

/**
 * Response received when downloading a Tin from `alhalte-cellar`.
 */
export interface CellarResponse {
  /** Encrypted or plaintext wire bytes of the tin. */
  tinBytes: Uint8Array;
  /** Optional wrapped key (60 bytes: 12B nonce || 48B ciphertext) for convergent tins. */
  wrappedKey?: Uint8Array | null;
}

/**
 * Result returned when storing a Tin in `alhalte-cellar`.
 */
export interface CellarStoreResponse {
  /** 64-character hex Tin ID stored in cellar. */
  tinId: string;
  /** Handshake result (`upload_required` | `deduplicated` | `already_owned`). */
  result?: 'upload_required' | 'deduplicated' | 'already_owned';
}

/**
 * Client interface for communicating with `alhalte-cellar`.
 */
export interface CellarClient {
  /**
   * Downloads the raw tin wire bytes (and wrapped key if convergent) from cellar.
   *
   * @param tinId 64-character hex Tin ID or 32-byte Uint8Array.
   */
  fetchTin(tinId: string): Promise<CellarResponse>;

  /**
   * Uploads encoded tin wire bytes (and optional wrapped key) to cellar.
   *
   * @param tinId 64-character hex Tin ID.
   * @param tinBytes Wire format bytes.
   * @param wrappedKey Optional 60-byte wrapped key for convergent encryption.
   */
  storeTin?(
    tinId: string,
    tinBytes: Uint8Array,
    wrappedKey?: Uint8Array | null,
  ): Promise<CellarStoreResponse | void>;
}

/**
 * Pluggable cache storage adapter interface for pantry.
 * Supports CacheStorage, IndexedDB, and in-memory implementations.
 */
export interface PantryCacheAdapter {
  /**
   * Retrieves a cached decrypted Tin by its 64-character hex ID.
   */
  get(tinId: string): Promise<DecryptedTin | null>;

  /**
   * Stores a decrypted Tin in the cache.
   */
  set(tinId: string, tin: DecryptedTin): Promise<void>;

  /**
   * Checks if a Tin exists in the cache.
   */
  has(tinId: string): Promise<boolean>;

  /**
   * Removes a Tin from the cache.
   */
  delete(tinId: string): Promise<void>;

  /**
   * Clears all cached Tins.
   */
  clear(): Promise<void>;
}

// =========================================================================
// Scene State Management Types (Issue #302)
// =========================================================================

/**
 * Pending state operation held locally when transmission to `banquette` fails.
 */
export type PendingStateChange =
  | {
      type: 'update';
      sceneId: string;
      key: string;
      value: any;
    }
  | {
      type: 'delete';
      sceneId: string;
      key: string;
    };

/**
 * Change event emitted to scene state subscribers.
 */
export interface StateChangeEvent {
  /** Kind of state update received. */
  type: 'snapshot' | 'updated' | 'deleted';
  /** Target scene ID (e.g. `'/'`). */
  sceneId: string;
  /** Changed key (for `'updated'` and `'deleted'`). */
  key?: string;
  /** New value (for `'updated'`). */
  value?: any;
  /** Current full state record for the scene after applying the change. */
  state: Record<string, any>;
}

export type SceneStateChangeListener = (
  state: Record<string, any>,
  event: StateChangeEvent,
) => void;

export type GlobalStateChangeListener = (event: StateChangeEvent) => void;

/**
 * Result returned when the upper layer requests a state operation (UpdateState, DeleteState).
 */
export interface StateRequestResult {
  /** true if sent to banquette successfully; false if failed and queued into pendingChanges. */
  ok: boolean;
  /** Error encountered when sending failed. */
  error?: Error;
  /** Current list of pending state changes for the scene. */
  pendingChanges: PendingStateChange[];
}

// =========================================================================
// Scene Log Management Types (Issue #302)
// =========================================================================

/**
 * A log modification request queued locally when sending to `banquette` fails.
 */
export type PendingLogRequest<TEntry = any> =
  | {
      id: string;
      type: 'AppendLog';
      sceneId: string;
      entry: TEntry | null;
      createdAt: number;
    }
  | {
      id: string;
      type: 'EditLog';
      sceneId: string;
      chunkIndex: number;
      position: number;
      entry: TEntry;
      createdAt: number;
    }
  | {
      id: string;
      type: 'DeleteLog';
      sceneId: string;
      chunkIndex: number;
      position: number;
      createdAt: number;
    }
  | {
      id: string;
      type: 'RewindLog';
      sceneId: string;
      chunkIndex: number;
      position: number;
      createdAt: number;
    };

/**
 * Scene-scoped log representation in `Pantry` (mirrors `banquette` log concepts).
 */
export interface SceneLogState<TEntry = any> {
  /** Target scene identifier. */
  sceneId: string;
  /** Ordered list of 64-character hex `TinId`s pointing to frozen chunks. */
  biblio: string[];
  /** Current active (unfrozen) chunk entries (`null` is a deleted tombstone). */
  activeChunk: Array<TEntry | null>;
  /** Write head position within `activeChunk` (`0 <= head < chunkCapacity`). Rewinds to 0 when `activeChunk` freezes into `biblio`. */
  head: number;
  /** 2D head tuple `[chunkIndex, position]` matching `banquette`'s `LogBiblio.head`. */
  headTuple: [number, number];
  /** Capacity of a single chunk (`1 << chunkSizeExponent`). */
  chunkCapacity: number;
  /** Pending log requests held due to communication failures. */
  pendingRequests: PendingLogRequest<TEntry>[];
}

/**
 * Result returned when the upper layer requests sending a log operation (`AppendLog`, `EditLog`, `DeleteLog`, `RewindLog`).
 */
export interface LogRequestResult<TEntry = any> {
  /** `true` if sent to `banquette` successfully; `false` if failed and queued into `pendingRequests`. */
  ok: boolean;
  /** Error encountered when sending failed. */
  error?: Error;
  /** Current list of pending log requests for the scene. */
  pendingRequests: PendingLogRequest<TEntry>[];
}

/**
 * Notification payload delivered to log subscribers.
 */
export interface LogChangeEvent<TEntry = any> {
  /** Type of log update or error notification. */
  type:
    | 'append'
    | 'edit'
    | 'delete'
    | 'rewind'
    | 'sync'
    | 'chunk-frozen'
    | 'request-failed'
    | 'pending-flushed';
  /** Target scene ID. */
  sceneId: string;
  /** Snapshot of the scene's log state (`biblio`, `activeChunk`, `head`, `pendingRequests`). */
  log: SceneLogState<TEntry>;
  /** Populated when `type === 'request-failed'`. */
  error?: Error;
  /** Populated with the current reserved requests. */
  pendingRequests: PendingLogRequest<TEntry>[];
}

export type SceneLogChangeListener<TEntry = any> = (
  log: SceneLogState<TEntry>,
  event: LogChangeEvent<TEntry>,
) => void;

export type GlobalLogChangeListener<TEntry = any> = (
  event: LogChangeEvent<TEntry>,
) => void;

/**
 * Transport interface for communicating with `alhalte-banquette` over WebSocket / IPC.
 */
export interface BanquetteClient {
  /** Queries authoritative scene state from `banquette` (`QueryState`). */
  queryState?(sceneId: string): Promise<Record<string, any> | Map<string, any>>;
  /** Sends an `UpdateState` request to `banquette`. */
  updateState?(sceneId: string, key: string, value: any): Promise<any>;
  /** Sends a `DeleteState` request to `banquette`. */
  deleteState?(sceneId: string, key: string): Promise<any>;

  /** Queries authoritative `biblio` (`LogBiblioSnapshot`) for a scene from `banquette`. */
  queryLogBiblio?(
    sceneId: string,
  ): Promise<{ chunks?: string[]; biblio?: string[]; head?: [number, number] | { chunkIndex?: number; chunk_index?: number; position: number } | number; activeChunk?: any[] } | any>;
  /** Queries a specific log chunk (`LogChunkSnapshot`) for a scene from `banquette`. */
  queryLogChunk?(sceneId: string, chunkIndex: number): Promise<Array<any>>;

  /** Sends an `AppendLog` request to `banquette`. */
  appendLog?(sceneId: string, entry: any): Promise<any>;
  /** Sends an `EditLog` request to `banquette`. */
  editLog?(
    sceneId: string,
    chunkIndex: number,
    position: number,
    entry: any,
  ): Promise<any>;
  /** Sends a `DeleteLog` request to `banquette`. */
  deleteLog?(sceneId: string, chunkIndex: number, position: number): Promise<any>;
  /** Sends a `RewindLog` request to `banquette`. */
  rewindLog?(sceneId: string, chunkIndex: number, position: number): Promise<any>;

  /** Optional generic frame sender (used as fallback if specific methods are not provided). */
  sendFrame?(frame: Record<string, any>): Promise<any>;
}

/**
 * Options for configuring the `Pantry` instance.
 */
export interface PantryOptions {
  /**
   * Pluggable cache adapter. Defaults to `MemoryPantryCacheAdapter` in Node/SSR,
   * or auto-detected browser cache (`CacheStorage` / `IndexedDB`) when available.
   */
  cache?: PantryCacheAdapter;

  /**
   * Cellar client used to download and upload tins.
   */
  cellar?: CellarClient;

  /**
   * Banquette transport client used for scene State and Log synchronization.
   */
  banquette?: BanquetteClient;

  /**
   * 256-bit room key (32 bytes or 64 hex characters or URL/fragment with `#...`).
   * Can also be set dynamically or extracted from URL fragment.
   */
  roomKey?: string | Uint8Array | (() => string | Uint8Array | null | undefined);

  /**
   * Whether to remove ISO/IEC 7816-4 (PADMÉ) padding for RoomKey encrypted tins.
   * Defaults to `true`.
   */
  stripPadme?: boolean;

  /**
   * Exponent $N$ for log chunk capacity ($2^N$). Defaults to `8` (256 entries per chunk).
   */
  chunkSizeExponent?: number;

  /**
   * Explicit log chunk capacity override (defaults to `1 << chunkSizeExponent`).
   */
  chunkCapacity?: number;

  /**
   * Scene IDs to automatically synchronize at startup when `autoSyncOnStart` is true.
   */
  initialScenes?: string[];

  /**
   * If true, automatically runs initial log sync on construction for `initialScenes`.
   */
  autoSyncOnStart?: boolean;
}

/**
 * Options passed to `pantry.get()` / `pantry.getTin()`.
 */
export interface GetTinOptions {
  /**
   * Overrides the room key for this specific request.
   */
  roomKey?: string | Uint8Array;

  /**
   * Explicitly provided wrapped key (if not fetched from cellar).
   */
  wrappedKey?: Uint8Array | null;

  /**
   * Whether to bypass the cache and force fetching from cellar.
   */
  forceFetch?: boolean;

  /**
   * Whether to strip ISO/IEC 7816-4 (PADMÉ) padding on RoomKey decryption.
   */
  stripPadme?: boolean;
}

/**
 * Input accepted by `pantry.put()`.
 */
export type PutTinInput =
  | DecryptedTin
  | Uint8Array
  | Blob
  | {
      tinId?: string;
      label?: bigint;
      payload: Uint8Array | Blob;
      opener?: Opener;
      mediaType?: 'image' | 'audio' | 'raw';
      mimeType?: string;
      width?: number;
      height?: number;
      maxBitrateBps?: number;
    };

/**
 * Options passed to `pantry.put()`.
 */
export interface PutTinOptions {
  /** Explicit label (defaults to media label or `LABEL_NEED_NOT_KNOW`). */
  label?: bigint;
  /** Media kind hint (`'image'` -> WebP max 1920px, `'audio'` -> Opus max 128kbps). */
  mediaType?: 'image' | 'audio' | 'raw';
  /** MIME type hint (e.g. `'image/png'`, `'audio/wav'`). */
  mimeType?: string;
  /** Explicit source image width for conversion. */
  width?: number;
  /** Explicit source image height for conversion. */
  height?: number;
  /** Explicit max audio bitrate in bps (capped at 128_000). */
  maxBitrateBps?: number;
  /** Encryption mode (defaults to `Encryption.RoomKey` if a room key is available, else `Encryption.Plaintext`). */
  encryption?: Encryption;
  /** Compression mode (defaults to `Compression.Lz4`). */
  compression?: Compression;
  /** Room key override. */
  roomKey?: string | Uint8Array;
  /** Explicit 12-byte nonce for deterministic testing. */
  nonce?: Uint8Array;
  /** Explicit 12-byte wrapped key nonce for deterministic testing. */
  wrappedKeyNonce?: Uint8Array;
  /** Optional PADMÉ target padding length. */
  padmeTargetLength?: number;
  /** Whether to automatically detect and convert image/audio payloads (defaults to `true`). */
  convertMedia?: boolean;
}

/**
 * Result returned by `pantry.put()`.
 */
export interface PutTinResult {
  /** 64-character lowercase hex Tin ID. */
  tinId: string;
  /** Upload status (`"putted"` or `"put-failed"`). */
  status: ManagedTinStatus;
  /** Cached decrypted Tin representation. */
  tin: DecryptedTin;
  /** Encoded wire bytes. */
  wireBytes: Uint8Array;
  /** Wrapped key if convergent encryption was used. */
  wrappedKey?: Uint8Array;
  /** Whether the call was skipped because the Tin was already managed and `"putted"`. */
  skipped?: boolean;
  /** Error encountered if `status === "put-failed"`. */
  error?: Error;
}
