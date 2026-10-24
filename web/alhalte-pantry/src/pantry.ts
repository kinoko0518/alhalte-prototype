/**
 * The core `Pantry` client-side state, log, and tin storage manager.
 *
 * References:
 * - ARCHITECTURE.md: `## alhalte-pantry`, `## tin-rs`, `## alhalte-cellar`, `## alhalte-banquette`
 * - Issue #302: pantryの役割の変更 (State管理・Log管理・Tin管理)
 */

import { createDefaultCacheAdapter } from './cache/index.js';
import { decodeTin } from './codec.js';
import { encodeTin } from './encoder.js';
import {
  bytesToHex,
  computeBlake3Hash,
  hexToBytes,
  normalizeTinId,
  parseRoomKey,
} from './crypto.js';
import { CellarError, PantryError } from './errors.js';
import {
  LABEL_AUDIO_OPUS,
  LABEL_IMAGE_WEBP,
  LABEL_LOG_CHUNK,
  LABEL_NEED_NOT_KNOW,
} from './label.js';
import {
  convertAudioToOpus,
  convertImageToWebp,
  detectMediaKind,
  MAX_AUDIO_BITRATE_BPS,
} from './media.js';
import {
  Compression,
  Encryption,
  type BanquetteClient,
  type CellarClient,
  type DecryptedTin,
  type GetTinOptions,
  type GlobalLogChangeListener,
  type GlobalStateChangeListener,
  type LogChangeEvent,
  type LogRequestResult,
  type ManagedTinStatus,
  type PantryCacheAdapter,
  type PantryOptions,
  type PendingLogRequest,
  type PendingStateChange,
  type PutTinInput,
  type PutTinOptions,
  type PutTinResult,
  type SceneLogChangeListener,
  type SceneLogState,
  type SceneStateChangeListener,
  type StateChangeEvent,
  type StateRequestResult,
} from './types.js';

export class Pantry {
  private readonly cache: PantryCacheAdapter;
  private readonly cellar?: CellarClient;
  private readonly banquette?: BanquetteClient;
  private roomKeyProvider?: () => string | Uint8Array | null | undefined;
  private staticRoomKey: Uint8Array | null = null;
  private readonly stripPadme: boolean;
  private readonly defaultChunkCapacity: number;

  /**
   * Active in-flight download and decryption requests for request deduplication.
   * Maps 64-character hex tinId to the active Promise.
   */
  private readonly inFlightRequests = new Map<string, Promise<DecryptedTin>>();

  /**
   * Managed tin statuses ("putted" | "put-failed").
   */
  private readonly managedTinStatuses = new Map<string, ManagedTinStatus>();

  /**
   * Failed tin queue awaiting retry when online recovers.
   */
  private readonly failedTins = new Map<
    string,
    {
      tinId: string;
      wireBytes: Uint8Array;
      wrappedKey?: Uint8Array | null;
      tin: DecryptedTin;
    }
  >();

  /**
   * Scene-scoped state store: sceneId -> Map<key, any>
   */
  private readonly sceneStates = new Map<string, Map<string, any>>();

  /**
   * Pending state mutations: sceneId -> PendingStateChange[]
   */
  private readonly pendingStateChanges = new Map<string, PendingStateChange[]>();

  /**
   * State change listeners.
   */
  private readonly sceneStateListeners = new Map<string, Set<SceneStateChangeListener>>();
  private readonly globalStateListeners = new Set<GlobalStateChangeListener>();

  /**
   * Scene-scoped log store: sceneId -> SceneLogState
   */
  private readonly sceneLogs = new Map<string, SceneLogState>();

  /**
   * Log change listeners.
   */
  private readonly sceneLogListeners = new Map<string, Set<SceneLogChangeListener>>();
  private readonly globalLogListeners = new Set<GlobalLogChangeListener>();

  constructor(options?: PantryOptions) {
    this.cache = options?.cache ?? createDefaultCacheAdapter();
    this.cellar = options?.cellar;
    this.banquette = options?.banquette;
    this.stripPadme = options?.stripPadme !== false;

    if (options?.chunkCapacity) {
      this.defaultChunkCapacity = options.chunkCapacity;
    } else if (typeof options?.chunkSizeExponent === 'number') {
      this.defaultChunkCapacity = 1 << options.chunkSizeExponent;
    } else {
      this.defaultChunkCapacity = 256; // 1 << 8
    }

    if (options?.roomKey) {
      if (typeof options.roomKey === 'function') {
        this.roomKeyProvider = options.roomKey;
      } else {
        this.staticRoomKey = parseRoomKey(options.roomKey);
      }
    }

    if (options?.initialScenes) {
      for (const sceneId of options.initialScenes) {
        this.getOrCreateSceneLog(sceneId);
        if (!this.sceneStates.has(sceneId)) {
          this.sceneStates.set(sceneId, new Map());
        }
        if (options?.autoSyncOnStart && this.banquette) {
          void this.queryState(sceneId).catch(() => {});
          void this.syncLog(sceneId).catch(() => {});
        }
      }
    }
  }

  // =========================================================================
  // Room Key Management
  // =========================================================================

  /**
   * Sets or clears the active 256-bit room key.
   */
  setRoomKey(key: string | Uint8Array | null | undefined): void {
    if (!key) {
      this.staticRoomKey = null;
      this.roomKeyProvider = undefined;
    } else {
      this.staticRoomKey = parseRoomKey(key);
    }
  }

  /**
   * Sets a dynamic room key provider function (e.g. reading from URL fragment).
   */
  setRoomKeyProvider(provider: () => string | Uint8Array | null | undefined): void {
    this.roomKeyProvider = provider;
  }

