import type { AlhalteApi } from '../api';
import { recordRecentRoom } from '../localCache';
import { initOrfevreWasm } from '../orfevre';
import { serializeRoomMeta } from '../resolvers';
import {
  BINDING_CHARACTER_PROFILE,
  BINDING_CHARACTER_STATUS,
  BINDING_LOBBY_ROOMDATA,
  BINDING_SCENE_TABLETOP,
  PERM_ALL,
  PERM_OWNERSHIP,
  PERM_READ,
  PERM_READ_WRITE,
  PERM_WRITE,
  POSTMASK_PASSTHROUGH,
  ROOT_MANIFEST_ID,
  SCHEME_CHARACTER,
  SCHEME_SCENE,
  SCHEME_TOMBSTONE,
  detectRolePreset,
  evalCAuth,
  evalPostmask,
  evalRAuth,
  formatAddress64,
  formatManifestId,
  parseManifestRecord,
  rolePresetToAuth,
  serializeManifestBody,
  type AuthMap,
  type ManifestSerializeInput,
} from '../roomAuth';
import {
  asString,
  encodeStateLeaf,
  parseStateLeaf,
  parseTabletopItems,
} from '../roomParsers';
import type {
  BanquetteNotifyEvent,
  ParsedManifest,
  RoomMember,
  RoomRolePreset,
  SessionInfo,
  UserProfile,
} from '../types';
import type { StateCacheEntry, UpdateRoomAuthInput } from './types';

export interface RoomSessionHooks {
  getActiveSceneId: () => string;
  setActiveSceneId: (id: string) => void;
  getActiveSceneTabletopAddr: () => string;
  getLobbyThumbnailTin: () => string | undefined;
  getSceneAssignedUserIds: () => string[];
  onActiveTabletopUpdated: () => void;
  onChannelHeadEvent: (evt: Extract<BanquetteNotifyEvent, { type: 'channel_head' }>) => void;
  onEphemeralEvent: (evt: Extract<BanquetteNotifyEvent, { type: 'ephemeral' }>) => void;
  onManifestsReloaded: () => Promise<void>;
  onResyncOtherChannels: () => Promise<void>;
  onDisposeSubStores: () => void;
}

const DEFAULT_JARGON_EXTENSIONS: string[] = ['coc6', 'cccl', 'aozora'];

/**
 * Core room session sub-store: manifests, auth evaluation, live `member_presence` SSE,
 * room metadata/settings, and Lazy State Load cache.
 */
