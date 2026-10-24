import { init as initZstd } from '@bokuweb/zstd-wasm';
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  BanquetteClient,
  CellarClient,
  CellarStoreResponse,
  Compression,
  DecryptedTin,
  Encryption,
  InMemoryCellarClient,
  LABEL_AUDIO_OPUS,
  LABEL_IMAGE_WEBP,
  LABEL_PRIMITIVE_STRING,
  LogChangeEvent,
  MAX_AUDIO_BITRATE_BPS,
  MAX_IMAGE_SIDE,
  MemoryPantryCacheAdapter,
  Pantry,
  StateChangeEvent,
  bytesToHex,
  computeTargetDimensions,
  createSyntheticPng,
  createSyntheticWav,
  detectMediaKind,
  encodeTin,
  parseImageDimensions,
  parseOpusMetadata,
  parseWebpDimensions,
} from '../src/index.js';

describe('Issue #302 - Pantry State, Log, and Tin Management', () => {
  let cellar: InMemoryCellarClient;
  let cache: MemoryPantryCacheAdapter;
  let pantry: Pantry;

  const roomKey = new Uint8Array(32).fill(0x55);

  beforeAll(async () => {
    await initZstd();
  });

  beforeEach(() => {
    cellar = new InMemoryCellarClient();
    cache = new MemoryPantryCacheAdapter();
    pantry = new Pantry({
      cellar,
      cache,
      roomKey,
      chunkCapacity: 4, // small capacity for testing chunk-freezing
    });
  });

  // =========================================================================
  // 1. State Management (Scene-scoped)
  // =========================================================================
  describe('State Management', () => {
    it('applies StateSnapshot, updates local scene state, and notifies listeners', () => {
      const sceneId = '/scene-1';
      const events: StateChangeEvent[] = [];
      const globalEvents: StateChangeEvent[] = [];

      pantry.subscribeState(sceneId, (state, ev) => events.push(ev));
      pantry.subscribeGlobalState((ev) => globalEvents.push(ev));

      pantry.handleStateSnapshot(sceneId, {
        'std::name': 'Initial Scene Name',
        'view::zoom': 1.5,
      });

      expect(pantry.getState(sceneId, 'std::name')).toBe('Initial Scene Name');
      expect(pantry.getState(sceneId, 'view::zoom')).toBe(1.5);
      expect(pantry.getState(sceneId)).toEqual({
        'std::name': 'Initial Scene Name',
        'view::zoom': 1.5,
      });

      expect(events.length).toBe(1);
      expect(events[0]?.type).toBe('snapshot');
      expect(events[0]?.state['std::name']).toBe('Initial Scene Name');

      expect(globalEvents.length).toBe(1);
      expect(globalEvents[0]?.sceneId).toBe(sceneId);
    });

    it('applies StateUpdated and StateDeleted frames and notifies listeners', () => {
      const sceneId = '/';
      const events: StateChangeEvent[] = [];
      pantry.subscribeState(sceneId, (state, ev) => events.push(ev));

      // 1. StateUpdated
      pantry.handleStateUpdated(sceneId, 'extension::markdown', { enabled: true });
      expect(pantry.getState(sceneId, 'extension::markdown')).toEqual({ enabled: true });
      expect(events[0]?.type).toBe('updated');
      expect(events[0]?.key).toBe('extension::markdown');
      expect(events[0]?.value).toEqual({ enabled: true });

      // 2. StateDeleted
      pantry.handleStateDeleted(sceneId, 'extension::markdown');
      expect(pantry.getState(sceneId, 'extension::markdown')).toBeUndefined();
      expect(events[1]?.type).toBe('deleted');
      expect(events[1]?.key).toBe('extension::markdown');
    });

    it('handles queryState by querying banquette and updating local state', async () => {
      const banquette: BanquetteClient = {
        queryState: vi.fn(async (sceneId) => ({
          'std::name': 'Authoritative Scene',
          'std::bgm': 'track-42',
        })),
      };

      const pantryWithBanquette = new Pantry({
        banquette,
        cache,
        roomKey,
      });

      const res = await pantryWithBanquette.queryState('/scene-a');
      expect(banquette.queryState).toHaveBeenCalledWith('/scene-a');
      expect(res['std::name']).toBe('Authoritative Scene');
      expect(pantryWithBanquette.getState('/scene-a', 'std::bgm')).toBe('track-42');
    });

    it('does not mutate state immediately on updateState / deleteState (waits for server ack)', async () => {
      const banquette: BanquetteClient = {
        updateState: vi.fn(async () => ({ ok: true })),
        deleteState: vi.fn(async () => ({ ok: true })),
      };

      const pantryWithBanquette = new Pantry({
        banquette,
        cache,
        roomKey,
      });

      // Send update
      const updateRes = await pantryWithBanquette.updateState('/scene-x', 'std::name', 'New Name');
      expect(updateRes.ok).toBe(true);
      expect(updateRes.pendingChanges).toHaveLength(0);
      expect(banquette.updateState).toHaveBeenCalledWith('/scene-x', 'std::name', 'New Name');
      // Local state is NOT updated until broadcast ack!
      expect(pantryWithBanquette.getState('/scene-x', 'std::name')).toBeUndefined();

      // Broadcast ack arrives:
      pantryWithBanquette.handleStateUpdated('/scene-x', 'std::name', 'New Name');
      expect(pantryWithBanquette.getState('/scene-x', 'std::name')).toBe('New Name');

      // Send delete
      const delRes = await pantryWithBanquette.deleteState('/scene-x', 'std::name');
      expect(delRes.ok).toBe(true);
      expect(delRes.pendingChanges).toHaveLength(0);
      // Local state still has old value until broadcast ack!
      expect(pantryWithBanquette.getState('/scene-x', 'std::name')).toBe('New Name');

      // Broadcast delete arrives:
      pantryWithBanquette.handleStateDeleted('/scene-x', 'std::name');
      expect(pantryWithBanquette.getState('/scene-x', 'std::name')).toBeUndefined();
    });

    it('queues pending changes on transmission failure and retries on online recovery', async () => {
      let isOnline = false;
      const banquette: BanquetteClient = {
        updateState: vi.fn(async (sceneId, key, value) => {
          if (!isOnline) throw new Error('Network disconnected');
          return { ok: true };
        }),
        deleteState: vi.fn(async (sceneId, key) => {
          if (!isOnline) throw new Error('Network disconnected');
          return { ok: true };
        }),
      };

      const pantryWithBanquette = new Pantry({
        banquette,
        cache,
        roomKey,
      });

      // Offline updates
      const res1 = await pantryWithBanquette.updateState('/', 'key1', 'val1');
      expect(res1.ok).toBe(false);
      expect(res1.pendingChanges).toHaveLength(1);

      const res2 = await pantryWithBanquette.deleteState('/', 'key2');
      expect(res2.ok).toBe(false);
      expect(res2.pendingChanges).toHaveLength(2);

      expect(pantryWithBanquette.getPendingStateChanges('/')).toHaveLength(2);

      // Online recovers
      isOnline = true;
      const remaining = await pantryWithBanquette.flushPendingStateChanges('/');
      expect(remaining).toHaveLength(0);
      expect(pantryWithBanquette.getPendingStateChanges('/')).toHaveLength(0);
    });
  });

  // =========================================================================
  // 2. Log Management (Scene-scoped)
  // =========================================================================
  describe('Log Management', () => {
    it('appends log entries, tracks head and headTuple, and freezes chunk on capacity overflow', () => {
      const sceneId = '/scene-log';
      const events: LogChangeEvent[] = [];
      pantry.subscribeLog(sceneId, (log, ev) => events.push(ev));

      // Append 3 entries (capacity is 4)
      pantry.handleAppendLog(sceneId, { text: 'Entry 1' });
      pantry.handleAppendLog(sceneId, { text: 'Entry 2' });
      pantry.handleAppendLog(sceneId, { text: 'Entry 3' });

      let log = pantry.getLogState(sceneId);
      expect(log.biblio).toHaveLength(0);
      expect(log.activeChunk).toHaveLength(3);
      expect(log.head).toBe(3);
      expect(log.headTuple).toEqual([0, 3]);

      // 4th entry fills activeChunk to capacity (4)
      pantry.handleAppendLog(sceneId, { text: 'Entry 4' });
      log = pantry.getLogState(sceneId);
      expect(log.activeChunk).toHaveLength(4);
      expect(log.head).toBe(4);
      expect(log.headTuple).toEqual([0, 4]);

      // 5th entry triggers chunk freezing!
      pantry.handleAppendLog(sceneId, { text: 'Entry 5' });
      log = pantry.getLogState(sceneId);

      // The previous 4 entries frozen into biblio as 64-hex TinId
      expect(log.biblio).toHaveLength(1);
      expect(log.biblio[0]).toMatch(/^[0-9a-f]{64}$/);

      // Write head rewinds in new activeChunk
      expect(log.activeChunk).toHaveLength(1);
      expect(log.activeChunk[0]).toEqual({ text: 'Entry 5' });
      expect(log.head).toBe(1);
      expect(log.headTuple).toEqual([1, 1]);

      // Check events: chunk-frozen and append emitted
      const chunkFrozenEvent = events.find((e) => e.type === 'chunk-frozen');
      expect(chunkFrozenEvent).toBeDefined();
    });

    it('supports EditLog, DeleteLog (tombstone), and RewindLog', () => {
      const sceneId = '/scene-edit';
      pantry.handleAppendLog(sceneId, { text: 'Msg 0' });
      pantry.handleAppendLog(sceneId, { text: 'Msg 1' });
      pantry.handleAppendLog(sceneId, { text: 'Msg 2' });

      // Edit Msg 1
      pantry.handleEditLog(sceneId, 0, 1, { text: 'Msg 1 (edited)' });
      let log = pantry.getLogState(sceneId);
      expect(log.activeChunk[1]).toEqual({ text: 'Msg 1 (edited)' });

      // Delete Msg 2 (sets tombstone null)
      pantry.handleDeleteLog(sceneId, 0, 2);
      log = pantry.getLogState(sceneId);
      expect(log.activeChunk[2]).toBeNull();

      // Rewind to position 1
      pantry.handleRewindLog(sceneId, 0, 1);
      log = pantry.getLogState(sceneId);
      expect(log.activeChunk).toHaveLength(1);
      expect(log.head).toBe(1);
      expect(log.headTuple).toEqual([0, 1]);
    });

    it('returns pending list on send failure and flushes FIFO on online recovery', async () => {
      const sceneId = '/scene-net';
      let online = false;
      const banquette: BanquetteClient = {
        appendLog: vi.fn(async (s, entry) => {
          if (!online) throw new Error('Offline');
          return { ok: true };
        }),
      };

      const pantryNet = new Pantry({
        banquette,
        cache,
        roomKey,
      });

      const failedEvents: LogChangeEvent[] = [];
      pantryNet.subscribeLog(sceneId, (l, ev) => {
        if (ev.type === 'request-failed' || ev.type === 'pending-flushed') {
          failedEvents.push(ev);
        }
      });

      // 1. Outbound request fails while offline
      const res1 = await pantryNet.appendLog(sceneId, { text: 'Queued 1' });
      expect(res1.ok).toBe(false);
      expect(res1.error).toBeDefined();
      expect(res1.pendingRequests).toHaveLength(1);

      const res2 = await pantryNet.appendLog(sceneId, { text: 'Queued 2' });
      expect(res2.ok).toBe(false);
      expect(res2.pendingRequests).toHaveLength(2);

      expect(failedEvents).toHaveLength(2);
      expect(failedEvents[0]?.type).toBe('request-failed');

      // 2. Online recovery flushes queued requests FIFO
      online = true;
      const syncedLog = await pantryNet.syncLog(sceneId);
      expect(syncedLog.pendingRequests).toHaveLength(0);
      expect(banquette.appendLog).toHaveBeenCalledTimes(4); // 2 initial offline attempts + 2 flush retransmissions

      const flushedEvent = failedEvents.find((e) => e.type === 'pending-flushed');
      expect(flushedEvent).toBeDefined();
    });

    it('routes generic banquette WebSocket frames via handleBanquetteMessage', () => {
      const sceneId = '/bus-scene';
      pantry.handleBanquetteMessage({
        type: 'StateSnapshot',
        sceneId,
        state: { key: 'value' },
      });
      expect(pantry.getState(sceneId, 'key')).toBe('value');

      pantry.handleBanquetteMessage({
        type: 'AppendLog',
        sceneId,
        entry: { test: 123 },
      });
      const log = pantry.getLogState(sceneId);
      expect(log.activeChunk).toHaveLength(1);
      expect(log.activeChunk[0]).toEqual({ test: 123 });
    });
  });

  // =========================================================================
  // 3. Tin Management (put, get, media conversion, putted / put-failed, retry)
  // =========================================================================
  describe('Tin Management', () => {
    it('stores and retrieves raw tins with status "putted"', async () => {
      const rawText = 'Hello pantry tin store';
      const rawPayload = new TextEncoder().encode(rawText);

      // put() with raw bytes
      const putResult = await pantry.put(rawPayload, {
        mediaType: 'raw',
      });

      expect(putResult.status).toBe('putted');
      expect(putResult.tinId).toMatch(/^[0-9a-f]{64}$/);
      expect(pantry.getTinStatus(putResult.tinId)).toBe('putted');

      // Calling put() again on the same putted tin skips re-uploading
      const secondPut = await pantry.put(putResult.tin);
      expect(secondPut.skipped).toBe(true);
      expect(secondPut.status).toBe('putted');

      // get() returns the cached tin
      const getResult = await pantry.get(putResult.tinId);
      expect(new TextDecoder().decode(getResult.payload)).toBe(rawText);
    });

    it('converts images to WebP with longest side capped at 1920px', async () => {
      // 3840x2160 oversized PNG
      const oversizedPng = createSyntheticPng(3840, 2160);
      expect(detectMediaKind(oversizedPng)).toBe('image');

      const putRes = await pantry.put(oversizedPng, {
        mediaType: 'image',
      });

      expect(putRes.status).toBe('putted');
      expect(putRes.tin.label).toBe(LABEL_IMAGE_WEBP);

      // Parse dimensions of converted WebP
      const webpDims = parseWebpDimensions(putRes.tin.payload);
      expect(webpDims).not.toBeNull();
      expect(webpDims?.width).toBe(MAX_IMAGE_SIDE); // 1920
      expect(webpDims?.height).toBe(1080); // 1920 * 2160 / 3840 = 1080
    });

    it('converts audio to Opus capped at 128kbps', async () => {
      // High sample rate WAV
      const wav = createSyntheticWav(96000, 2, 100);
      expect(detectMediaKind(wav)).toBe('audio');

      const putRes = await pantry.put(wav, {
        mediaType: 'audio',
        maxBitrateBps: 256_000, // requests > 128kbps
      });

      expect(putRes.status).toBe('putted');
      expect(putRes.tin.label).toBe(LABEL_AUDIO_OPUS);

      // Parse metadata of converted Opus
      const meta = parseOpusMetadata(putRes.tin.payload);
      expect(meta).not.toBeNull();
      expect(meta?.maxBitrateBps).toBeLessThanOrEqual(MAX_AUDIO_BITRATE_BPS); // <= 128_000
    });

    it('marks upload failures as "put-failed" and automatically retries on online recovery', async () => {
      let failUploads = true;

      const failingCellar: CellarClient = {
        fetchTin: vi.fn(async (id) => cellar.fetchTin(id)),
        storeTin: vi.fn(async (tinId, tinBytes, wrappedKey) => {
          if (failUploads) {
            throw new Error('503 Service Unavailable');
          }
          cellar.store(tinId, tinBytes, wrappedKey);
          return { tinId, result: 'already_owned' };
        }),
      };

      const offlinePantry = new Pantry({
        cellar: failingCellar,
        cache,
        roomKey,
      });

      const payload = new TextEncoder().encode('Test retry on recovery');

      // 1. Initial put fails
      const putRes = await offlinePantry.put(payload, { mediaType: 'raw' });
      expect(putRes.status).toBe('put-failed');
      expect(putRes.error).toBeDefined();
      expect(offlinePantry.getTinStatus(putRes.tinId)).toBe('put-failed');

      // 2. Online recovers -> retryFailedTins succeeds
      failUploads = false;
      const retryResult = await offlinePantry.retryFailedTins();
      expect(retryResult.succeeded).toContain(putRes.tinId);
      expect(retryResult.failed).toHaveLength(0);
      expect(offlinePantry.getTinStatus(putRes.tinId)).toBe('putted');

      // 3. Tin is now present in cellar and can be retrieved
      const fetched = await offlinePantry.get(putRes.tinId);
      expect(new TextDecoder().decode(fetched.payload)).toBe('Test retry on recovery');
    });

    it('handles global handleOnline() to retry tins, state, and logs all at once', async () => {
      let isOnline = false;

      const mockCellar: CellarClient = {
        fetchTin: vi.fn(async (id) => cellar.fetchTin(id)),
        storeTin: vi.fn(async (tinId, bytes, wk) => {
          if (!isOnline) throw new Error('Offline');
          cellar.store(tinId, bytes, wk);
        }),
      };

      const mockBanquette: BanquetteClient = {
        updateState: vi.fn(async () => {
          if (!isOnline) throw new Error('Offline');
        }),
        appendLog: vi.fn(async () => {
          if (!isOnline) throw new Error('Offline');
        }),
      };

      const recoveryPantry = new Pantry({
        cellar: mockCellar,
        banquette: mockBanquette,
        cache,
        roomKey,
      });

      // Queue 1 failed tin, 1 failed state, 1 failed log
      const tinRes = await recoveryPantry.put(new Uint8Array([1, 2, 3]), { mediaType: 'raw' });
      expect(tinRes.status).toBe('put-failed');

      const stateRes = await recoveryPantry.updateState('/', 'key', 'val');
      expect(stateRes.ok).toBe(false);

      const logRes = await recoveryPantry.appendLog('/', { msg: 'hi' });
      expect(logRes.ok).toBe(false);

      // Now bring online
      isOnline = true;
      await recoveryPantry.handleOnline();

      expect(recoveryPantry.getTinStatus(tinRes.tinId)).toBe('putted');
      expect(recoveryPantry.getPendingStateChanges('/')).toHaveLength(0);
      expect(recoveryPantry.getPendingLogRequests('/')).toHaveLength(0);
    });
  });

  // =========================================================================
  // 4. Media conversion utilities unit tests
  // =========================================================================
  describe('Media conversion helpers', () => {
    it('computes target dimensions preserving aspect ratio with longest side <= 1920', () => {
      // Landscape 3840x2160 -> 1920x1080
      const landscape = computeTargetDimensions(3840, 2160, 1920);
      expect(landscape.width).toBe(1920);
      expect(landscape.height).toBe(1080);
      expect(landscape.resized).toBe(true);

      // Portrait 1000x3000 -> 640x1920
      const portrait = computeTargetDimensions(1000, 3000, 1920);
      expect(portrait.width).toBe(640);
      expect(portrait.height).toBe(1920);
      expect(portrait.resized).toBe(true);

      // Smaller image 800x600 -> not resized
      const small = computeTargetDimensions(800, 600, 1920);
      expect(small.width).toBe(800);
      expect(small.height).toBe(600);
      expect(small.resized).toBe(false);
    });

    it('detects media kinds correctly across magic bytes and MIME hints', () => {
      expect(detectMediaKind(new Uint8Array([1, 2, 3]), 'image/jpeg')).toBe('image');
      expect(detectMediaKind(new Uint8Array([1, 2, 3]), 'audio/mp3')).toBe('audio');
      expect(detectMediaKind(createSyntheticPng(10, 10))).toBe('image');
      expect(detectMediaKind(createSyntheticWav(44100, 2, 10))).toBe('audio');
      expect(detectMediaKind(new Uint8Array([0x50, 0x4b, 0x03, 0x04]))).toBe('raw'); // zip
    });

    it('parses image dimensions from PNG headers', () => {
      const png = createSyntheticPng(640, 480);
      const dims = parseImageDimensions(png);
      expect(dims?.width).toBe(640);
      expect(dims?.height).toBe(480);
    });
  });
});