  /**
   * Resolves the current 256-bit room key, checking:
   * 1. Explicit static room key
   * 2. Custom room key provider function
   * 3. Browser `window.location.hash` URL fragment if available
   */
  getRoomKey(): Uint8Array | null {
    if (this.staticRoomKey) {
      return this.staticRoomKey;
    }
    if (this.roomKeyProvider) {
      const provided = this.roomKeyProvider();
      if (provided) {
        return parseRoomKey(provided);
      }
    }
    if (
      typeof globalThis !== 'undefined' &&
      typeof (globalThis as any).location !== 'undefined' &&
      (globalThis as any).location.hash
    ) {
      try {
        return parseRoomKey((globalThis as any).location.hash);
      } catch {
        // Not a valid 32-byte key in hash
        return null;
      }
    }
    return null;
  }

  // =========================================================================
  // Tin Management (get, put, retry, status)
  // =========================================================================

  /**
   * Alias for `getTin`. Gets a decrypted Tin from cache or downloads from cellar.
   */
  async get(tinId: string | Uint8Array, options?: GetTinOptions): Promise<DecryptedTin> {
    return this.getTin(tinId, options);
  }

  /**
   * Gets a Tin by its ID.
   *
   * Flow:
   * 1. Checks pantry cache. If present, returns immediately.
   * 2. If a request for this Tin ID is already in flight, reuses the existing Promise.
   * 3. Downloads from `alhalte-cellar`.
   * 4. Decrypts and decompresses using the room key.
   * 5. Saves the decrypted Tin in the cache and returns it.
   */
  async getTin(tinId: string | Uint8Array, options?: GetTinOptions): Promise<DecryptedTin> {
    const { hex: hexId, bytes: idBytes } = normalizeTinId(tinId);

    // 1. Check browser / persistent cache (unless forceFetch is true)
    if (!options?.forceFetch) {
      const cached = await this.cache.get(hexId);
      if (cached) {
        this.managedTinStatuses.set(hexId, 'putted');
        return cached;
      }
    }

    // 2. In-flight request deduplication
    const inFlight = this.inFlightRequests.get(hexId);
    if (inFlight) {
      return inFlight;
    }

    // 3. Initiate download, decrypt, and cache task
    const task = (async () => {
      try {
        if (!this.cellar) {
          throw new CellarError(`Cannot fetch tin ${hexId}: no cellar client configured in Pantry`);
        }

        const cellarResponse = await this.cellar.fetchTin(hexId);
        const wrappedKey = options?.wrappedKey ?? cellarResponse.wrappedKey;

        // Resolve room key
        let roomKey: Uint8Array | null = null;
        if (options?.roomKey) {
          roomKey = parseRoomKey(options.roomKey);
        } else {
          roomKey = this.getRoomKey();
        }

        // Decrypt and decompress
        const decrypted = decodeTin(cellarResponse.tinBytes, {
          roomKey,
          wrappedKey,
          expectedTinId: idBytes,
          stripPadme: options?.stripPadme ?? this.stripPadme,
        });

        // Store into pantry cache
        await this.cache.set(hexId, decrypted);
        this.managedTinStatuses.set(hexId, 'putted');

        return decrypted;
      } finally {
        this.inFlightRequests.delete(hexId);
      }
    })();

    this.inFlightRequests.set(hexId, task);
    return task;
  }

  /**
   * Ingests, optionally converts (WebP max 1920px / Opus max 128kbps), encodes,
   * caches, and stores a Tin in `alhalte-cellar`.
   *
   * - If already managed and `"putted"`, skips re-uploading (returns `skipped: true`).
   * - If upload fails, sets status to `"put-failed"` and records in retry queue.
   */
  async put(input: PutTinInput, options?: PutTinOptions): Promise<PutTinResult> {
    // Case 1: Input is already a DecryptedTin
    if (
      input &&
      typeof input === 'object' &&
      'tinId' in input &&
      'opener' in input &&
      'label' in input &&
      'payload' in input &&
      typeof (input as any).tinId === 'string'
    ) {
      const decrypted = input as DecryptedTin;
      const { hex: hexId } = normalizeTinId(decrypted.tinId);

      // Check if already managed and putted
      if (this.managedTinStatuses.get(hexId) === 'putted') {
        await this.cache.set(hexId, decrypted);
        return {
          tinId: hexId,
          status: 'putted',
          tin: decrypted,
          wireBytes: new Uint8Array(),
          skipped: true,
        };
      }

      await this.cache.set(hexId, decrypted);

      const roomKey = options?.roomKey ? parseRoomKey(options.roomKey) : this.getRoomKey();
      const encoded = await encodeTin(
        { label: decrypted.label, payload: decrypted.payload },
        decrypted.opener.encryption,
        decrypted.opener.compression,
        {
          roomKey: roomKey ?? undefined,
          nonce: options?.nonce,
          wrappedKeyNonce: options?.wrappedKeyNonce,
          padmeTargetLength: options?.padmeTargetLength,
        },
      );

      return this.uploadToCellar(hexId, encoded.wireBytes, encoded.wrappedKey, decrypted);
    }

    // Case 2: Raw bytes, Blob, or object { payload, label?, ... }
    let rawBytes: Uint8Array;
    let explicitLabel = options?.label;
    let explicitMediaType = options?.mediaType;
    let explicitMimeType = options?.mimeType;
    let explicitWidth = options?.width;
    let explicitHeight = options?.height;
    let explicitMaxBitrate = options?.maxBitrateBps;

    if (input instanceof Uint8Array) {
      rawBytes = input;
    } else if (typeof (input as any)?.arrayBuffer === 'function') {
      rawBytes = new Uint8Array(await (input as Blob).arrayBuffer());
      if ((input as any).type && !explicitMimeType) {
        explicitMimeType = (input as any).type;
      }
    } else if (input && typeof input === 'object' && 'payload' in input) {
      const obj = input as any;
      if (obj.label !== undefined && explicitLabel === undefined) explicitLabel = obj.label;
      if (obj.mediaType && !explicitMediaType) explicitMediaType = obj.mediaType;
      if (obj.mimeType && !explicitMimeType) explicitMimeType = obj.mimeType;
      if (obj.width && !explicitWidth) explicitWidth = obj.width;
      if (obj.height && !explicitHeight) explicitHeight = obj.height;
      if (obj.maxBitrateBps && !explicitMaxBitrate) explicitMaxBitrate = obj.maxBitrateBps;

      if (obj.payload instanceof Uint8Array) {
        rawBytes = obj.payload;
      } else if (typeof obj.payload?.arrayBuffer === 'function') {
        rawBytes = new Uint8Array(await obj.payload.arrayBuffer());
      } else {
        throw new PantryError('Unsupported payload type in put()');
      }
    } else {
      throw new PantryError('Invalid input provided to put()');
    }

    // Media conversion (images -> WebP max 1920px, audio -> Opus max 128kbps)
    const convert = options?.convertMedia !== false;
    let finalPayload = rawBytes;
    let mediaKind = explicitMediaType;
    if (!mediaKind && convert) {
      mediaKind = detectMediaKind(rawBytes, explicitMimeType);
    }

    let finalLabel = explicitLabel;

    if (convert && mediaKind === 'image') {
      const converted = await convertImageToWebp(rawBytes, {
        width: explicitWidth,
        height: explicitHeight,
      });
      finalPayload = converted.bytes;
      if (finalLabel === undefined) {
        finalLabel = LABEL_IMAGE_WEBP;
      }
    } else if (convert && mediaKind === 'audio') {
      const converted = await convertAudioToOpus(rawBytes, {
        maxBitrateBps: explicitMaxBitrate ?? MAX_AUDIO_BITRATE_BPS,
      });
      finalPayload = converted.bytes;
      if (finalLabel === undefined) {
        finalLabel = LABEL_AUDIO_OPUS;
      }
    } else {
      if (finalLabel === undefined) {
        finalLabel = LABEL_NEED_NOT_KNOW;
      }
    }

    // Encryption & Compression selection
    const roomKey = options?.roomKey ? parseRoomKey(options.roomKey) : this.getRoomKey();
    const encryption = options?.encryption ?? (roomKey ? Encryption.RoomKey : Encryption.Plaintext);
    const compression = options?.compression ?? Compression.Lz4;

    const encoded = await encodeTin(
      { label: finalLabel, payload: finalPayload },
      encryption,
      compression,
      {
        roomKey: roomKey ?? undefined,
        nonce: options?.nonce,
        wrappedKeyNonce: options?.wrappedKeyNonce,
        padmeTargetLength: options?.padmeTargetLength,
      },
    );

    const tinIdHex = encoded.tinIdHex;
    const decryptedTin: DecryptedTin = {
      tinId: tinIdHex,
      label: finalLabel,
      payload: finalPayload,
      opener: { encryption, compression },
    };

    // Store decrypted tin into cache
    await this.cache.set(tinIdHex, decryptedTin);

    // If already putted, skip uploading
    if (this.managedTinStatuses.get(tinIdHex) === 'putted') {
      return {
        tinId: tinIdHex,
        status: 'putted',
        tin: decryptedTin,
        wireBytes: encoded.wireBytes,
        wrappedKey: encoded.wrappedKey,
        skipped: true,
      };
    }

    return this.uploadToCellar(tinIdHex, encoded.wireBytes, encoded.wrappedKey, decryptedTin);
  }