export function createRoomSessionStore(
  roomId: string,
  api: AlhalteApi,
  hooks: RoomSessionHooks,
) {
  let loading = $state(false);
  let error = $state<string | null>(null);
  let currentUser = $state<SessionInfo | null>(null);
  let manifests = $state<ParsedManifest[]>([]);
  let stateCache = $state<Record<string, StateCacheEntry>>({});
  let userProfiles = $state<Record<string, UserProfile>>({});
  let roomMembers = $state<RoomMember[]>([]);
  let roomMembersLoaded = $state(false);

  const inFlightStateReads = new Map<string, Promise<void>>();
  let unsubscribeNotify: (() => void) | null = null;
  let removeLifecycleListeners: (() => void) | null = null;
  let disposed = false;
  let sseNeedsReconnect = false;
  let resyncPromise: Promise<void> | null = null;
  let lastResyncAt = 0;

  const currentUserId = $derived(currentUser?.user_id ?? null);
  const canUseAssets = $derived(Boolean(currentUser));

  const rootManifest = $derived(manifests.find((m) => m.manifestId === ROOT_MANIFEST_ID));
  const rAuthTable = $derived(rootManifest?.roomAuth);
  const postmaskTable = $derived(rootManifest?.postmask);

  const userRAuthBits = $derived(evalRAuth(rAuthTable, currentUserId));
  const userPostmaskBits = $derived(evalPostmask(postmaskTable, currentUserId));

  const canReadRoom = $derived((userRAuthBits & PERM_READ) !== 0);
  const canWriteRoom = $derived((userRAuthBits & PERM_WRITE) !== 0);
  const isRoomOwner = $derived((userRAuthBits & PERM_OWNERSHIP) !== 0);
  const effectiveRole = $derived(detectRolePreset(userRAuthBits, userPostmaskBits));

  const lobbyRoomDataAddr = $derived(
    rootManifest?.states.find((s) => s.binding === BINDING_LOBBY_ROOMDATA)?.addrHex ?? '',
  );
  const roomData = $derived(
    lobbyRoomDataAddr ? (stateCache[lobbyRoomDataAddr]?.entries ?? {}) : {},
  );
  const roomName = $derived(asString(roomData, 'name') ?? 'Alhalte Room');

  const activeJargonExtensions = $derived.by<string[]>(() => {
    const extRaw = parseStateLeaf(roomData.extensions);
    if (!Array.isArray(extRaw)) {
      return [...DEFAULT_JARGON_EXTENSIONS];
    }
    const seen = new Set<string>();
    const out: string[] = [];
    for (const item of extRaw) {
      if (typeof item === 'string' && item.length > 0 && !seen.has(item)) {
        seen.add(item);
        out.push(item);
      }
    }
    return out;
  });

  const roomMemberUserIds = $derived.by<string[]>(() => {
    const ids = new Set<string>();
    for (const member of roomMembers) {
      const norm = member.user_id.trim().toLowerCase();
      if (norm) ids.add(norm);
    }
    if (rootManifest?.roomAuth?.users) {
      for (const uid of Object.keys(rootManifest.roomAuth.users)) {
        const norm = uid.trim().toLowerCase();
        if (norm) ids.add(norm);
      }
    }
    for (const uid of hooks.getSceneAssignedUserIds()) {
      const norm = uid.trim().toLowerCase();
      if (norm) ids.add(norm);
    }
    if (currentUserId) {
      const norm = currentUserId.trim().toLowerCase();
      if (norm) ids.add(norm);
    }
    return [...ids];
  });

  const activeRoomMemberUserIds = $derived.by<string[]>(() =>
    roomMembers
      .filter((m) => m.active)
      .map((m) => m.user_id.trim().toLowerCase())
      .filter((id) => id.length > 0),
  );

  // -------------------------------------------------------------------------
  // Auth Helpers
  // -------------------------------------------------------------------------

  function canOwnManifest(manifestId: string): boolean {
    const id = formatManifestId(manifestId);
    if (id === ROOT_MANIFEST_ID) return isRoomOwner;
    if (!canWriteRoom) return false;
    const m = manifests.find((item) => item.manifestId === id);
    if (!m?.metaAuth) return false;
    return (evalCAuth(m.metaAuth, postmaskTable, currentUserId) & PERM_OWNERSHIP) !== 0;
  }

  function canReadState(addrHex: string | undefined): boolean {
    if (!addrHex || !canReadRoom) return false;
    const norm = addrHex.toLowerCase();
    for (const m of manifests) {
      const st = m.states.find((s) => s.addrHex === norm);
      if (st) {
        return (evalCAuth(st.auth, postmaskTable, currentUserId) & PERM_READ) !== 0;
      }
    }
    return false;
  }

  function canWriteState(addrHex: string | undefined): boolean {
    if (!addrHex || !canWriteRoom) return false;
    const norm = addrHex.toLowerCase();
    for (const m of manifests) {
      const st = m.states.find((s) => s.addrHex === norm);
      if (st) {
        return (evalCAuth(st.auth, postmaskTable, currentUserId) & PERM_WRITE) !== 0;
      }
    }
    return false;
  }

  function canWriteEphemeral(addrHex: string | undefined): boolean {
    if (!addrHex || !canWriteRoom) return false;
    const norm = addrHex.toLowerCase();
    for (const m of manifests) {
      const eph = m.ephemerals.find((e) => e.addrHex === norm);
      if (eph) {
        return (evalCAuth(eph.auth, postmaskTable, currentUserId) & PERM_WRITE) !== 0;
      }
    }
    return false;
  }

  // -------------------------------------------------------------------------
  // State Cache & Lazy State Loader
  // -------------------------------------------------------------------------

  function getStateEntries(addrHex: string): Record<string, string> {
    return stateCache[addrHex.toLowerCase()]?.entries ?? {};
  }

  function patchStateCacheOptimistic(addrHex: string, setMap: Record<string, unknown>): void {
    const addr = addrHex.toLowerCase();
    const curState = stateCache[addr];
    if (!curState) return;
    const nextEntries = { ...curState.entries };
    for (const [k, v] of Object.entries(setMap)) {
      if (v !== undefined) {
        nextEntries[k] = encodeStateLeaf(v);
      }
    }
    stateCache = {
      ...stateCache,
      [addr]: {
        ...curState,
        entries: nextEntries,
      },
    };
  }

  async function refreshState(addrHex: string): Promise<void> {
    const addr = addrHex.toLowerCase();
    const inflight = inFlightStateReads.get(addr);
    if (inflight) return inflight;

    const prev = stateCache[addr];
    const entry: StateCacheEntry = prev
      ? { ...prev, awaitingRead: true, pendingDeltas: [] }
      : { incrn: '', seq: 0, entries: {}, awaitingRead: true, pendingDeltas: [] };
    stateCache = { ...stateCache, [addr]: entry };

    const task = (async () => {
      try {
        const res = await api.readState(roomId, addr);
        const merged = { ...res.entries };
        let latestSeq = res.seq;

        const cur = stateCache[addr];
        const pending = (cur?.pendingDeltas ?? [])
          .filter((d) => d.incrn === res.incrn && d.seq > res.seq)
          .sort((a, b) => a.seq - b.seq);

        for (const delta of pending) {
          if (delta.seq === latestSeq + 1) {
            Object.assign(merged, delta.set);
            for (const delKey of delta.delete) {
              delete merged[delKey];
            }
            latestSeq = delta.seq;
          }
        }

        stateCache = {
          ...stateCache,
          [addr]: {
            incrn: res.incrn,
            seq: latestSeq,
            entries: merged,
            awaitingRead: false,
            pendingDeltas: [],
          },
        };
        if (addr === hooks.getActiveSceneTabletopAddr()) {
          hooks.onActiveTabletopUpdated();
        }
      } catch (err) {
        const current = stateCache[addr];
        if (current) {
          stateCache = {
            ...stateCache,
            [addr]: { ...current, awaitingRead: false, pendingDeltas: [] },
          };
        }
        throw err;
      } finally {
        inFlightStateReads.delete(addr);
      }
    })();

    inFlightStateReads.set(addr, task);
    return task;
  }

  /**
   * Lazily fetches readable state addresses that are not yet cached (or forces refresh when `force` is true).
   */
  async function ensureStatesLoaded(addrs: Iterable<string>, force = false): Promise<void> {
    const targets = new Set<string>();
    for (const raw of addrs) {
      const addr = raw.trim().toLowerCase();
      if (!addr) continue;
      if (!canReadState(addr)) continue;
      if (!force && addr in stateCache && !stateCache[addr].awaitingRead) continue;
      targets.add(addr);
    }
    if (targets.size === 0) return;
    await Promise.allSettled([...targets].map((addr) => refreshState(addr)));
  }

  /**
   * Loads only the essential initial states for a room session:
   * 1. Lobby `roomdata`
   * 2. Active scene `tabletop`
   * 3. `profile` + `status` of characters placed as pieces on the active scene
   * 4. `profile` of characters explicitly owned by the current user
   */
  async function loadEssentialStates(forceRefreshCached = false): Promise<void> {
    const activeSceneId = hooks.getActiveSceneId();
    const activeManifest =
      manifests.find((m) => m.manifestId === activeSceneId) ??
      manifests.find((m) => m.manifestId === ROOT_MANIFEST_ID);
    const activeTabletopAddr =
      activeManifest?.states.find((s) => s.binding === BINDING_SCENE_TABLETOP)?.addrHex ?? '';

    const stage1: string[] = [];
    if (lobbyRoomDataAddr) stage1.push(lobbyRoomDataAddr);
    if (activeTabletopAddr) stage1.push(activeTabletopAddr);

    // Also include explicitly owned characters' profiles in stage 1
    const selfUid = currentUserId?.trim().toLowerCase();
    if (selfUid) {
      for (const m of manifests) {
        if (m.scheme !== SCHEME_CHARACTER) continue;
        const explicitBits = m.metaAuth?.users?.[selfUid];
        if (explicitBits !== undefined && (explicitBits & PERM_OWNERSHIP) !== 0) {
          const prof = m.states.find((s) => s.binding === BINDING_CHARACTER_PROFILE);
          if (prof) stage1.push(prof.addrHex);
        }
      }
    }

    if (forceRefreshCached) {
      for (const cachedAddr of Object.keys(stateCache)) {
        stage1.push(cachedAddr);
      }
    }

    await ensureStatesLoaded(stage1, forceRefreshCached);

    // Stage 2: Load profile & status for characters placed on the active scene's tabletop
    if (activeTabletopAddr) {
      const ttEntries = stateCache[activeTabletopAddr]?.entries ?? {};
      const parsedTt = parseTabletopItems(ttEntries);
      const placedCharIds = new Set(
        parsedTt.pieces
          .map((p) => p.linkedTo?.trim())
          .filter((id): id is string => Boolean(id))
          .map(formatManifestId),
      );
      if (placedCharIds.size > 0) {
        const charStates: string[] = [];
        for (const m of manifests) {
          if (m.scheme !== SCHEME_CHARACTER || !placedCharIds.has(m.manifestId)) continue;
          const prof = m.states.find((s) => s.binding === BINDING_CHARACTER_PROFILE);
          const stat = m.states.find((s) => s.binding === BINDING_CHARACTER_STATUS);
          if (prof) charStates.push(prof.addrHex);
          if (stat) charStates.push(stat.addrHex);
        }
        await ensureStatesLoaded(charStates, false);
      }
    }
  }

  async function mutateState(
    addrHex: string,
    setMap: Record<string, unknown>,
    deleteKeys: string[] = [],
  ): Promise<void> {
    const addr = addrHex.toLowerCase();
    const res = await api.mutateState(roomId, addr, setMap, deleteKeys);
    const existing = stateCache[addr];
    const nextEntries: Record<string, string> = { ...(existing?.entries ?? {}) };
    for (const [k, v] of Object.entries(setMap)) {
      if (v !== undefined) {
        nextEntries[k] = encodeStateLeaf(v);
      }
    }
    for (const k of deleteKeys) {
      delete nextEntries[k];
    }
    stateCache = {
      ...stateCache,
      [addr]: {
        incrn: res.incrn,
        seq: res.seq,
        entries: nextEntries,
        awaitingRead: false,
        pendingDeltas: [],
      },
    };
    if (addr === lobbyRoomDataAddr && typeof setMap.name === 'string') {
      syncRoomMeta(setMap.name);
    }
  }

  // -------------------------------------------------------------------------
  // Manifests & Room Metadata
  // -------------------------------------------------------------------------

  function recordCurrentRoomVisit(
    overrideName?: string,
    overrideThumbnail?: string | null,
  ): void {
    const thumbnail =
      overrideThumbnail !== undefined
        ? overrideThumbnail
        : (hooks.getLobbyThumbnailTin() ?? null);
    recordRecentRoom({
      roomId,
      name: overrideName ?? roomName,
      thumbnail,
    });
  }

  function syncRoomMeta(overrideName?: string, overrideThumbnail?: string | null): void {
    recordCurrentRoomVisit(overrideName, overrideThumbnail);
    if (!isRoomOwner || !currentUser || typeof api.updateRoomMeta !== 'function') return;
    const thumbnail =
      overrideThumbnail !== undefined
        ? (overrideThumbnail ?? undefined)
        : hooks.getLobbyThumbnailTin();
    void api
      .updateRoomMeta(
        roomId,
        serializeRoomMeta({
          name: overrideName ?? roomName,
          ...(thumbnail ? { thumbnail } : {}),
        }),
      )
      .catch(() => {});
  }

  async function reloadManifests(options: { forceRefreshCached?: boolean } = {}): Promise<void> {
    const records = await api.listManifests(roomId);
    manifests = records.map(parseManifestRecord);

    const curSceneId = hooks.getActiveSceneId();
    if (!manifests.some((m) => m.manifestId === curSceneId)) {
      const firstScene = manifests.find((m) => m.scheme === SCHEME_SCENE) ?? manifests[0];
      if (firstScene) hooks.setActiveSceneId(firstScene.manifestId);
    }

    await loadEssentialStates(Boolean(options.forceRefreshCached));
    await hooks.onManifestsReloaded();
    recordCurrentRoomVisit();
  }

  async function persistManifestFrom(
    manifest: ParsedManifest,
    overrides: Partial<ManifestSerializeInput> = {},
  ): Promise<void> {
    const isRoot = manifest.manifestId === ROOT_MANIFEST_ID;
    const base: ManifestSerializeInput = {
      ...(isRoot
        ? {
            roomAuth: manifest.roomAuth ?? { default: PERM_READ_WRITE, users: {} },
            postmask: manifest.postmask ?? { default: POSTMASK_PASSTHROUGH, users: {} },
          }
        : {
            meta: {
              scheme: manifest.scheme ?? SCHEME_SCENE,
              parents: manifest.parents,
              extra: manifest.extraMeta,
              auth: manifest.metaAuth ?? { default: PERM_READ_WRITE, users: {} },
            },
          }),
      states: manifest.states.map(({ binding, ptr, auth }) => ({ binding, ptr, auth })),
      channels: manifest.channels.map(({ binding, ptr, auth }) => ({ binding, ptr, auth })),
      ephemerals: manifest.ephemerals.map(({ binding, ptr, auth }) => ({ binding, ptr, auth })),
    };
    const body = serializeManifestBody({ ...base, ...overrides });
    await api.setManifest(roomId, manifest.manifestId, body);
    await reloadManifests();
  }

  async function tombstoneManifest(manifestId: string): Promise<void> {
    const id = formatManifestId(manifestId);
    const existing = manifests.find((m) => m.manifestId === id);
    const ownerUsers: Record<string, number> = {};
    if (existing?.metaAuth?.users) {
      for (const [uid, bits] of Object.entries(existing.metaAuth.users)) {
        if ((bits & PERM_OWNERSHIP) !== 0) {
          const norm = uid.trim().toLowerCase();
          if (norm) ownerUsers[norm] = bits;
        }
      }
    }
    if (currentUserId) {
      const normSelf = currentUserId.trim().toLowerCase();
      if (normSelf) ownerUsers[normSelf] = PERM_ALL;
    }

    const tombstoneBody = serializeManifestBody({
      meta: {
        scheme: SCHEME_TOMBSTONE,
        auth: { default: PERM_READ, users: ownerUsers },
      },
      states: [],
      channels: [],
    });

    await api.setManifest(roomId, id, tombstoneBody);
  }

  async function updateRoomAuth(updates: UpdateRoomAuthInput): Promise<void> {
    const root = rootManifest;
    if (!root) throw new Error('Root manifest 0 is not loaded');
    await persistManifestFrom(root, {
      ...(updates.rAuth ? { roomAuth: updates.rAuth } : {}),
      ...(updates.postmask ? { postmask: updates.postmask } : {}),
    });
  }

  async function setUserRole(userId: string, preset: RoomRolePreset): Promise<void> {
    const root = rootManifest;
    if (!root) throw new Error('Root manifest 0 is not loaded');
    const uid = userId.toLowerCase();
    const { rAuth, postmask } = rolePresetToAuth(preset);
    const curRAuth: AuthMap = {
      default: root.roomAuth?.default ?? PERM_READ_WRITE,
      users: { ...(root.roomAuth?.users ?? {}), [uid]: rAuth },
    };
    const curPostmask: AuthMap = {
      default: root.postmask?.default ?? POSTMASK_PASSTHROUGH,
      users: { ...(root.postmask?.users ?? {}), [uid]: postmask },
    };
    await updateRoomAuth({ rAuth: curRAuth, postmask: curPostmask });
  }

  async function setRoomJargonExtensions(extensions: string[]): Promise<void> {
    if (!lobbyRoomDataAddr) throw new Error('Lobby roomdata state is not declared');
    const seen = new Set<string>();
    const normalized: string[] = [];
    for (const entry of extensions) {
      const trimmed = entry.trim();
      if (trimmed && !seen.has(trimmed)) {
        seen.add(trimmed);
        normalized.push(trimmed);
      }
    }
    await mutateState(lobbyRoomDataAddr, { extensions: normalized });
  }

  // -------------------------------------------------------------------------
  // Users, Members & SSE Presence
  // -------------------------------------------------------------------------

  async function resolveUserProfiles(userIds: string[]): Promise<void> {
    if (typeof api.resolveUsers !== 'function') return;
    const missingIds = [
      ...new Set(
        userIds
          .map((uid) => uid.trim().toLowerCase())
          .filter((uid) => uid && !(uid in userProfiles)),
      ),
    ];
    if (missingIds.length === 0) return;
    try {
      const profiles = await api.resolveUsers(missingIds);
      if (profiles.length > 0) {
        const next = { ...userProfiles };
        for (const p of profiles) {
          next[p.user_id.toLowerCase()] = p;
        }
        userProfiles = next;
      }
    } catch {
      // Non-fatal if profile batch resolution fails
    }
  }

  function rememberUserProfile(profile: UserProfile): void {
    const uid = profile.user_id.toLowerCase();
    userProfiles = { ...userProfiles, [uid]: profile };
  }

  function setUserProfiles(nextProfiles: Record<string, UserProfile>): void {
    userProfiles = nextProfiles;
  }

  async function refreshRoomMembers(): Promise<RoomMember[]> {
    if (typeof api.listRoomMembers !== 'function') {
      return roomMembers;
    }
    try {
      const list = await api.listRoomMembers(roomId);
      roomMembers = list;
      roomMembersLoaded = true;
      await resolveUserProfiles(list.map((m) => m.user_id));
      return list;
    } catch {
      return roomMembers;
    }
  }

  // -------------------------------------------------------------------------
  // SSE Event Dispatch & Lifecycle
  // -------------------------------------------------------------------------

  function handleNotifyEvent(evt: BanquetteNotifyEvent): void {
    if (evt.type === 'channel_head') {
      hooks.onChannelHeadEvent(evt);
      return;
    }

    if (evt.type === 'ephemeral') {
      hooks.onEphemeralEvent(evt);
      return;
    }

    if (evt.type === 'member_presence') {
      const uid = evt.user_id.trim().toLowerCase();
      if (!uid) return;
      const idx = roomMembers.findIndex((m) => m.user_id === uid);
      if (idx >= 0) {
        const next = [...roomMembers];
        next[idx] = { user_id: uid, active: evt.active };
        roomMembers = next;
      } else {
        roomMembers = [...roomMembers, { user_id: uid, active: evt.active }];
      }
      roomMembersLoaded = true;
      void resolveUserProfiles([uid]);
      return;
    }

    if (evt.type === 'state_delta') {
      const addr = evt.state.toLowerCase();
      const existing = stateCache[addr];
      if (!existing) {
        // Unloaded lazy state — ignore until lazily requested
        return;
      }

      if (existing.awaitingRead) {
        existing.pendingDeltas.push({
          incrn: evt.incrn,
          seq: evt.seq,
          set: evt.set,
          delete: evt.delete,
        });
        return;
      }

      if (evt.incrn === existing.incrn && evt.seq === existing.seq + 1) {
        const nextEntries = { ...existing.entries, ...evt.set };
        for (const k of evt.delete) {
          delete nextEntries[k];
        }
        stateCache = {
          ...stateCache,
          [addr]: {
            ...existing,
            seq: evt.seq,
            entries: nextEntries,
          },
        };
        if (addr === hooks.getActiveSceneTabletopAddr()) {
          hooks.onActiveTabletopUpdated();
        }
      } else if (evt.incrn === existing.incrn && evt.seq <= existing.seq) {
        // Duplicate or already-applied delta
      } else {
        void refreshState(addr);
      }
      return;
    }

    if (evt.type === 'manifest_new' || evt.type === 'manifest_set') {
      // Do NOT refetch already-cached states on manifest_set/new
      void reloadManifests({ forceRefreshCached: false });
    }
  }

  function connectNotify(): void {
    if (unsubscribeNotify) {
      unsubscribeNotify();
      unsubscribeNotify = null;
    }
    sseNeedsReconnect = false;
    unsubscribeNotify = api.subscribeNotify(
      roomId,
      handleNotifyEvent,
      () => {
        sseNeedsReconnect = true;
      },
      () => {
        sseNeedsReconnect = false;
        void resyncAfterResume(false);
      },
    );
  }

  async function resyncAfterResume(forceReconnect = false): Promise<void> {
    if (disposed) return;
    if (resyncPromise) return resyncPromise;
    const now = Date.now();
    if (!forceReconnect && now - lastResyncAt < 500) return;

    const run = (async () => {
      lastResyncAt = Date.now();
      if (forceReconnect || sseNeedsReconnect) {
        connectNotify();
      }
      try {
        await reloadManifests({ forceRefreshCached: true });
      } catch {
        // Ignore transient network errors during wake-up; next event/retry will recover
      }
      await hooks.onResyncOtherChannels();
    })();

    resyncPromise = run;
    try {
      await run;
    } finally {
      if (resyncPromise === run) {
        resyncPromise = null;
      }
    }
  }

  function attachLifecycleListeners(): void {
    if (removeLifecycleListeners) {
      removeLifecycleListeners();
      removeLifecycleListeners = null;
    }
    if (typeof document === 'undefined' || typeof window === 'undefined') return;

    const onVisibilityChange = () => {
      if (document.visibilityState === 'visible') {
        void resyncAfterResume(sseNeedsReconnect);
      }
    };
    const onResume = () => {
      void resyncAfterResume(true);
    };
    const onPageShow = (event: PageTransitionEvent) => {
      if (event.persisted || sseNeedsReconnect) {
        void resyncAfterResume(true);
      }
    };
    const onOnline = () => {
      void resyncAfterResume(true);
    };

    document.addEventListener('visibilitychange', onVisibilityChange);
    document.addEventListener('resume', onResume);
    window.addEventListener('pageshow', onPageShow);
    window.addEventListener('online', onOnline);

    removeLifecycleListeners = () => {
      document.removeEventListener('visibilitychange', onVisibilityChange);
      document.removeEventListener('resume', onResume);
      window.removeEventListener('pageshow', onPageShow);
      window.removeEventListener('online', onOnline);
    };
  }

  async function initialize(): Promise<void> {
    disposed = false;
    loading = true;
    error = null;
    try {
      await initOrfevreWasm();
      try {
        currentUser = await api.current();
      } catch {
        currentUser = null;
      }
      await reloadManifests({ forceRefreshCached: false });
      void refreshRoomMembers();

      connectNotify();
      attachLifecycleListeners();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
      throw err;
    } finally {
      loading = false;
    }
  }

  function dispose(): void {
    disposed = true;
    if (removeLifecycleListeners) {
      removeLifecycleListeners();
      removeLifecycleListeners = null;
    }
    if (unsubscribeNotify) {
      unsubscribeNotify();
      unsubscribeNotify = null;
    }
    hooks.onDisposeSubStores();
  }

  return {
    get roomId() {
      return roomId;
    },
    get api() {
      return api;
    },
    get loading() {
      return loading;
    },
    get error() {
      return error;
    },
    get currentUser() {
      return currentUser;
    },
    get currentUserId() {
      return currentUserId;
    },
    get canUseAssets() {
      return canUseAssets;
    },
    get manifests() {
      return manifests;
    },
    get rootManifest() {
      return rootManifest;
    },
    get rAuthTable() {
      return rAuthTable;
    },
    get postmaskTable() {
      return postmaskTable;
    },
    get userRAuthBits() {
      return userRAuthBits;
    },
    get userPostmaskBits() {
      return userPostmaskBits;
    },
    get canReadRoom() {
      return canReadRoom;
    },
    get canWriteRoom() {
      return canWriteRoom;
    },
    get isRoomOwner() {
      return isRoomOwner;
    },
    get effectiveRole() {
      return effectiveRole;
    },
    get lobbyRoomDataAddr() {
      return lobbyRoomDataAddr;
    },
    get roomName() {
      return roomName;
    },
    get activeJargonExtensions() {
      return activeJargonExtensions;
    },
    get stateCache() {
      return stateCache;
    },
    get userProfiles() {
      return userProfiles;
    },
    get roomMembers() {
      return roomMembers;
    },
    get roomMembersLoaded() {
      return roomMembersLoaded;
    },
    get roomMemberUserIds() {
      return roomMemberUserIds;
    },
    get activeRoomMemberUserIds() {
      return activeRoomMemberUserIds;
    },
    canOwnManifest,
    canReadState,
    canWriteState,
    canWriteEphemeral,
    getStateEntries,
    patchStateCacheOptimistic,
    refreshState,
    ensureStatesLoaded,
    loadEssentialStates,
    mutateState,
    reloadManifests,
    persistManifestFrom,
    tombstoneManifest,
    updateRoomAuth,
    setUserRole,
    setRoomJargonExtensions,
    resolveUserProfiles,
    rememberUserProfile,
    setUserProfiles,
    refreshRoomMembers,
    recordCurrentRoomVisit,
    syncRoomMeta,
    initialize,
    dispose,
    resyncAfterResume,
  };
}

export type RoomSessionStore = ReturnType<typeof createRoomSessionStore>;