  private async uploadToCellar(
    tinIdHex: string,
    wireBytes: Uint8Array,
    wrappedKey: Uint8Array | undefined,
    tin: DecryptedTin,
  ): Promise<PutTinResult> {
    if (!this.cellar || typeof this.cellar.storeTin !== 'function') {
      this.managedTinStatuses.set(tinIdHex, 'putted');
      return { tinId: tinIdHex, status: 'putted', tin, wireBytes, wrappedKey };
    }

    try {
      await this.cellar.storeTin(tinIdHex, wireBytes, wrappedKey);
      this.managedTinStatuses.set(tinIdHex, 'putted');
      this.failedTins.delete(tinIdHex);
      return {
        tinId: tinIdHex,
        status: 'putted',
        tin,
        wireBytes,
        wrappedKey,
      };
    } catch (err: any) {
      this.managedTinStatuses.set(tinIdHex, 'put-failed');
      this.failedTins.set(tinIdHex, {
        tinId: tinIdHex,
        wireBytes,
        wrappedKey,
        tin,
      });
      return {
        tinId: tinIdHex,
        status: 'put-failed',
        tin,
        wireBytes,
        wrappedKey,
        error: err instanceof Error ? err : new Error(String(err)),
      };
    }
  }

  /**
   * Manually stores a decrypted Tin in the cache (alias to `put(tin)`).
   */
  async putTin(tin: DecryptedTin): Promise<void> {
    await this.put(tin);
  }

  /**
   * Checks whether the Tin exists in the cache without downloading from cellar.
   */
  async hasTin(tinId: string | Uint8Array): Promise<boolean> {
    const { hex: hexId } = normalizeTinId(tinId);
    return this.cache.has(hexId);
  }

  /**
   * Removes a Tin from the cache.
   */
  async deleteTin(tinId: string | Uint8Array): Promise<void> {
    const { hex: hexId } = normalizeTinId(tinId);
    this.managedTinStatuses.delete(hexId);
    this.failedTins.delete(hexId);
    await this.cache.delete(hexId);
  }

  /**
   * Clears the entire pantry cache.
   */
  async clearCache(): Promise<void> {
    this.managedTinStatuses.clear();
    this.failedTins.clear();
    await this.cache.clear();
  }

  /**
   * Queries the status of a managed Tin ("putted", "put-failed", or "unknown").
   */
  getTinStatus(tinId: string | Uint8Array): ManagedTinStatus | 'unknown' {
    const { hex: hexId } = normalizeTinId(tinId);
    return this.managedTinStatuses.get(hexId) ?? 'unknown';
  }

  /**
   * Retries uploading all "put-failed" Tins to cellar. Called automatically during online recovery.
   */
  async retryFailedTins(): Promise<{ succeeded: string[]; failed: string[] }> {
    const succeeded: string[] = [];
    const failed: string[] = [];

    if (!this.cellar || typeof this.cellar.storeTin !== 'function') {
      return { succeeded, failed };
    }

    const items = Array.from(this.failedTins.values());
    for (const item of items) {
      try {
        await this.cellar.storeTin(item.tinId, item.wireBytes, item.wrappedKey);
        this.managedTinStatuses.set(item.tinId, 'putted');
        this.failedTins.delete(item.tinId);
        succeeded.push(item.tinId);
      } catch {
        failed.push(item.tinId);
      }
    }

    return { succeeded, failed };
  }

  /**
   * Retries uploading a specific failed Tin.
   */
  async retryFailedTin(tinId: string | Uint8Array): Promise<boolean> {
    const { hex: hexId } = normalizeTinId(tinId);
    const item = this.failedTins.get(hexId);
    if (!item || !this.cellar || typeof this.cellar.storeTin !== 'function') {
      return false;
    }
    try {
      await this.cellar.storeTin(item.tinId, item.wireBytes, item.wrappedKey);
      this.managedTinStatuses.set(item.tinId, 'putted');
      this.failedTins.delete(item.tinId);
      return true;
    } catch {
      return false;
    }
  }

  /**
   * Number of currently pending in-flight requests.
   */
  get inFlightCount(): number {
    return this.inFlightRequests.size;
  }

  // =========================================================================
  // Scene State Management (Issue #301 / #302)
  // =========================================================================

  /**
   * Retrieves the current scene state or a single key value.
   */
  getState(sceneId: string, key?: string): any {
    const map = this.sceneStates.get(sceneId);
    if (!map) {
      return key !== undefined ? undefined : {};
    }
    if (key !== undefined) {
      return map.get(key);
    }
    return Object.fromEntries(map.entries());
  }

  /**
   * Retrieves the internal Map representation for a scene.
   */
  getStateMap(sceneId: string): Map<string, any> {
    let map = this.sceneStates.get(sceneId);
    if (!map) {
      map = new Map();
      this.sceneStates.set(sceneId, map);
    }
    return map;
  }

  /**
   * Checks whether state is currently loaded for a scene.
   */
  hasSceneState(sceneId: string): boolean {
    return this.sceneStates.has(sceneId);
  }

  /**
   * Returns locally queued pending state operations.
   */
  getPendingStateChanges(sceneId?: string): PendingStateChange[] {
    if (sceneId !== undefined) {
      return [...(this.pendingStateChanges.get(sceneId) ?? [])];
    }
    const all: PendingStateChange[] = [];
    for (const changes of this.pendingStateChanges.values()) {
      all.push(...changes);
    }
    return all;
  }

  /**
   * Queries authoritative scene state from `banquette` and updates local state.
   */
  async queryState(sceneId: string): Promise<Record<string, any>> {
    if (!this.banquette) {
      return this.getState(sceneId);
    }

    let snapshot: any;
    if (typeof this.banquette.queryState === 'function') {
      snapshot = await this.banquette.queryState(sceneId);
    } else if (typeof this.banquette.sendFrame === 'function') {
      snapshot = await this.banquette.sendFrame({ type: 'QueryState', sceneId });
    }

    if (snapshot) {
      this.handleStateSnapshot(sceneId, snapshot);
    }

    return this.getState(sceneId);
  }

  /**
   * Inbound: applies a StateSnapshot frame from `banquette`, replacing the local scene state
   * and notifying subscribers.
   */
  handleStateSnapshot(
    sceneId: string,
    snapshot: Record<string, any> | Map<string, any>,
  ): void {
    const map = this.getStateMap(sceneId);
    map.clear();

    if (snapshot instanceof Map) {
      for (const [k, v] of snapshot.entries()) {
        map.set(k, v);
      }
    } else if (snapshot && typeof snapshot === 'object') {
      for (const [k, v] of Object.entries(snapshot)) {
        map.set(k, v);
      }
    }

    const stateObj = Object.fromEntries(map.entries());
    const event: StateChangeEvent = {
      type: 'snapshot',
      sceneId,
      state: stateObj,
    };
    this.notifyStateListeners(sceneId, stateObj, event);
  }

  /**
   * Inbound: applies a StateUpdated frame from `banquette` and notifies subscribers.
   */
  handleStateUpdated(sceneId: string, key: string, value: any): void {
    const map = this.getStateMap(sceneId);
    map.set(key, value);
    const stateObj = Object.fromEntries(map.entries());
    const event: StateChangeEvent = {
      type: 'updated',
      sceneId,
      key,
      value,
      state: stateObj,
    };
    this.notifyStateListeners(sceneId, stateObj, event);
  }

  /**
   * Inbound: applies a StateDeleted frame from `banquette` and notifies subscribers.
   */
  handleStateDeleted(sceneId: string, key: string): void {
    const map = this.getStateMap(sceneId);
    map.delete(key);
    const stateObj = Object.fromEntries(map.entries());
    const event: StateChangeEvent = {
      type: 'deleted',
      sceneId,
      key,
      state: stateObj,
    };
    this.notifyStateListeners(sceneId, stateObj, event);
  }

  /**
   * Outbound: requests updating a state key on `banquette`.
   * On success: does NOT update local state immediately (waits for server broadcast/ack).
   * On failure: holds the change locally in pendingStateChanges for retry on online recovery.
   */
  async updateState(sceneId: string, key: string, value: any): Promise<StateRequestResult> {
    if (this.banquette) {
      try {
        if (typeof this.banquette.updateState === 'function') {
          await this.banquette.updateState(sceneId, key, value);
        } else if (typeof this.banquette.sendFrame === 'function') {
          await this.banquette.sendFrame({ type: 'UpdateState', sceneId, key, value });
        }
        return {
          ok: true,
          pendingChanges: this.getPendingStateChanges(sceneId),
        };
      } catch (err: any) {
        this.queuePendingStateChange({ type: 'update', sceneId, key, value });
        return {
          ok: false,
          error: err instanceof Error ? err : new Error(String(err)),
          pendingChanges: this.getPendingStateChanges(sceneId),
        };
      }
    }

    const err = new PantryError('No banquette transport client configured for updateState');
    this.queuePendingStateChange({ type: 'update', sceneId, key, value });
    return {
      ok: false,
      error: err,
      pendingChanges: this.getPendingStateChanges(sceneId),
    };
  }

  /**
   * Outbound: requests deleting a state key on `banquette`.
   * On success: does NOT update local state immediately (waits for broadcast).
   * On failure: holds the deletion locally in pendingStateChanges for retry.
   */
  async deleteState(sceneId: string, key: string): Promise<StateRequestResult> {
    if (this.banquette) {
      try {
        if (typeof this.banquette.deleteState === 'function') {
          await this.banquette.deleteState(sceneId, key);
        } else if (typeof this.banquette.sendFrame === 'function') {
          await this.banquette.sendFrame({ type: 'DeleteState', sceneId, key });
        }
        return {
          ok: true,
          pendingChanges: this.getPendingStateChanges(sceneId),
        };
      } catch (err: any) {
        this.queuePendingStateChange({ type: 'delete', sceneId, key });
        return {
          ok: false,
          error: err instanceof Error ? err : new Error(String(err)),
          pendingChanges: this.getPendingStateChanges(sceneId),
        };
      }
    }

    const err = new PantryError('No banquette transport client configured for deleteState');
    this.queuePendingStateChange({ type: 'delete', sceneId, key });
    return {
      ok: false,
      error: err,
      pendingChanges: this.getPendingStateChanges(sceneId),
    };
  }

  private queuePendingStateChange(change: PendingStateChange): void {
    let list = this.pendingStateChanges.get(change.sceneId);
    if (!list) {
      list = [];
      this.pendingStateChanges.set(change.sceneId, list);
    }
    list.push(change);
  }

  /**
   * Retries sending locally pending state operations in FIFO order.
   */
  async flushPendingStateChanges(sceneId?: string): Promise<PendingStateChange[]> {
    if (!this.banquette) {
      return this.getPendingStateChanges(sceneId);
    }

    const scenes = sceneId !== undefined ? [sceneId] : Array.from(this.pendingStateChanges.keys());

    for (const sId of scenes) {
      const list = this.pendingStateChanges.get(sId);
      if (!list || list.length === 0) continue;

      const remaining: PendingStateChange[] = [];
      for (const change of list) {
        try {
          if (change.type === 'update') {
            if (typeof this.banquette.updateState === 'function') {
              await this.banquette.updateState(change.sceneId, change.key, change.value);
            } else if (typeof this.banquette.sendFrame === 'function') {
              await this.banquette.sendFrame({
                type: 'UpdateState',
                sceneId: change.sceneId,
                key: change.key,
                value: change.value,
              });
            }
          } else {
            if (typeof this.banquette.deleteState === 'function') {
              await this.banquette.deleteState(change.sceneId, change.key);
            } else if (typeof this.banquette.sendFrame === 'function') {
              await this.banquette.sendFrame({
                type: 'DeleteState',
                sceneId: change.sceneId,
                key: change.key,
              });
            }
          }
        } catch {
          remaining.push(change);
        }
      }

      if (remaining.length === 0) {
        this.pendingStateChanges.delete(sId);
      } else {
        this.pendingStateChanges.set(sId, remaining);
      }
    }

    return this.getPendingStateChanges(sceneId);
  }

  /**
   * Subscribes to state updates for a specific scene.
   */
  subscribeState(sceneId: string, listener: SceneStateChangeListener): () => void {
    let set = this.sceneStateListeners.get(sceneId);
    if (!set) {
      set = new Set();
      this.sceneStateListeners.set(sceneId, set);
    }
    set.add(listener);
    return () => {
      set?.delete(listener);
      if (set?.size === 0) {
        this.sceneStateListeners.delete(sceneId);
      }
    };
  }

  /**
   * Subscribes to global state updates across all scenes.
   */
  subscribeGlobalState(listener: GlobalStateChangeListener): () => void {
    this.globalStateListeners.add(listener);
    return () => {
      this.globalStateListeners.delete(listener);
    };
  }

  private notifyStateListeners(
    sceneId: string,
    state: Record<string, any>,
    event: StateChangeEvent,
  ): void {
    const listeners = this.sceneStateListeners.get(sceneId);
    if (listeners) {
      for (const listener of listeners) {
        try {
          listener(state, event);
        } catch {
          // Prevent listener errors from breaking pantry flow
        }
      }
    }
    for (const listener of this.globalStateListeners) {
      try {
        listener(event);
      } catch {
        // Prevent listener errors
      }
    }
  }

  // =========================================================================
  // Scene Log Management (biblio, active chunk, head, rewind, pending queue)
  // =========================================================================

  private getOrCreateSceneLog(sceneId: string): SceneLogState {
    let log = this.sceneLogs.get(sceneId);
    if (!log) {
      log = {
        sceneId,
        biblio: [],
        activeChunk: [],
        head: 0,
        headTuple: [0, 0],
        chunkCapacity: this.defaultChunkCapacity,
        pendingRequests: [],
      };
      this.sceneLogs.set(sceneId, log);
    }
    return log;
  }

  /**
   * Retrieves the current log state for a scene.
   */
  getLogState(sceneId: string): SceneLogState {
    const log = this.getOrCreateSceneLog(sceneId);
    return {
      sceneId: log.sceneId,
      biblio: [...log.biblio],
      activeChunk: [...log.activeChunk],
      head: log.head,
      headTuple: [log.headTuple[0], log.headTuple[1]],
      chunkCapacity: log.chunkCapacity,
      pendingRequests: [...log.pendingRequests],
    };
  }

  /**
   * Retrieves locally held pending log requests.
   */
  getPendingLogRequests(sceneId?: string): PendingLogRequest[] {
    if (sceneId !== undefined) {
      const log = this.sceneLogs.get(sceneId);
      return log ? [...log.pendingRequests] : [];
    }
    const all: PendingLogRequest[] = [];
    for (const log of this.sceneLogs.values()) {
      all.push(...log.pendingRequests);
    }
    return all;
  }

  private computeFrozenChunkTinId(
    sceneId: string,
    chunkIndex: number,
    entries: any[],
  ): string {
    const data = new TextEncoder().encode(
      JSON.stringify({ sceneId, chunkIndex, entries }),
    );
    const hash = computeBlake3Hash(data);
    return bytesToHex(hash);
  }

  /**
   * Inbound: applies an AppendLog / LogEventAppended frame.
   * If activeChunk exceeds chunkCapacity, freezes the current activeChunk into biblio
   * and rewinds the write head to 0.
   */
  handleAppendLog(sceneId: string, entry: any): void {
    const log = this.getOrCreateSceneLog(sceneId);

    if (log.activeChunk.length >= log.chunkCapacity) {
      // Freeze current chunk into biblio
      const chunkIndex = log.biblio.length;
      const frozenTinId = this.computeFrozenChunkTinId(
        sceneId,
        chunkIndex,
        log.activeChunk,
      );
      log.biblio.push(frozenTinId);

      // Start new active chunk
      log.activeChunk = [entry];
      log.head = 1;
      log.headTuple = [log.biblio.length, 1];

      const frozenEvent: LogChangeEvent = {
        type: 'chunk-frozen',
        sceneId,
        log: this.getLogState(sceneId),
        pendingRequests: [...log.pendingRequests],
      };
      this.notifyLogListeners(sceneId, log, frozenEvent);

      const appendEvent: LogChangeEvent = {
        type: 'append',
        sceneId,
        log: this.getLogState(sceneId),
        pendingRequests: [...log.pendingRequests],
      };
      this.notifyLogListeners(sceneId, log, appendEvent);
    } else {
      log.activeChunk.push(entry);
      log.head = log.activeChunk.length;
      log.headTuple = [log.biblio.length, log.head];

      const appendEvent: LogChangeEvent = {
        type: 'append',
        sceneId,
        log: this.getLogState(sceneId),
        pendingRequests: [...log.pendingRequests],
      };
      this.notifyLogListeners(sceneId, log, appendEvent);
    }
  }

  /**
   * Inbound: applies an EditLog / LogEventEdited frame.
   */
  handleEditLog(sceneId: string, chunkIndex: number, position: number, entry: any): void {
    const log = this.getOrCreateSceneLog(sceneId);
    if (chunkIndex === log.biblio.length) {
      if (position < log.activeChunk.length) {
        log.activeChunk[position] = entry;
      }
    }
    const event: LogChangeEvent = {
      type: 'edit',
      sceneId,
      log: this.getLogState(sceneId),
      pendingRequests: [...log.pendingRequests],
    };
    this.notifyLogListeners(sceneId, log, event);
  }

  /**
   * Inbound: applies a DeleteLog / LogEventDeleted frame (sets tombstone null).
   */
  handleDeleteLog(sceneId: string, chunkIndex: number, position: number): void {
    const log = this.getOrCreateSceneLog(sceneId);
    if (chunkIndex === log.biblio.length) {
      if (position < log.activeChunk.length) {
        log.activeChunk[position] = null;
      }
    }
    const event: LogChangeEvent = {
      type: 'delete',
      sceneId,
      log: this.getLogState(sceneId),
      pendingRequests: [...log.pendingRequests],
    };
    this.notifyLogListeners(sceneId, log, event);
  }

  /**
   * Inbound: applies a RewindLog / LogEventRewound frame.
   * Rewinds write head and biblio / activeChunk.
   */
  handleRewindLog(sceneId: string, chunkIndex: number, position: number): void {
    const log = this.getOrCreateSceneLog(sceneId);
    if (chunkIndex < log.biblio.length) {
      log.biblio = log.biblio.slice(0, chunkIndex);
      log.activeChunk = log.activeChunk.slice(0, position);
      log.head = position;
      log.headTuple = [chunkIndex, position];
    } else {
      log.activeChunk = log.activeChunk.slice(0, position);
      log.head = position;
      log.headTuple = [log.biblio.length, position];
    }
    const event: LogChangeEvent = {
      type: 'rewind',
      sceneId,
      log: this.getLogState(sceneId),
      pendingRequests: [...log.pendingRequests],
    };
    this.notifyLogListeners(sceneId, log, event);
  }

  /**
   * Inbound: applies a LogBiblioSnapshot frame.
   */
  handleLogBiblioSnapshot(sceneId: string, snapshot: any): void {
    const log = this.getOrCreateSceneLog(sceneId);
    if (Array.isArray(snapshot.chunks)) {
      log.biblio = [...snapshot.chunks];
    } else if (Array.isArray(snapshot.biblio)) {
      log.biblio = [...snapshot.biblio];
    }
    if (Array.isArray(snapshot.activeChunk)) {
      log.activeChunk = [...snapshot.activeChunk];
    }

    if (Array.isArray(snapshot.head)) {
      log.headTuple = [snapshot.head[0], snapshot.head[1]];
      log.head = snapshot.head[1];
    } else if (snapshot.head && typeof snapshot.head === 'object') {
      const cIdx = snapshot.head.chunkIndex ?? snapshot.head.chunk_index ?? log.biblio.length;
      const pos = snapshot.head.position ?? 0;
      log.headTuple = [cIdx, pos];
      log.head = pos;
    } else if (typeof snapshot.head === 'number') {
      log.head = snapshot.head;
      log.headTuple = [log.biblio.length, snapshot.head];
    } else {
      log.head = log.activeChunk.length;
      log.headTuple = [log.biblio.length, log.head];
    }

    const event: LogChangeEvent = {
      type: 'sync',
      sceneId,
      log: this.getLogState(sceneId),
      pendingRequests: [...log.pendingRequests],
    };
    this.notifyLogListeners(sceneId, log, event);
  }

  /**
   * Generic router for incoming `alhalte-banquette` WebSocket / IPC frames.
   */
  handleBanquetteMessage(frame: Record<string, any>): void {
    if (!frame || typeof frame !== 'object') return;
    const type = frame.type || Object.keys(frame)[0];
    const payload = frame.type ? frame : (frame as any)[type];

    const sceneId = payload?.sceneId || payload?.scene_id || '/';

    if (type === 'StateSnapshot') {
      this.handleStateSnapshot(sceneId, payload.state || payload);
    } else if (type === 'StateUpdated' || type === 'UpdateState') {
      this.handleStateUpdated(sceneId, payload.key, payload.value);
    } else if (type === 'StateDeleted' || type === 'DeleteState') {
      this.handleStateDeleted(sceneId, payload.key);
    } else if (type === 'LogBiblioSnapshot') {
      this.handleLogBiblioSnapshot(sceneId, payload);
    } else if (type === 'LogEventAppended' || type === 'AppendLog') {
      this.handleAppendLog(sceneId, payload.entry);
    } else if (type === 'LogEventEdited' || type === 'EditLog') {
      const cIdx = payload.chunkIndex ?? payload.chunk_index ?? 0;
      this.handleEditLog(sceneId, cIdx, payload.position, payload.entry);
    } else if (type === 'LogEventDeleted' || type === 'DeleteLog') {
      const cIdx = payload.chunkIndex ?? payload.chunk_index ?? 0;
      this.handleDeleteLog(sceneId, cIdx, payload.position);
    } else if (type === 'LogEventRewound' || type === 'RewindLog') {
      const cIdx = payload.chunkIndex ?? payload.chunk_index ?? 0;
      this.handleRewindLog(sceneId, cIdx, payload.position);
    }
  }

  /**
   * Outbound: requests appending an entry to the scene log.
   * If sending fails, queues the request to pendingRequests and emits request-failed.
   */
  async appendLog(sceneId: string, entry: any): Promise<LogRequestResult> {
    const log = this.getOrCreateSceneLog(sceneId);

    if (this.banquette) {
      try {
        if (typeof this.banquette.appendLog === 'function') {
          await this.banquette.appendLog(sceneId, entry);
        } else if (typeof this.banquette.sendFrame === 'function') {
          await this.banquette.sendFrame({ type: 'AppendLog', sceneId, entry });
        }
        return {
          ok: true,
          pendingRequests: [...log.pendingRequests],
        };
      } catch (err: any) {
        return this.queuePendingLog(log, {
          id: this.generateRequestId(),
          type: 'AppendLog',
          sceneId,
          entry,
          createdAt: Date.now(),
        }, err);
      }
    }

    return this.queuePendingLog(
      log,
      {
        id: this.generateRequestId(),
        type: 'AppendLog',
        sceneId,
        entry,
        createdAt: Date.now(),
      },
      new PantryError('No banquette transport client configured for appendLog'),
    );
  }

  /**
   * Outbound: requests editing a log entry.
   */
  async editLog(
    sceneId: string,
    chunkIndex: number,
    position: number,
    entry: any,
  ): Promise<LogRequestResult> {
    const log = this.getOrCreateSceneLog(sceneId);

    if (this.banquette) {
      try {
        if (typeof this.banquette.editLog === 'function') {
          await this.banquette.editLog(sceneId, chunkIndex, position, entry);
        } else if (typeof this.banquette.sendFrame === 'function') {
          await this.banquette.sendFrame({
            type: 'EditLog',
            sceneId,
            chunkIndex,
            position,
            entry,
          });
        }
        return {
          ok: true,
          pendingRequests: [...log.pendingRequests],
        };
      } catch (err: any) {
        return this.queuePendingLog(log, {
          id: this.generateRequestId(),
          type: 'EditLog',
          sceneId,
          chunkIndex,
          position,
          entry,
          createdAt: Date.now(),
        }, err);
      }
    }

    return this.queuePendingLog(
      log,
      {
        id: this.generateRequestId(),
        type: 'EditLog',
        sceneId,
        chunkIndex,
        position,
        entry,
        createdAt: Date.now(),
      },
      new PantryError('No banquette transport client configured for editLog'),
    );
  }

  /**
   * Outbound: requests deleting a log entry.
   */
  async deleteLog(
    sceneId: string,
    chunkIndex: number,
    position: number,
  ): Promise<LogRequestResult> {
    const log = this.getOrCreateSceneLog(sceneId);

    if (this.banquette) {
      try {
        if (typeof this.banquette.deleteLog === 'function') {
          await this.banquette.deleteLog(sceneId, chunkIndex, position);
        } else if (typeof this.banquette.sendFrame === 'function') {
          await this.banquette.sendFrame({
            type: 'DeleteLog',
            sceneId,
            chunkIndex,
            position,
          });
        }
        return {
          ok: true,
          pendingRequests: [...log.pendingRequests],
        };
      } catch (err: any) {
        return this.queuePendingLog(log, {
          id: this.generateRequestId(),
          type: 'DeleteLog',
          sceneId,
          chunkIndex,
          position,
          createdAt: Date.now(),
        }, err);
      }
    }

    return this.queuePendingLog(
      log,
      {
        id: this.generateRequestId(),
        type: 'DeleteLog',
        sceneId,
        chunkIndex,
        position,
        createdAt: Date.now(),
      },
      new PantryError('No banquette transport client configured for deleteLog'),
    );
  }

  /**
   * Outbound: requests rewinding the log head.
   */
  async rewindLog(
    sceneId: string,
    chunkIndex: number,
    position: number,
  ): Promise<LogRequestResult> {
    const log = this.getOrCreateSceneLog(sceneId);

    if (this.banquette) {
      try {
        if (typeof this.banquette.rewindLog === 'function') {
          await this.banquette.rewindLog(sceneId, chunkIndex, position);
        } else if (typeof this.banquette.sendFrame === 'function') {
          await this.banquette.sendFrame({
            type: 'RewindLog',
            sceneId,
            chunkIndex,
            position,
          });
        }
        return {
          ok: true,
          pendingRequests: [...log.pendingRequests],
        };
      } catch (err: any) {
        return this.queuePendingLog(log, {
          id: this.generateRequestId(),
          type: 'RewindLog',
          sceneId,
          chunkIndex,
          position,
          createdAt: Date.now(),
        }, err);
      }
    }

    return this.queuePendingLog(
      log,
      {
        id: this.generateRequestId(),
        type: 'RewindLog',
        sceneId,
        chunkIndex,
        position,
        createdAt: Date.now(),
      },
      new PantryError('No banquette transport client configured for rewindLog'),
    );
  }

  private queuePendingLog(
    log: SceneLogState,
    req: PendingLogRequest,
    error: any,
  ): LogRequestResult {
    log.pendingRequests.push(req);
    const err = error instanceof Error ? error : new Error(String(error));
    const event: LogChangeEvent = {
      type: 'request-failed',
      sceneId: req.sceneId,
      log: this.getLogState(req.sceneId),
      error: err,
      pendingRequests: [...log.pendingRequests],
    };
    this.notifyLogListeners(req.sceneId, log, event);
    return {
      ok: false,
      error: err,
      pendingRequests: [...log.pendingRequests],
    };
  }

  private generateRequestId(): string {
    if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
      return crypto.randomUUID();
    }
    return Math.random().toString(36).slice(2) + Date.now().toString(36);
  }

  /**
   * Synchronizes log state with `banquette` and flushes any pending requests.
   */
  async syncLog(sceneId: string): Promise<SceneLogState> {
    const log = this.getOrCreateSceneLog(sceneId);

    if (this.banquette) {
      if (typeof this.banquette.queryLogBiblio === 'function') {
        try {
          const snapshot = await this.banquette.queryLogBiblio(sceneId);
          if (snapshot) {
            this.handleLogBiblioSnapshot(sceneId, snapshot);
          }
        } catch {
          // Keep current local log if query fails
        }
      }
    }

    await this.flushPendingLogRequests(sceneId);
    return this.getLogState(sceneId);
  }

  /**
   * Flushes locally queued pending log requests to `banquette` in FIFO order.
   */
  async flushPendingLogRequests(sceneId?: string): Promise<PendingLogRequest[]> {
    if (!this.banquette) {
      return this.getPendingLogRequests(sceneId);
    }

    const scenes = sceneId !== undefined ? [sceneId] : Array.from(this.sceneLogs.keys());

    for (const sId of scenes) {
      const log = this.sceneLogs.get(sId);
      if (!log || log.pendingRequests.length === 0) continue;

      const remaining: PendingLogRequest[] = [];
      let anyFlushed = false;

      for (const req of log.pendingRequests) {
        try {
          if (req.type === 'AppendLog') {
            if (typeof this.banquette.appendLog === 'function') {
              await this.banquette.appendLog(req.sceneId, req.entry);
            } else if (typeof this.banquette.sendFrame === 'function') {
              await this.banquette.sendFrame({ type: 'AppendLog', sceneId: req.sceneId, entry: req.entry });
            }
          } else if (req.type === 'EditLog') {
            if (typeof this.banquette.editLog === 'function') {
              await this.banquette.editLog(req.sceneId, req.chunkIndex, req.position, req.entry);
            } else if (typeof this.banquette.sendFrame === 'function') {
              await this.banquette.sendFrame({
                type: 'EditLog',
                sceneId: req.sceneId,
                chunkIndex: req.chunkIndex,
                position: req.position,
                entry: req.entry,
              });
            }
          } else if (req.type === 'DeleteLog') {
            if (typeof this.banquette.deleteLog === 'function') {
              await this.banquette.deleteLog(req.sceneId, req.chunkIndex, req.position);
            } else if (typeof this.banquette.sendFrame === 'function') {
              await this.banquette.sendFrame({
                type: 'DeleteLog',
                sceneId: req.sceneId,
                chunkIndex: req.chunkIndex,
                position: req.position,
              });
            }
          } else if (req.type === 'RewindLog') {
            if (typeof this.banquette.rewindLog === 'function') {
              await this.banquette.rewindLog(req.sceneId, req.chunkIndex, req.position);
            } else if (typeof this.banquette.sendFrame === 'function') {
              await this.banquette.sendFrame({
                type: 'RewindLog',
                sceneId: req.sceneId,
                chunkIndex: req.chunkIndex,
                position: req.position,
              });
            }
          }
          anyFlushed = true;
        } catch {
          remaining.push(req);
        }
      }

      log.pendingRequests = remaining;

      if (anyFlushed) {
        const event: LogChangeEvent = {
          type: 'pending-flushed',
          sceneId: sId,
          log: this.getLogState(sId),
          pendingRequests: [...log.pendingRequests],
        };
        this.notifyLogListeners(sId, log, event);
      }
    }

    return this.getPendingLogRequests(sceneId);
  }

  /**
   * Subscribes to log changes for a specific scene.
   */
  subscribeLog(sceneId: string, listener: SceneLogChangeListener): () => void {
    let set = this.sceneLogListeners.get(sceneId);
    if (!set) {
      set = new Set();
      this.sceneLogListeners.set(sceneId, set);
    }
    set.add(listener);
    return () => {
      set?.delete(listener);
      if (set?.size === 0) {
        this.sceneLogListeners.delete(sceneId);
      }
    };
  }

  /**
   * Subscribes to global log changes across all scenes.
   */
  subscribeGlobalLog(listener: GlobalLogChangeListener): () => void {
    this.globalLogListeners.add(listener);
    return () => {
      this.globalLogListeners.delete(listener);
    };
  }

  private notifyLogListeners(
    sceneId: string,
    log: SceneLogState,
    event: LogChangeEvent,
  ): void {
    const listeners = this.sceneLogListeners.get(sceneId);
    if (listeners) {
      for (const listener of listeners) {
        try {
          listener(this.getLogState(sceneId), event);
        } catch {
          // Prevent listener errors
        }
      }
    }
    for (const listener of this.globalLogListeners) {
      try {
        listener(event);
      } catch {
        // Prevent listener errors
      }
    }
  }

  // =========================================================================
  // Online Recovery
  // =========================================================================

  /**
   * Dispatches automatic synchronization and retry across Tins, States, and Logs.
   * Call when client recovers online connectivity.
   */
  async handleOnline(): Promise<void> {
    await this.retryFailedTins();
    await this.flushPendingStateChanges();
    await this.flushPendingLogRequests();
  }
}
