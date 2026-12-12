import { stringify as stringifyToml } from 'smol-toml';
import type { AlhalteApi } from './api';
import {
  declareJargon,
  executeJargon,
  isOfficialJargonId,
  loadJargonEntry,
  type JargonScript,
  type OfficialJargonId,
} from './jargon';
import {
  buildWorldFromLocks,
  resolveChannelTimeline,
  resolveCharacterStatusSnapshotKeys,
  type ChannelCacheEntry,
  type JargonTimelineContext,
} from './jargonTimeline';
import { applyMaterialYouFromImageUrl } from './materialYou';
import { serializeRoomMeta } from './resolvers';
import {
  convertCcfoliaCharacter,
  flattenToml,
} from './orfevre';
import { exportRoomOrSceneLog, type ExportLogOptions } from './roomExport';
import {
  BINDING_CHARACTER_PROFILE,
  BINDING_CHARACTER_SECRET,
  BINDING_CHARACTER_STATUS,
  BINDING_LOBBY_LOG_PREFIX,
  BINDING_LOBBY_ROOMDATA,
  BINDING_SCENE_LOG_PREFIX,
  BINDING_SCENE_TABLETOP,
  PERM_ALL,
  PERM_NONE,
  PERM_OWNERSHIP,
  PERM_READ,
  PERM_READ_WRITE,
  PERM_WRITE,
  POSTMASK_ALLOW_ALL,
  POSTMASK_OMNISCIENT_SPECTATOR,
  POSTMASK_PASSTHROUGH,
  POSTMASK_SPECTATOR,
  ROOT_MANIFEST_ID,
  SCHEME_CHARACTER,
  SCHEME_SCENE,
  SCHEME_TEMPLATE,
  SCHEME_TOMBSTONE,
  detectRolePreset,
  evalCAuth,
  evalPostmask,
  evalRAuth,
  formatAddress64,
  formatManifestId,
  parseAddress64,
  parseAuthMap,
  parseHead96,
  parseManifestBody,
  parseManifestRecord,
  rolePresetToAuth,
  rolePresetValues,
  serializeAuthMap,
  serializeManifest,
  serializeManifestBody,
  type AuthMap,
  type ManifestSerializeInput,
  type PostmaskTable,
} from './roomAuth';
import {
  PANEL_MUTATE_THROTTLE_MS,
  asBool,
  asNumber,
  asString,
  buildPanelEntries,
  buildPieceEntries,
  buildTabletopReplaceDiff,
  createThrottle,
  decodeBase64Bytes,
  extractTabletopDataEntries,
  getHeadScenes,
  getScenePieceCharacterIds,
  isTabletopDataKey,
  panelDeleteKeys,
  parseCcfoliaProfileToml,
  parseCharacterProfile,
  parseCharacterStatus,
  parseJsonRecord,
  parseSceneDag,
  parseStateLeaf,
  parseTabletopItems,
  pieceDeleteKeys,
  randomHex32,
  randomHex8,
  sortCharactersByInitiative,
  toCanonicalProfileEntries,
  unquoteTomlSegment,
  type ParsedCcfoliaProfile,
  type ParsedCharacterProfile,
  type ParsedCharacterStatus,
} from './roomParsers';
import type {
  BackgroundImage,
  BanquetteNotifyEvent,
  BgmTrack,
  CatchupMessageItem,
  ChannelAppendResult,
  CharacterEmotionEntry,
  CharacterParameterEntry,
  CharacterStatusEntry,
  CharacterView,
  ChatMessage,
  FieldPanelItem,
  FieldPieceItem,
  GenerastNode,
  LogTabRef,
  ManifestResourceEntry,
  ParsedManifest,
  RoomMember,
  RoomRolePreset,
  SceneView,
  SessionInfo,
  TabletopTemplateView,
  UserProfile,
  Vec2,
  Vec3,
} from './types';

// Re-export split module symbols so all existing component & test imports stay intact.
export {
  BINDING_CHARACTER_PROFILE,
  BINDING_CHARACTER_SECRET,
  BINDING_CHARACTER_STATUS,
  BINDING_LOBBY_LOG_PREFIX,
  BINDING_LOBBY_ROOMDATA,
  BINDING_SCENE_LOG_PREFIX,
  BINDING_SCENE_TABLETOP,
  PANEL_MUTATE_THROTTLE_MS,
  PERM_ALL,
  PERM_NONE,
  PERM_OWNERSHIP,
  PERM_READ,
  PERM_READ_WRITE,
  PERM_WRITE,
  POSTMASK_ALLOW_ALL,
  POSTMASK_OMNISCIENT_SPECTATOR,
  POSTMASK_PASSTHROUGH,
  POSTMASK_SPECTATOR,
  ROOT_MANIFEST_ID,
  SCHEME_CHARACTER,
  SCHEME_SCENE,
  SCHEME_TEMPLATE,
  SCHEME_TOMBSTONE,
  asBool,
  asNumber,
  asString,
  buildPanelEntries,
  buildPieceEntries,
  buildTabletopReplaceDiff,
  buildWorldFromLocks,
  createThrottle,
  decodeBase64Bytes,
  detectRolePreset,
  evalCAuth,
  evalPostmask,
  evalRAuth,
  extractTabletopDataEntries,
  formatAddress64,
  formatManifestId,
  getHeadScenes,
  getScenePieceCharacterIds,
  isTabletopDataKey,
  panelDeleteKeys,
  parseAddress64,
  parseAuthMap,
  parseCcfoliaProfileToml,
  parseCharacterProfile,
  parseCharacterStatus,
  parseHead96,
  parseJsonRecord,
  parseManifestBody,
  parseManifestRecord,
  parseSceneDag,
  parseStateLeaf,
  parseTabletopItems,
  pieceDeleteKeys,
  randomHex8,
  resolveChannelTimeline,
  resolveCharacterStatusSnapshotKeys,
  rolePresetToAuth,
  rolePresetValues,
  serializeAuthMap,
  serializeManifest,
  serializeManifestBody,
  sortCharactersByInitiative,
  toCanonicalProfileEntries,
  unquoteTomlSegment,
};
export type {
  AuthMap,
  ChannelCacheEntry,
  JargonTimelineContext,
  ManifestSerializeInput,
  ParsedCcfoliaProfile,
  ParsedCharacterProfile,
  ParsedCharacterStatus,
  PostmaskTable,
};

// ============================================================================
// Room Store Types
// ============================================================================

export interface SendMessageOptions {
  speaker?: string;
  characterId?: string;
  emotion?: string;
  replyTo?: string;
  attachments?: string[];
  staging?: string;
  scripts?: JargonScript[];
}

export interface CreateSceneOptions {
  parents?: string[];
  copyTabletopFrom?: string;
  tabs?: string[];
  isSecret?: boolean;
  allowedUserIds?: string[];
  assignedUserIds?: string[];
  initialPieces?: FieldPieceItem[];
}

export interface SplitSceneTargetSpec {
  name?: string;
  isSecret?: boolean;
  templateSceneId?: string | null;
  userIds: string[];
}

export interface CreateCharacterInput {
  name: string;
  picture?: string;
  icon?: string;
  initiative?: number | null;
  hideStatus?: boolean;
  memo?: string;
  refUrl?: string;
  chatPalette?: string[];
  statuses?: CharacterStatusEntry[];
  parameters?: CharacterParameterEntry[];
  emotions?: CharacterEmotionEntry[];
}

export interface UpdateCharacterStatusInput {
  initiative?: number | null;
  statuses?:
    | CharacterStatusEntry[]
    | Record<string, { current?: number; value?: number; max?: number }>;
  parameters?: CharacterParameterEntry[];
}

export interface UpdateRoomAuthInput {
  rAuth?: AuthMap;
  postmask?: AuthMap;
}

export interface CreateTabOptions {
  defaultAuth?: number;
}

export type { ExportLogOptions };

interface StateCacheEntry {
  incrn: string;
  seq: number;
  entries: Record<string, string>;
  awaitingRead: boolean;
  pendingDeltas: Array<{
    incrn: string;
    seq: number;
    set: Record<string, string>;
    delete: string[];
  }>;
}

// ============================================================================
// Room Store (Svelte 5 Runes)
// ============================================================================

/** Creates a Svelte 5 runes-based reactive room store for a given `roomId`. */
export function createRoomStore(roomId: string, api: AlhalteApi) {
  let loading = $state(false);
  let sceneSwitching = $state(false);
  let sceneSwitchToken = 0;
  let loadingChannelAddrs = $state<Record<string, number>>({});
  let error = $state<string | null>(null);
  let currentUser = $state<SessionInfo | null>(null);
  let manifests = $state<ParsedManifest[]>([]);
  let stateCache = $state<Record<string, StateCacheEntry>>({});
  let channelCache = $state<Record<string, ChannelCacheEntry>>({});
  let userProfiles = $state<Record<string, UserProfile>>({});
  let roomMembers = $state<RoomMember[]>([]);
  let roomMembersLoaded = $state(false);
  const snapshotCache = new Map<string, Record<string, string>>();
  let activeSceneId = $state<string>(ROOT_MANIFEST_ID);
  let activeTabAddr = $state<string>('');
  let lastAppliedBgiTin = '';

  let unsubscribeNotify: (() => void) | null = null;
  let removeLifecycleListeners: (() => void) | null = null;
  let disposed = false;
  let sseNeedsReconnect = false;
  let resyncPromise: Promise<void> | null = null;
  let lastResyncAt = 0;
  const panelThrottleMap = new Map<
    string,
    ReturnType<typeof createThrottle<[Record<string, unknown>, string[]]>>
  >();

  const currentUserId = $derived(currentUser?.user_id ?? null);
  const isAuthenticated = $derived(Boolean(currentUser));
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

  function canOwnManifest(manifestId: string): boolean {
    const id = formatManifestId(manifestId);
    if (id === ROOT_MANIFEST_ID) return isRoomOwner;
    if (!canWriteRoom) return false;
    const m = manifests.find((item) => item.manifestId === id);
    if (!m?.metaAuth) return false;
    return (evalCAuth(m.metaAuth, postmaskTable, currentUserId) & PERM_OWNERSHIP) !== 0;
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

  function canEditCharacter(char: CharacterView): boolean {
    return (
      canWriteRoom &&
      (char.canWriteStatus ||
        canWriteState(char.profileStateAddr) ||
        canOwnManifest(char.manifestId))
    );
  }

  function canDeleteCharacter(char: CharacterView): boolean {
    return canWriteRoom && canOwnManifest(char.manifestId);
  }

  const lobbyRoomDataAddr = $derived(
    rootManifest?.states.find((s) => s.binding === BINDING_LOBBY_ROOMDATA)?.addrHex ?? '',
  );
  const roomData = $derived(
    lobbyRoomDataAddr ? (stateCache[lobbyRoomDataAddr]?.entries ?? {}) : {},
  );
  const roomName = $derived(asString(roomData, 'name') ?? 'Alhalte Room');

  const DEFAULT_JARGON_EXTENSIONS: string[] = ['coc6', 'cccl', 'aozora'];

  const activeJargonExtensions = $derived.by<string[]>(() => {
    const extRaw = parseStateLeaf(roomData.extensions);
    if (Array.isArray(extRaw)) {
      const seen = new Set<string>();
      const out: string[] = [];
      for (const item of extRaw) {
        if (typeof item === 'string' && item.length > 0 && !seen.has(item)) {
          seen.add(item);
          out.push(item);
        }
      }
      return out;
    }

    // Legacy fallback for rooms written with separate `jargon.presets` / `jargon.custom_tins`
    const hasLegacyPresets = 'jargon.presets' in roomData;
    const hasLegacyCustom = 'jargon.custom_tins' in roomData;
    if (!hasLegacyPresets && !hasLegacyCustom) {
      return [...DEFAULT_JARGON_EXTENSIONS];
    }

    const presetsRaw = parseStateLeaf(roomData['jargon.presets']);
    const customRaw = parseStateLeaf(roomData['jargon.custom_tins']);
    const merged: string[] = [];
    const seen = new Set<string>();
    const pushUnique = (val: unknown) => {
      if (typeof val === 'string' && val.length > 0 && !seen.has(val)) {
        seen.add(val);
        merged.push(val);
      }
    };
    if (Array.isArray(presetsRaw)) {
      for (const v of presetsRaw) pushUnique(v);
    } else if (!hasLegacyPresets) {
      for (const v of DEFAULT_JARGON_EXTENSIONS) pushUnique(v);
    }
    if (Array.isArray(customRaw)) {
      for (const v of customRaw) pushUnique(v);
    }
    return merged;
  });

  const activeJargonPresets = $derived.by<OfficialJargonId[]>(() =>
    activeJargonExtensions.filter((v): v is OfficialJargonId => isOfficialJargonId(v)),
  );

  const activeJargonCustomTins = $derived.by<string[]>(() =>
    activeJargonExtensions.filter((v) => !isOfficialJargonId(v)),
  );

  function buildTabRef(
    manifestId: string,
    ch: ManifestResourceEntry,
    isGlobal: boolean,
  ): LogTabRef {
    const cBits = evalCAuth(ch.auth, postmaskTable, currentUserId);
    const prefix = isGlobal ? BINDING_LOBBY_LOG_PREFIX : BINDING_SCENE_LOG_PREFIX;
    const rawName = ch.binding.startsWith(prefix) ? ch.binding.slice(prefix.length) : ch.binding;
    return {
      name: rawName || (isGlobal ? '雑談' : 'シーン'),
      addrHex: ch.addrHex,
      binding: ch.binding,
      isGlobal,
      manifestId,
      channelPtr: ch.ptr,
      canRead: canReadRoom && (cBits & PERM_READ) !== 0,
      canWrite: canWriteRoom && (cBits & PERM_WRITE) !== 0,
      isOwner: (cBits & PERM_OWNERSHIP) !== 0,
    };
  }

  const globalTabs = $derived.by<LogTabRef[]>(() => {
    if (!rootManifest) return [];
    return rootManifest.channels
      .filter((ch) => ch.binding.startsWith(BINDING_LOBBY_LOG_PREFIX))
      .map((ch) => buildTabRef(rootManifest.manifestId, ch, true));
  });

  const scenes = $derived.by<SceneView[]>(() =>
    parseSceneDag(
      manifests,
      (addr) => stateCache[addr]?.entries ?? {},
      (m) =>
        m.channels
          .filter((ch) => ch.binding.startsWith(BINDING_SCENE_LOG_PREFIX))
          .map((ch) => buildTabRef(m.manifestId, ch, false)),
    ),
  );

  const lobbyScene = $derived(scenes.find((s) => s.isLobby));
  const activeScene = $derived(
    scenes.find((s) => s.manifestId === activeSceneId) ?? scenes[0],
  );

  const templates = $derived.by<TabletopTemplateView[]>(() => {
    const list: Array<{ manifestNum: number; view: TabletopTemplateView }> = [];
    for (const m of manifests) {
      if (m.scheme !== SCHEME_TEMPLATE) continue;
      const tabletopEntry = m.states.find((s) => s.binding === BINDING_SCENE_TABLETOP);
      const tabletopAddr = tabletopEntry?.addrHex ?? formatAddress64(m.manifestId, 1);
      const ttEntries = stateCache[tabletopAddr]?.entries ?? {};
      const parsedTt = parseTabletopItems(ttEntries);
      const tplName =
        m.name?.trim() || asString(ttEntries, 'name')?.trim() || `テンプレート ${m.manifestNum}`;
      list.push({
        manifestNum: m.manifestNum,
        view: {
          manifestId: m.manifestId,
          name: tplName,
          tabletopStateAddr: tabletopAddr,
          panels: parsedTt.panels,
          pieces: parsedTt.pieces,
          bgms: parsedTt.bgms,
          bgi: parsedTt.bgi,
          canWrite: canWriteState(tabletopAddr),
          canDelete: canWriteRoom && canOwnManifest(m.manifestId),
        },
      });
    }
    list.sort((a, b) => a.manifestNum - b.manifestNum);
    return list.map((item) => item.view);
  });

  const characters = $derived.by<CharacterView[]>(() => {
    const list: CharacterView[] = [];
    for (const m of manifests) {
      if (m.scheme !== SCHEME_CHARACTER) continue;
      const profileEntry = m.states.find((s) => s.binding === BINDING_CHARACTER_PROFILE);
      const statusEntry = m.states.find((s) => s.binding === BINDING_CHARACTER_STATUS);
      const secretEntry = m.states.find((s) => s.binding === BINDING_CHARACTER_SECRET);

      const profileAddr = profileEntry?.addrHex ?? formatAddress64(m.manifestId, 1);
      const statusAddr = statusEntry?.addrHex ?? formatAddress64(m.manifestId, 2);
      const secretAddr = secretEntry?.addrHex ?? formatAddress64(m.manifestId, 3);

      const statusBits = statusEntry
        ? evalCAuth(statusEntry.auth, postmaskTable, currentUserId)
        : 0;
      const canReadStatus = canReadRoom && (statusBits & PERM_READ) !== 0;
      const canWriteStatus = canWriteRoom && (statusBits & PERM_WRITE) !== 0;

      const pEntries = stateCache[profileAddr]?.entries ?? {};
      const sEntries = canReadStatus ? (stateCache[statusAddr]?.entries ?? {}) : {};

      const profile = parseCharacterProfile(
        pEntries,
        m.name ?? `Character ${m.manifestId}`,
      );
      const status = canReadStatus
        ? parseCharacterStatus(sEntries)
        : { initiative: null, statuses: [], parameters: [] };

      const ownerUserIdSet = new Set<string>();
      if (m.metaAuth?.users) {
        for (const [uid, bits] of Object.entries(m.metaAuth.users)) {
          if ((bits & PERM_OWNERSHIP) !== 0) {
            const norm = uid.trim().toLowerCase();
            if (norm) ownerUserIdSet.add(norm);
          }
        }
      }

      list.push({
        manifestId: m.manifestId,
        profileStateAddr: profileAddr,
        statusStateAddr: statusAddr,
        secretStateAddr: secretAddr,
        ownerUserIds: [...ownerUserIdSet],
        name: profile.name,
        picture: profile.picture,
        icon: profile.icon,
        canReadStatus,
        canWriteStatus,
        initiative: status.initiative,
        statuses: status.statuses,
        parameters: status.parameters,
        emotions: profile.emotions,
        memo: profile.memo,
        refUrl: profile.refUrl,
        chatPalette: profile.chatPalette,
      });
    }
    return sortCharactersByInitiative(list);
  });

  const messagesByChannel = $derived.by<Record<string, ChatMessage[]>>(() => {
    const out: Record<string, ChatMessage[]> = {};
    for (const [addr, entry] of Object.entries(channelCache)) {
      out[addr] = entry.messages;
    }
    return out;
  });

  const activeTabMessages = $derived(
    activeTabAddr ? (channelCache[activeTabAddr]?.messages ?? []) : [],
  );

  const sceneLoading = $derived(
    loading ||
      sceneSwitching ||
      (Boolean(activeTabAddr) &&
        (loadingChannelAddrs[activeTabAddr] ?? 0) > 0 &&
        !(activeTabAddr in channelCache)),
  );

  const activeBgms = $derived(activeScene?.bgms ?? []);
  const activeBgi = $derived(activeScene?.bgi);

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
    for (const s of scenes) {
      for (const uid of s.userIds) {
        const norm = uid.trim().toLowerCase();
        if (norm) ids.add(norm);
      }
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
  // Internal Helpers
  // -------------------------------------------------------------------------

  function applyBgiMaterialYouIfNeeded(bgi: BackgroundImage | undefined): void {
    const tin = bgi?.tin ?? '';
    if (tin === lastAppliedBgiTin) return;
    lastAppliedBgiTin = tin;
    const url = tin ? api.downloadUrl(tin) : null;
    void applyMaterialYouFromImageUrl(url);
  }

  async function resolveActiveJargonScripts(): Promise<JargonScript[]> {
    const scripts: JargonScript[] = [];
    for (const entry of activeJargonExtensions) {
      try {
        scripts.push(await loadJargonEntry(entry, api));
      } catch {
        // Ignore unavailable official preset or missing cellar tin
      }
    }
    return scripts;
  }

  function createTimelineContext(): JargonTimelineContext {
    return {
      roomId,
      api,
      manifests,
      postmaskTable,
      isRoomOwner,
      characters,
      scenes,
      activeScene,
      snapshotCache,
      userProfiles,
      onUserProfilesUpdated: (nextProfiles) => {
        userProfiles = nextProfiles;
      },
      resolveActiveJargonScripts,
    };
  }

  async function loadAllReadableStates(): Promise<void> {
    const tasks: Promise<void>[] = [];
    for (const m of manifests) {
      for (const st of m.states) {
        const eff = evalCAuth(st.auth, postmaskTable, currentUserId);
        if (canReadRoom && (eff & PERM_READ) !== 0) {
          tasks.push(refreshState(st.addrHex));
        }
      }
    }
    await Promise.allSettled(tasks);
  }

  async function reloadManifests(): Promise<void> {
    const records = await api.listManifests(roomId);
    manifests = records.map(parseManifestRecord);

    if (!manifests.some((m) => m.manifestId === activeSceneId)) {
      const firstScene = manifests.find((m) => m.scheme === SCHEME_SCENE) ?? manifests[0];
      if (firstScene) activeSceneId = firstScene.manifestId;
    }

    await loadAllReadableStates();

    const candidateTabs = [
      ...(activeScene?.localTabs ?? []),
      ...globalTabs,
    ].filter((t) => t.canRead);
    if (
      candidateTabs.length > 0 &&
      (!activeTabAddr || !candidateTabs.some((t) => t.addrHex === activeTabAddr))
    ) {
      activeTabAddr = candidateTabs[0].addrHex;
    }
    if (activeTabAddr) {
      await catchupChannel(activeTabAddr);
    }
    applyBgiMaterialYouIfNeeded(activeScene?.bgi);
  }

  function handleNotifyEvent(evt: BanquetteNotifyEvent): void {
    if (evt.type === 'channel_head') {
      const { channelAddr, seq } = parseHead96(evt.head);
      const addr = (evt.channel || channelAddr).toLowerCase();
      const curSeq = channelCache[addr]?.localHeadSeq ?? 0;
      if (seq > curSeq || addr === activeTabAddr) {
        void catchupChannel(addr);
      }
      return;
    }

    if (evt.type === 'state_delta') {
      const addr = evt.state.toLowerCase();
      const decoder = new TextDecoder();
      const decodedSet: Record<string, string> = {};
      for (const [k, rawVal] of Object.entries(evt.set)) {
        if (rawVal instanceof Uint8Array) {
          decodedSet[k] = decoder.decode(rawVal);
        } else if (Array.isArray(rawVal)) {
          decodedSet[k] = decoder.decode(new Uint8Array(rawVal));
        } else {
          decodedSet[k] = String(rawVal);
        }
      }

      const existing = stateCache[addr];
      if (!existing) {
        void refreshState(addr);
        return;
      }

      if (existing.awaitingRead) {
        existing.pendingDeltas.push({
          incrn: evt.incrn,
          seq: evt.seq,
          set: decodedSet,
          delete: evt.delete,
        });
        return;
      }

      if (evt.incrn === existing.incrn && evt.seq === existing.seq + 1) {
        const nextEntries = { ...existing.entries, ...decodedSet };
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
        if (addr === activeScene?.tabletopStateAddr) {
          applyBgiMaterialYouIfNeeded(activeScene.bgi);
        }
      } else if (evt.incrn === existing.incrn && evt.seq <= existing.seq) {
        // Duplicate or already-applied delta
      } else {
        void refreshState(addr);
      }
      return;
    }

    if (evt.type === 'manifest_new' || evt.type === 'manifest_set') {
      void reloadManifests();
    }
  }

  // -------------------------------------------------------------------------
  // Public Actions
  // -------------------------------------------------------------------------

  const canWriteTabletop = $derived(canWriteState(activeScene?.tabletopStateAddr));
  const canCreateLocalTab = $derived(
    Boolean(activeScene) && canOwnManifest(activeScene!.manifestId),
  );
  const canCreateGlobalTab = $derived(isRoomOwner);
  const canSplitScene = $derived(
    Boolean(activeScene) && canWriteRoom && (isRoomOwner || canOwnManifest(activeScene!.manifestId)),
  );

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
        await reloadManifests();
      } catch {
        // Ignore transient network errors during wake-up; next event/retry will recover
      }
      const otherChannels = Object.keys(channelCache).filter((addr) => addr !== activeTabAddr);
      if (otherChannels.length > 0) {
        await Promise.allSettled(otherChannels.map((addr) => catchupChannel(addr)));
      }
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
      try {
        currentUser = await api.current();
      } catch {
        currentUser = null;
      }
      await reloadManifests();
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
    for (const throttled of panelThrottleMap.values()) {
      throttled.flush();
    }
    panelThrottleMap.clear();
  }

  async function refreshRoomMembers(): Promise<RoomMember[]> {
    if (typeof api.listRoomMembers !== 'function') {
      return roomMembers;
    }
    try {
      const list = await api.listRoomMembers(roomId);
      roomMembers = list;
      roomMembersLoaded = true;
      const missingIds = list
        .map((m) => m.user_id)
        .filter((uid) => uid && !(uid in userProfiles));
      if (missingIds.length > 0 && typeof api.resolveUsers === 'function') {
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
      return list;
    } catch {
      return roomMembers;
    }
  }

  async function refreshState(addrHex: string): Promise<void> {
    const addr = addrHex.toLowerCase();
    const prev = stateCache[addr];
    const entry: StateCacheEntry = prev
      ? { ...prev, awaitingRead: true, pendingDeltas: [] }
      : { incrn: '', seq: 0, entries: {}, awaitingRead: true, pendingDeltas: [] };
    stateCache = { ...stateCache, [addr]: entry };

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
      if (addr === activeScene?.tabletopStateAddr) {
        applyBgiMaterialYouIfNeeded(activeScene.bgi);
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
    }
  }

  async function catchupChannel(channelAddrHex: string): Promise<ChatMessage[]> {
    const addr = channelAddrHex.toLowerCase();
    loadingChannelAddrs = {
      ...loadingChannelAddrs,
      [addr]: (loadingChannelAddrs[addr] ?? 0) + 1,
    };
    try {
      const existing = channelCache[addr] ?? {
        localHeadSeq: 0,
        rawItems: new Map<number, CatchupMessageItem>(),
        messages: [],
      };
      const items = await api.catchupChannel(roomId, addr, existing.localHeadSeq);
      if (items.length === 0 && addr in channelCache) {
        return existing.messages;
      }

      const nextRaw = new Map(existing.rawItems);
      let maxSeq = existing.localHeadSeq;
      for (const item of items) {
        nextRaw.set(item.seq, item);
        if (item.seq > maxSeq) maxSeq = item.seq;
      }

      const updatedEntry: ChannelCacheEntry = {
        localHeadSeq: maxSeq,
        rawItems: nextRaw,
        messages: existing.messages,
      };
      const messages = await resolveChannelTimeline(createTimelineContext(), addr, updatedEntry);
      updatedEntry.messages = messages;

      channelCache = {
        ...channelCache,
        [addr]: updatedEntry,
      };
      return messages;
    } finally {
      const nextCount = (loadingChannelAddrs[addr] ?? 1) - 1;
      if (nextCount <= 0) {
        const nextMap = { ...loadingChannelAddrs };
        delete nextMap[addr];
        loadingChannelAddrs = nextMap;
      } else {
        loadingChannelAddrs = { ...loadingChannelAddrs, [addr]: nextCount };
      }
    }
  }

  async function setActiveScene(sceneManifestId: string): Promise<void> {
    const id = formatManifestId(sceneManifestId);
    const token = ++sceneSwitchToken;
    activeSceneId = id;
    const scene = scenes.find((s) => s.manifestId === id);
    if (!scene) return;

    applyBgiMaterialYouIfNeeded(scene.bgi);
    const readableLocal = scene.localTabs.find((t) => t.canRead);
    if (!readableLocal) return;

    sceneSwitching = true;
    try {
      await setActiveTab(readableLocal.addrHex);
    } finally {
      if (sceneSwitchToken === token) {
        sceneSwitching = false;
      }
    }
  }

  async function setActiveTab(channelAddrHex: string): Promise<void> {
    const addr = channelAddrHex.toLowerCase();
    activeTabAddr = addr;
    await catchupChannel(addr);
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
        nextEntries[k] = typeof v === 'string' ? v : JSON.stringify(v);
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
    if (
      addr === lobbyRoomDataAddr &&
      typeof setMap.name === 'string' &&
      isRoomOwner &&
      currentUser &&
      typeof api.updateRoomMeta === 'function'
    ) {
      void api
        .updateRoomMeta(
          roomId,
          serializeRoomMeta({ name: setMap.name, thumbnail: activeBgi?.tin }),
        )
        .catch(() => {});
    }
  }

  async function sendMessage(
    channelAddrHex: string,
    content: string,
    options: SendMessageOptions = {},
  ): Promise<ChannelAppendResult> {
    const addr = channelAddrHex.toLowerCase();
    const { manifestId } = parseAddress64(addr);
    const msgScene = scenes.find((s) => s.manifestId === manifestId) ?? activeScene;
    const speakerChar = options.characterId
      ? characters.find((c) => c.manifestId === formatManifestId(options.characterId!))
      : undefined;

    const scripts = options.scripts ?? (await resolveActiveJargonScripts());
    const snapMap: Record<string, number> = {};
    let declaredKeys: string[] = [];

    if (scripts.length > 0 && content.length > 0) {
      try {
        declaredKeys = await declareJargon(scripts, content, {
          speaker_state_prefix: speakerChar?.manifestId,
          scene_state_prefix: msgScene?.manifestId,
        });
      } catch {
        declaredKeys = [];
      }
    }

    if (declaredKeys.length > 0) {
      if (speakerChar) {
        const statusKeys: string[] = [];
        const secretKeys: string[] = [];
        for (const k of declaredKeys) {
          if (k.startsWith('me.secret.') || k.startsWith(`${speakerChar.manifestId}.secret.`)) {
            secretKeys.push(k);
          } else if (
            k.startsWith('me.status.') ||
            k.startsWith('me.parameter.') ||
            k.startsWith(`${speakerChar.manifestId}.status.`) ||
            k.startsWith(`${speakerChar.manifestId}.parameter.`)
          ) {
            statusKeys.push(k);
          }
        }
        if (statusKeys.length > 0 && speakerChar.canReadStatus) {
          const allStatusKeys = Object.keys(stateCache[speakerChar.statusStateAddr]?.entries ?? {});
          const takeKeys = resolveCharacterStatusSnapshotKeys(
            statusKeys,
            speakerChar.manifestId,
            allStatusKeys,
          );
          if (takeKeys.length > 0) {
            const snap = await api.takeSnapshot(roomId, speakerChar.statusStateAddr, takeKeys);
            snapMap[speakerChar.statusStateAddr] = snap.snap;
          }
        }
        if (secretKeys.length > 0) {
          try {
            const secretSnapKeys = Object.keys(
              stateCache[speakerChar.secretStateAddr]?.entries ?? { pepper: '' },
            );
            const snap = await api.takeSnapshot(
              roomId,
              speakerChar.secretStateAddr,
              secretSnapKeys.length > 0 ? secretSnapKeys : ['pepper'],
            );
            snapMap[speakerChar.secretStateAddr] = snap.snap;
          } catch {
            // Viewer/sender lacks secret read permission; omit snap so Jargon sees 'denied'
          }
        }
      }

      if (msgScene && declaredKeys.some((k) => k.startsWith('here.'))) {
        const ttKeys = Object.keys(stateCache[msgScene.tabletopStateAddr]?.entries ?? {});
        if (ttKeys.length > 0) {
          const snap = await api.takeSnapshot(roomId, msgScene.tabletopStateAddr, ttKeys);
          snapMap[msgScene.tabletopStateAddr] = snap.snap;
        }
      }
    }

    const msgTable: Record<string, unknown> = {
      content,
      ...(options.speaker ? { speaker: options.speaker } : {}),
      ...(speakerChar ? { character_id: speakerChar.manifestId } : {}),
      ...(options.emotion ? { emotion: options.emotion } : {}),
      ...(options.replyTo ? { reply_to: options.replyTo } : {}),
      ...(options.attachments && options.attachments.length > 0
        ? { attachments: options.attachments }
        : {}),
      ...(options.staging ? { staging: options.staging } : {}),
    };
    if (Object.keys(snapMap).length > 0) {
      msgTable.lock = { snap: snapMap };
    }

    const payloadToml = stringifyToml({ message: msgTable });
    const appendRes = await api.appendChannel(roomId, addr, payloadToml);

    // Sender writes back Jargon deltas (e.g. cccl :HP-3)
    if (scripts.length > 0 && speakerChar && speakerChar.canWriteStatus && content.length > 0) {
      try {
        const locksForRun: Record<string, Record<string, string>> = {};
        for (const [stAddr, snapNum] of Object.entries(snapMap)) {
          if (stateCache[stAddr]?.entries) {
            locksForRun[stAddr] = stateCache[stAddr].entries;
          } else {
            const fetched = await api.getSnapshots(roomId, stAddr, [snapNum]);
            if (fetched[0]) locksForRun[stAddr] = fetched[0].entries;
          }
        }
        const { world, deniedKeys, deniedPrefixes } = buildWorldFromLocks(
          locksForRun,
          speakerChar,
        );
        const execOut = await executeJargon(scripts, {
          input: content,
          entropy: appendRes.entropy,
          speaker_state_prefix: speakerChar.manifestId,
          scene_state_prefix: msgScene?.manifestId,
          world,
          denied_keys: deniedKeys,
          denied_prefixes: deniedPrefixes,
        });

        const statusMutateSet: Record<string, unknown> = {};
        const prefix = `${speakerChar.manifestId}.status.`;
        for (const [k, v] of Object.entries(execOut.deltas)) {
          if (k.startsWith(prefix)) {
            const rawStatusKey = k.slice(prefix.length);
            const label = rawStatusKey.endsWith('-current')
              ? rawStatusKey.slice(0, -'-current'.length)
              : rawStatusKey;
            statusMutateSet[`argenterie.status.${label}.value`] = v;
          }
        }
        if (Object.keys(statusMutateSet).length > 0) {
          await mutateState(speakerChar.statusStateAddr, statusMutateSet);
        }
      } catch {
        // Ignore Jargon delta writeback error after append succeeded
      }
    }

    await catchupChannel(addr);
    return appendRes;
  }

  async function editMessage(
    channelAddrHex: string,
    targetHeadHex: string,
    newContent: string,
  ): Promise<ChannelAppendResult> {
    const addr = channelAddrHex.toLowerCase();
    const payload = stringifyToml({
      message: {
        op: 'edit',
        target: targetHeadHex.toLowerCase(),
        content: newContent,
      },
    });
    const res = await api.appendChannel(roomId, addr, payload);
    await catchupChannel(addr);
    return res;
  }

  async function deleteMessage(
    channelAddrHex: string,
    targetHeadHex: string,
  ): Promise<ChannelAppendResult> {
    const addr = channelAddrHex.toLowerCase();
    const payload = stringifyToml({
      message: {
        op: 'delete',
        target: targetHeadHex.toLowerCase(),
      },
    });
    const res = await api.appendChannel(roomId, addr, payload);
    await catchupChannel(addr);
    return res;
  }

  async function createScene(
    name: string,
    options: CreateSceneOptions = {},
  ): Promise<string> {
    const creatorUid = currentUserId ? currentUserId.toLowerCase() : null;
    const isSecret = Boolean(options.isSecret);
    const allowedSet = new Set(
      (options.allowedUserIds ?? [])
        .map((u) => u.trim().toLowerCase())
        .filter((u) => u.length > 0),
    );

    const creatorUsers: Record<string, number> = creatorUid ? { [creatorUid]: PERM_ALL } : {};
    let metaAuth: AuthMap = { default: PERM_READ_WRITE, users: { ...creatorUsers } };
    let rwAuth: AuthMap = { default: PERM_READ_WRITE, users: { ...creatorUsers } };

    if (isSecret) {
      const metaUsers = { ...creatorUsers };
      const rwUsers = { ...creatorUsers };
      for (const allowedUid of allowedSet) {
        if (allowedUid !== creatorUid) {
          metaUsers[allowedUid] = PERM_READ;
          rwUsers[allowedUid] = PERM_READ_WRITE;
        }
      }
      metaAuth = { default: PERM_NONE, users: metaUsers };
      rwAuth = { default: PERM_NONE, users: rwUsers };
    }
    const stateAuth: AuthMap = { default: rwAuth.default, users: { ...rwAuth.users } };
    const channelAuth: AuthMap = { default: rwAuth.default, users: { ...rwAuth.users } };

    const trimmedName = name.trim();
    const hasName = trimmedName.length > 0;
    const tabs = options.tabs && options.tabs.length > 0 ? options.tabs : ['シーン'];
    const parents = (options.parents ?? []).map(formatManifestId);

    const manifestBody = serializeManifestBody({
      meta: {
        scheme: SCHEME_SCENE,
        ...(hasName ? { name: trimmedName } : {}),
        parents,
        auth: metaAuth,
      },
      states: [
        {
          binding: BINDING_SCENE_TABLETOP,
          ptr: 1,
          auth: stateAuth,
        },
      ],
      channels: tabs.map((tab, idx) => ({
        binding: `${BINDING_SCENE_LOG_PREFIX}${tab}`,
        ptr: idx + 1,
        auth: { default: channelAuth.default, users: { ...channelAuth.users } },
      })),
    });

    const { manifest_id } = await api.newManifest(roomId, manifestBody);
    const newId = formatManifestId(manifest_id);
    const tabletopAddr = formatAddress64(newId, 1);

    const initialSet: Record<string, unknown> = {};
    if (options.copyTabletopFrom) {
      const copyId = formatManifestId(options.copyTabletopFrom);
      const src =
        scenes.find((s) => s.manifestId === copyId) ??
        templates.find((t) => t.manifestId === copyId);
      if (src && stateCache[src.tabletopStateAddr]) {
        for (const [k, v] of Object.entries(stateCache[src.tabletopStateAddr].entries)) {
          if (!isTabletopDataKey(k)) {
            continue;
          }
          if (options.initialPieces !== undefined && k.startsWith('pieces.')) {
            continue;
          }
          initialSet[k] = v;
        }
      }
    }
    if (hasName) {
      initialSet.name = trimmedName;
    }
    for (const rawUid of options.assignedUserIds ?? []) {
      const assignedUid = rawUid.trim().toLowerCase();
      if (assignedUid) {
        initialSet[`argenterie.meta.users.${assignedUid}`] = true;
      }
    }
    for (const piece of options.initialPieces ?? []) {
      const pid = piece.id || randomHex8();
      Object.assign(
        initialSet,
        buildPieceEntries(pid, piece.linkedTo, {
          locked: piece.locked,
          size: piece.size,
          pos: piece.pos,
        }),
      );
    }
    if (Object.keys(initialSet).length > 0) {
      await api.mutateState(roomId, tabletopAddr, initialSet);
    }
    await reloadManifests();
    return newId;
  }

  async function splitScenes(
    sourceSceneManifestId: string,
    targets: SplitSceneTargetSpec[],
    options: { remainingUsersByExistingScene?: Record<string, string[]> } = {},
  ): Promise<string[]> {
    const parentId = formatManifestId(sourceSceneManifestId);
    const sourceScene = scenes.find((s) => s.manifestId === parentId);
    const sourcePieces = sourceScene?.pieces ?? [];

    const createdIds: string[] = [];
    for (const target of targets) {
      const targetUserIds = [
        ...new Set(
          target.userIds.map((u) => u.trim().toLowerCase()).filter((u) => u.length > 0),
        ),
      ];
      const targetUserSet = new Set(targetUserIds);
      const piecesToCopy = sourcePieces.filter((p) => {
        if (!p.linkedTo) return false;
        const linkedCharId = formatManifestId(p.linkedTo);
        const ch = characters.find((c) => c.manifestId === linkedCharId);
        if (!ch) return false;
        return ch.ownerUserIds.some((uid) => targetUserSet.has(uid.toLowerCase()));
      });

      const id = await createScene(target.name ?? '', {
        parents: [parentId],
        isSecret: target.isSecret,
        allowedUserIds: targetUserIds,
        assignedUserIds: targetUserIds,
        copyTabletopFrom: target.templateSceneId ?? undefined,
        initialPieces: piecesToCopy,
      });
      createdIds.push(id);
    }

    if (options.remainingUsersByExistingScene) {
      for (const [rawSceneId, remainingList] of Object.entries(
        options.remainingUsersByExistingScene,
      )) {
        const sceneId = formatManifestId(rawSceneId);
        const existingScene = scenes.find((s) => s.manifestId === sceneId);
        if (!existingScene || !existingScene.tabletopStateAddr) continue;

        const remainingSet = new Set(
          remainingList.map((u) => u.trim().toLowerCase()).filter((u) => u.length > 0),
        );
        const existingEntries = stateCache[existingScene.tabletopStateAddr]?.entries ?? {};
        const deleteKeys: string[] = [];
        for (const k of Object.keys(existingEntries)) {
          const match = /^argenterie\.meta\.users\.(.+)$/.exec(k);
          if (match) {
            const uid = unquoteTomlSegment(match[1]).trim().toLowerCase();
            if (!remainingSet.has(uid)) {
              deleteKeys.push(k);
            }
          }
        }
        const setMap: Record<string, unknown> = {};
        for (const uid of remainingSet) {
          setMap[`argenterie.meta.users.${uid}`] = true;
        }
        if (Object.keys(setMap).length > 0 || deleteKeys.length > 0) {
          await mutateState(existingScene.tabletopStateAddr, setMap, deleteKeys);
        }
      }
    }

    return createdIds;
  }

  function buildCharacterManifestBody(name: string, hideStatus: boolean): string {
    const uid = currentUserId;
    const ownerMap: Record<string, number> = uid ? { [uid]: PERM_ALL } : {};
    return serializeManifestBody({
      meta: {
        scheme: SCHEME_CHARACTER,
        name,
        auth: { default: PERM_READ, users: { ...ownerMap } },
      },
      states: [
        {
          binding: BINDING_CHARACTER_PROFILE,
          ptr: 1,
          auth: { default: PERM_READ_WRITE, users: { ...ownerMap } },
        },
        {
          binding: BINDING_CHARACTER_STATUS,
          ptr: 2,
          auth: {
            default: hideStatus ? PERM_NONE : PERM_READ_WRITE,
            users: { ...ownerMap },
          },
        },
        {
          binding: BINDING_CHARACTER_SECRET,
          ptr: 3,
          auth: { default: PERM_NONE, users: { ...ownerMap } },
        },
      ],
    });
  }

  async function createCharacter(input: CreateCharacterInput): Promise<string> {
    const manifestBody = buildCharacterManifestBody(input.name, Boolean(input.hideStatus));
    const { manifest_id } = await api.newManifest(roomId, manifestBody);
    const charId = formatManifestId(manifest_id);

    const profileSet = toCanonicalProfileEntries({
      name: input.name,
      picture: input.picture,
      icon: input.icon,
      memo: input.memo,
      externalUrl: input.refUrl,
      chatPalette: input.chatPalette,
      faces: input.emotions,
    });
    await api.mutateState(roomId, formatAddress64(charId, 1), profileSet);

    const statusSet: Record<string, unknown> = {};
    if (input.initiative !== undefined && input.initiative !== null) {
      statusSet['argenterie.status.initiative'] = input.initiative;
    }
    for (const st of input.statuses ?? []) {
      statusSet[`argenterie.status.${st.label}.value`] = st.value;
      if (st.max !== undefined) statusSet[`argenterie.status.${st.label}.max`] = st.max;
    }
    for (const pr of input.parameters ?? []) {
      statusSet[`argenterie.parameter.${pr.label}`] = pr.value;
    }
    if (Object.keys(statusSet).length > 0) {
      await api.mutateState(roomId, formatAddress64(charId, 2), statusSet);
    }

    await api.mutateState(roomId, formatAddress64(charId, 3), { pepper: randomHex32() });

    if (activeScene?.tabletopStateAddr) {
      await api.mutateState(
        roomId,
        activeScene.tabletopStateAddr,
        buildPieceEntries(randomHex8(), charId),
      );
    }

    await reloadManifests();
    await loadAllReadableStates();
    return charId;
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
              name: manifest.name,
              parents: manifest.parents,
              extra: manifest.extraMeta,
              auth: manifest.metaAuth ?? { default: PERM_READ_WRITE, users: {} },
            },
          }),
      states: manifest.states.map(({ binding, ptr, auth }) => ({ binding, ptr, auth })),
      channels: manifest.channels.map(({ binding, ptr, auth }) => ({ binding, ptr, auth })),
    };
    const body = serializeManifestBody({ ...base, ...overrides });
    await api.setManifest(roomId, manifest.manifestId, body);
    await reloadManifests();
  }

  async function updateCharacter(
    ch: CharacterView,
    input: CreateCharacterInput,
  ): Promise<void> {
    const profileSet = toCanonicalProfileEntries({
      name: input.name,
      picture: input.picture,
      icon: input.icon,
      memo: input.memo ?? '',
      externalUrl: input.refUrl ?? '',
      chatPalette: input.chatPalette ?? [],
      faces: (input.emotions ?? []).map((e) => ({
        label: e.label,
        ...(e.icon ? { icon: e.icon } : {}),
      })),
    });
    const profileDeletes: string[] = [];
    if (!input.picture) profileDeletes.push('picture');
    if (!input.icon) profileDeletes.push('icon');
    await mutateState(ch.profileStateAddr, profileSet, profileDeletes);

    const statusSet: Record<string, unknown> = {};
    const statusDeletes: string[] = [];
    if (input.initiative !== undefined && input.initiative !== null) {
      statusSet['argenterie.status.initiative'] = input.initiative;
    } else {
      statusDeletes.push('argenterie.status.initiative');
    }

    const newStatusLabels = new Set((input.statuses ?? []).map((s) => s.label));
    for (const prevSt of ch.statuses) {
      if (!newStatusLabels.has(prevSt.label)) {
        statusDeletes.push(
          `argenterie.status.${prevSt.label}.value`,
          `argenterie.status.${prevSt.label}.max`,
        );
      }
    }
    for (const st of input.statuses ?? []) {
      statusSet[`argenterie.status.${st.label}.value`] = st.value;
      if (st.max !== undefined) {
        statusSet[`argenterie.status.${st.label}.max`] = st.max;
      } else {
        statusDeletes.push(`argenterie.status.${st.label}.max`);
      }
    }

    const newParamLabels = new Set((input.parameters ?? []).map((p) => p.label));
    for (const prevPr of ch.parameters) {
      if (!newParamLabels.has(prevPr.label)) {
        statusDeletes.push(`argenterie.parameter.${prevPr.label}`);
      }
    }
    for (const pr of input.parameters ?? []) {
      statusSet[`argenterie.parameter.${pr.label}`] = pr.value;
    }

    if (ch.canWriteStatus && (Object.keys(statusSet).length > 0 || statusDeletes.length > 0)) {
      await mutateState(ch.statusStateAddr, statusSet, statusDeletes);
    }

    const manifest = manifests.find((m) => m.manifestId === ch.manifestId);
    if (manifest) {
      const uid = currentUserId?.toLowerCase();
      const targetDefaultStatusAuth = input.hideStatus ? PERM_NONE : PERM_READ_WRITE;
      await persistManifestFrom(manifest, {
        meta: {
          scheme: manifest.scheme ?? SCHEME_CHARACTER,
          name: input.name,
          parents: manifest.parents,
          extra: manifest.extraMeta,
          auth: manifest.metaAuth ?? {
            default: PERM_READ,
            users: uid ? { [uid]: PERM_ALL } : {},
          },
        },
        states: manifest.states.map((s) => {
          if (s.binding !== BINDING_CHARACTER_STATUS) {
            return { binding: s.binding, ptr: s.ptr, auth: s.auth };
          }
          const nextUsers = { ...s.auth.users };
          if (uid && !(uid in nextUsers)) nextUsers[uid] = PERM_ALL;
          return {
            binding: s.binding,
            ptr: s.ptr,
            auth: { default: targetDefaultStatusAuth, users: nextUsers },
          };
        }),
      });
    }
  }

  async function importCcfoliaCharacter(
    ccfoliaJson: string | Record<string, unknown>,
  ): Promise<string> {
    const converted = await convertCcfoliaCharacter(ccfoliaJson);
    const manifestBody = buildCharacterManifestBody(converted.name, converted.hide_status);
    const { manifest_id } = await api.newManifest(roomId, manifestBody);
    const charId = formatManifestId(manifest_id);

    // Normalize orfevre's [argenterie.character]/[argenterie.profile]/[argenterie.chat-palette]
    // tables once at import time into canonical flat profile keys.
    const normalized = parseCcfoliaProfileToml(converted.profile_toml, converted.name);
    const profileSet = toCanonicalProfileEntries(normalized);
    const statusFlat = await flattenToml(converted.status_toml);
    await api.mutateState(roomId, formatAddress64(charId, 1), profileSet);
    await api.mutateState(roomId, formatAddress64(charId, 2), statusFlat);

    if (activeScene?.tabletopStateAddr) {
      await api.mutateState(
        roomId,
        activeScene.tabletopStateAddr,
        buildPieceEntries(randomHex8(), charId),
      );
    }

    await reloadManifests();
    await loadAllReadableStates();
    return charId;
  }

  async function updateCharacterStatus(
    characterManifestId: string,
    updates: UpdateCharacterStatusInput,
  ): Promise<void> {
    const charId = formatManifestId(characterManifestId);
    const ch = characters.find((c) => c.manifestId === charId);
    const statusAddr = ch?.statusStateAddr ?? formatAddress64(charId, 2);

    const setMap: Record<string, unknown> = {};
    const deleteKeys: string[] = [];

    if (updates.initiative !== undefined) {
      if (updates.initiative === null) {
        deleteKeys.push('argenterie.status.initiative');
      } else {
        setMap['argenterie.status.initiative'] = updates.initiative;
      }
    }
    const applyStatusEntry = (label: string, val: number, max?: number) => {
      setMap[`argenterie.status.${label}.value`] = val;
      if (max !== undefined) {
        setMap[`argenterie.status.${label}.max`] = max;
      }
    };
    if (updates.statuses) {
      if (Array.isArray(updates.statuses)) {
        for (const st of updates.statuses) {
          applyStatusEntry(st.label, st.value, st.max);
        }
      } else {
        for (const [label, st] of Object.entries(updates.statuses)) {
          const val = st.value ?? st.current;
          if (val !== undefined) {
            applyStatusEntry(label, val, st.max);
          }
        }
      }
    }
    if (updates.parameters) {
      for (const pr of updates.parameters) {
        setMap[`argenterie.parameter.${pr.label}`] = pr.value;
      }
    }

    await mutateState(statusAddr, setMap, deleteKeys);
  }

  async function deleteCharacter(characterManifestId: string): Promise<void> {
    const charId = formatManifestId(characterManifestId);
    const existing = manifests.find((m) => m.manifestId === charId);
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

    await api.setManifest(roomId, charId, tombstoneBody);

    for (const scene of scenes) {
      if (!scene.tabletopStateAddr) continue;
      const linkedPieces = scene.pieces.filter(
        (piece) => piece.linkedTo && formatManifestId(piece.linkedTo) === charId,
      );
      if (linkedPieces.length === 0) continue;

      const sceneManifest = manifests.find((m) => m.manifestId === scene.manifestId);
      const tabletopEntry = sceneManifest?.states.find(
        (s) => s.binding === BINDING_SCENE_TABLETOP,
      );
      const canWriteScene =
        canWriteRoom &&
        (!tabletopEntry ||
          (evalCAuth(tabletopEntry.auth, postmaskTable, currentUserId) & PERM_WRITE) !== 0);
      if (!canWriteScene) continue;

      const curEntries = stateCache[scene.tabletopStateAddr]?.entries ?? {};
      const deleteKeys = new Set<string>();
      for (const piece of linkedPieces) {
        const prefix = `pieces.${piece.id}`;
        for (const k of Object.keys(curEntries)) {
          if (k.startsWith(`${prefix}.`)) {
            deleteKeys.add(k);
          }
        }
        for (const dk of pieceDeleteKeys(piece.id)) {
          deleteKeys.add(dk);
        }
      }

      if (deleteKeys.size > 0) {
        try {
          await mutateState(scene.tabletopStateAddr, {}, [...deleteKeys]);
        } catch {
          // Best-effort cleanup if caller lacks write permission on that scene
        }
      }
    }

    await reloadManifests();
    await loadAllReadableStates();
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

  async function createTab(
    sceneManifestId: string | null,
    tabName: string,
    options: CreateTabOptions = {},
  ): Promise<string> {
    const isGlobal = sceneManifestId === null;
    const targetId = isGlobal ? ROOT_MANIFEST_ID : formatManifestId(sceneManifestId);
    const target = manifests.find((m) => m.manifestId === targetId);
    if (!target) throw new Error(`Manifest ${targetId} not found`);

    const nextPtr =
      target.channels.reduce((max, c) => (c.ptr > max ? c.ptr : max), 0) + 1;
    const uid = currentUserId;
    const bindingPrefix = isGlobal ? BINDING_LOBBY_LOG_PREFIX : BINDING_SCENE_LOG_PREFIX;
    await persistManifestFrom(target, {
      channels: [
        ...target.channels.map(({ binding, ptr, auth }) => ({ binding, ptr, auth })),
        {
          binding: `${bindingPrefix}${tabName}`,
          ptr: nextPtr,
          auth: {
            default: options.defaultAuth ?? PERM_READ_WRITE,
            users: uid ? { [uid]: PERM_ALL } : {},
          },
        },
      ],
    });
    return formatAddress64(targetId, nextPtr);
  }

  async function addPanel(
    sceneManifestId: string,
    panel: Omit<FieldPanelItem, 'id'> & { id?: string },
  ): Promise<string> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);
    const id = panel.id ?? `panel_${Date.now().toString(36)}`;
    await mutateState(scene.tabletopStateAddr, buildPanelEntries(id, panel));
    return id;
  }

  async function renameScene(sceneManifestId: string, nextName: string): Promise<void> {
    const id = formatManifestId(sceneManifestId);
    const scene = scenes.find((s) => s.manifestId === id);
    if (!scene || !scene.tabletopStateAddr) return;
    const trimmed = nextName.trim();
    const manifest = manifests.find((m) => m.manifestId === id);
    const canSyncManifest = id !== ROOT_MANIFEST_ID && Boolean(manifest) && canOwnManifest(id);

    if (trimmed) {
      await mutateState(scene.tabletopStateAddr, { name: trimmed }, []);
    } else if (manifest?.name && !canSyncManifest) {
      // Explicitly shadow manifest [meta].name with empty string when caller cannot edit manifest
      await mutateState(scene.tabletopStateAddr, { name: '' }, []);
    } else {
      await mutateState(scene.tabletopStateAddr, {}, ['name']);
    }

    if (canSyncManifest && manifest) {
      const nextMetaName = trimmed || undefined;
      if (manifest.name !== nextMetaName) {
        await persistManifestFrom(manifest, {
          meta: {
            scheme: manifest.scheme ?? SCHEME_SCENE,
            name: nextMetaName,
            parents: manifest.parents,
            extra: manifest.extraMeta,
            auth: manifest.metaAuth ?? { default: PERM_READ_WRITE, users: {} },
          },
        });
      }
    }
  }

  function updatePanelOrPiece(
    sceneManifestId: string,
    kind: 'panel' | 'piece',
    itemId: string,
    patch: Partial<FieldPanelItem & FieldPieceItem>,
    immediate = false,
  ): void {
    const sceneId = formatManifestId(sceneManifestId);
    const scene = scenes.find((s) => s.manifestId === sceneId);
    if (!scene || !scene.tabletopStateAddr) return;

    const prefix = kind === 'panel' ? `panels.${itemId}` : `pieces.${itemId}`;
    const setMap: Record<string, unknown> = {};
    if (patch.mimetype !== undefined) setMap[`${prefix}.mimetype`] = patch.mimetype;
    if (patch.tin !== undefined) setMap[`${prefix}.tin`] = patch.tin;
    if (patch.linkedTo !== undefined) setMap[`${prefix}.linkedTo`] = patch.linkedTo;
    if (patch.locked !== undefined) setMap[`${prefix}.locked`] = patch.locked;
    if (patch.size) {
      setMap[`${prefix}.size.x`] = patch.size.x;
      setMap[`${prefix}.size.y`] = patch.size.y;
    }
    if (patch.pos) {
      setMap[`${prefix}.pos.x`] = patch.pos.x;
      setMap[`${prefix}.pos.y`] = patch.pos.y;
      setMap[`${prefix}.pos.z`] = patch.pos.z;
    }

    const curState = stateCache[scene.tabletopStateAddr];
    if (curState) {
      const nextEntries = { ...curState.entries };
      for (const [k, v] of Object.entries(setMap)) {
        nextEntries[k] = typeof v === 'string' ? v : JSON.stringify(v);
      }
      stateCache = {
        ...stateCache,
        [scene.tabletopStateAddr]: {
          ...curState,
          entries: nextEntries,
        },
      };
    }

    const throttleKey = `${scene.tabletopStateAddr}:${prefix}`;
    let throttled = panelThrottleMap.get(throttleKey);
    if (!throttled) {
      throttled = createThrottle((sMap: Record<string, unknown>, dKeys: string[]) => {
        void mutateState(scene.tabletopStateAddr, sMap, dKeys);
      }, PANEL_MUTATE_THROTTLE_MS);
      panelThrottleMap.set(throttleKey, throttled);
    }

    throttled(setMap, []);
    if (immediate) {
      throttled.flush();
    }
  }

  async function deletePanelOrPiece(
    sceneManifestId: string,
    kind: 'panel' | 'piece',
    itemId: string,
  ): Promise<void> {
    const sceneId = formatManifestId(sceneManifestId);
    const scene = scenes.find((s) => s.manifestId === sceneId);
    if (!scene || !scene.tabletopStateAddr) return;

    const prefix = kind === 'panel' ? `panels.${itemId}` : `pieces.${itemId}`;
    const throttleKey = `${scene.tabletopStateAddr}:${prefix}`;
    panelThrottleMap.get(throttleKey)?.cancel();
    panelThrottleMap.delete(throttleKey);

    const curEntries = stateCache[scene.tabletopStateAddr]?.entries ?? {};
    const baseKeys = kind === 'panel' ? panelDeleteKeys(itemId) : pieceDeleteKeys(itemId);
    const extraKeys = Object.keys(curEntries).filter((k) => k.startsWith(`${prefix}.`));
    const deleteKeys = [...new Set([...baseKeys, ...extraKeys])];
    await mutateState(scene.tabletopStateAddr, {}, deleteKeys);
  }

  async function placeCharacterPiece(
    sceneManifestId: string,
    characterManifestId: string,
    pos: Partial<Vec3> = {},
    size: Partial<Vec2> = {},
  ): Promise<string> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);
    const pieceId = randomHex8();
    await mutateState(
      scene.tabletopStateAddr,
      buildPieceEntries(pieceId, characterManifestId, {
        locked: false,
        size: { x: size.x ?? 128, y: size.y ?? 128 },
        pos: { x: pos.x ?? 120, y: pos.y ?? 120, z: pos.z ?? 1 },
      }),
    );
    return pieceId;
  }

  async function setBgi(sceneManifestId: string, bgi: BackgroundImage | null): Promise<void> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);

    if (bgi === null) {
      await mutateState(scene.tabletopStateAddr, {}, [
        'bgi.mimetype',
        'bgi.tin',
        'bgi.size.x',
        'bgi.size.y',
      ]);
      if (scene.manifestId === activeScene?.manifestId) {
        applyBgiMaterialYouIfNeeded(undefined);
      }
      if (isRoomOwner && currentUser && typeof api.updateRoomMeta === 'function') {
        void api
          .updateRoomMeta(roomId, serializeRoomMeta({ name: roomName }))
          .catch(() => {});
      }
      return;
    }

    await mutateState(scene.tabletopStateAddr, {
      'bgi.mimetype': bgi.mimetype,
      'bgi.tin': bgi.tin,
      'bgi.size.x': bgi.size.x,
      'bgi.size.y': bgi.size.y,
    });
    if (scene.manifestId === activeScene?.manifestId) {
      applyBgiMaterialYouIfNeeded(bgi);
    }
    if (isRoomOwner && currentUser && typeof api.updateRoomMeta === 'function') {
      void api
        .updateRoomMeta(roomId, serializeRoomMeta({ name: roomName, thumbnail: bgi.tin }))
        .catch(() => {});
    }
  }

  async function setBgm(sceneManifestId: string, bgms: BgmTrack[]): Promise<void> {
    const scene = scenes.find((s) => s.manifestId === formatManifestId(sceneManifestId));
    if (!scene) throw new Error(`Scene ${sceneManifestId} not found`);

    const existingEntries = stateCache[scene.tabletopStateAddr]?.entries ?? {};
    const deleteKeys = Object.keys(existingEntries).filter((k) => k.startsWith('bgms.'));
    const setMap: Record<string, unknown> = {};
    for (const track of bgms) {
      setMap[`bgms.${track.id}.mimetype`] = track.mimetype;
      setMap[`bgms.${track.id}.tin`] = track.tin;
      if (track.name) setMap[`bgms.${track.id}.name`] = track.name;
    }
    const filteredDeletes = deleteKeys.filter((k) => !(k in setMap));
    await mutateState(scene.tabletopStateAddr, setMap, filteredDeletes);
  }

  function flushTabletopThrottles(tabletopAddr: string): void {
    const prefix = `${tabletopAddr}:`;
    for (const [key, throttled] of panelThrottleMap.entries()) {
      if (key.startsWith(prefix)) {
        throttled.flush();
      }
    }
  }

  function cancelTabletopThrottles(tabletopAddr: string): void {
    const prefix = `${tabletopAddr}:`;
    for (const [key, throttled] of [...panelThrottleMap.entries()]) {
      if (key.startsWith(prefix)) {
        throttled.cancel();
        panelThrottleMap.delete(key);
      }
    }
  }

  async function saveTabletopTemplate(
    name?: string,
    sourceSceneManifestId?: string,
  ): Promise<string> {
    const sourceScene = sourceSceneManifestId
      ? scenes.find((s) => s.manifestId === formatManifestId(sourceSceneManifestId))
      : activeScene;
    if (!sourceScene || !sourceScene.tabletopStateAddr) {
      throw new Error('Active scene tabletop is not available');
    }
    flushTabletopThrottles(sourceScene.tabletopStateAddr);

    const trimmedInput = name?.trim() ?? '';
    const resolvedName = trimmedInput || '新しいテンプレート';
    const creatorUid = currentUserId ? currentUserId.toLowerCase() : null;
    const ownerUsers: Record<string, number> = creatorUid ? { [creatorUid]: PERM_ALL } : {};

    const manifestBody = serializeManifestBody({
      meta: {
        scheme: SCHEME_TEMPLATE,
        name: resolvedName,
        auth: { default: PERM_READ_WRITE, users: { ...ownerUsers } },
      },
      states: [
        {
          binding: BINDING_SCENE_TABLETOP,
          ptr: 1,
          auth: { default: PERM_READ_WRITE, users: { ...ownerUsers } },
        },
      ],
    });

    const { manifest_id } = await api.newManifest(roomId, manifestBody);
    const newId = formatManifestId(manifest_id);
    const tplTabletopAddr = formatAddress64(newId, 1);

    const srcEntries = stateCache[sourceScene.tabletopStateAddr]?.entries ?? {};
    const initialSet = extractTabletopDataEntries(srcEntries);
    if (Object.keys(initialSet).length > 0) {
      await api.mutateState(roomId, tplTabletopAddr, initialSet);
    }
    await reloadManifests();
    return newId;
  }

  async function overwriteTabletopTemplate(
    templateManifestId: string,
    sourceSceneManifestId?: string,
  ): Promise<void> {
    const tplId = formatManifestId(templateManifestId);
    const tpl = templates.find((t) => t.manifestId === tplId);
    if (!tpl || !tpl.tabletopStateAddr) {
      throw new Error(`Template ${templateManifestId} not found`);
    }
    const sourceScene = sourceSceneManifestId
      ? scenes.find((s) => s.manifestId === formatManifestId(sourceSceneManifestId))
      : activeScene;
    if (!sourceScene || !sourceScene.tabletopStateAddr) {
      throw new Error('Active scene tabletop is not available');
    }
    flushTabletopThrottles(sourceScene.tabletopStateAddr);

    const tplEntries = stateCache[tpl.tabletopStateAddr]?.entries ?? {};
    const srcEntries = stateCache[sourceScene.tabletopStateAddr]?.entries ?? {};
    const { set, deleteKeys } = buildTabletopReplaceDiff(tplEntries, srcEntries);
    if (Object.keys(set).length > 0 || deleteKeys.length > 0) {
      await mutateState(tpl.tabletopStateAddr, set, deleteKeys);
    }
  }

  async function applyTabletopTemplate(
    templateManifestId: string,
    targetSceneManifestId?: string,
  ): Promise<void> {
    const tplId = formatManifestId(templateManifestId);
    const tpl = templates.find((t) => t.manifestId === tplId);
    if (!tpl || !tpl.tabletopStateAddr) {
      throw new Error(`Template ${templateManifestId} not found`);
    }
    const targetScene = targetSceneManifestId
      ? scenes.find((s) => s.manifestId === formatManifestId(targetSceneManifestId))
      : activeScene;
    if (!targetScene || !targetScene.tabletopStateAddr) {
      throw new Error('Active scene tabletop is not available');
    }

    cancelTabletopThrottles(targetScene.tabletopStateAddr);
    const targetEntries = stateCache[targetScene.tabletopStateAddr]?.entries ?? {};
    const tplEntries = stateCache[tpl.tabletopStateAddr]?.entries ?? {};
    const { set, deleteKeys } = buildTabletopReplaceDiff(targetEntries, tplEntries);
    if (Object.keys(set).length > 0 || deleteKeys.length > 0) {
      await mutateState(targetScene.tabletopStateAddr, set, deleteKeys);
    }

    if (targetScene.manifestId === activeScene?.manifestId) {
      applyBgiMaterialYouIfNeeded(tpl.bgi);
      if (isRoomOwner && currentUser && typeof api.updateRoomMeta === 'function') {
        void api
          .updateRoomMeta(
            roomId,
            serializeRoomMeta({
              name: roomName,
              ...(tpl.bgi ? { thumbnail: tpl.bgi.tin } : {}),
            }),
          )
          .catch(() => {});
      }
    }
  }

  async function deleteTabletopTemplate(templateManifestId: string): Promise<void> {
    const tplId = formatManifestId(templateManifestId);
    const existing = manifests.find((m) => m.manifestId === tplId);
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

    await api.setManifest(roomId, tplId, tombstoneBody);
    await reloadManifests();
  }

  async function renameTabletopTemplate(
    templateManifestId: string,
    nextName: string,
  ): Promise<void> {
    const tplId = formatManifestId(templateManifestId);
    const trimmed = nextName.trim();
    if (!trimmed) return;
    const manifest = manifests.find((m) => m.manifestId === tplId && m.scheme === SCHEME_TEMPLATE);
    if (!manifest) {
      throw new Error(`Template ${templateManifestId} not found`);
    }
    if (manifest.name?.trim() === trimmed) return;
    await persistManifestFrom(manifest, {
      meta: {
        scheme: SCHEME_TEMPLATE,
        name: trimmed,
        parents: manifest.parents,
        extra: manifest.extraMeta,
        auth: manifest.metaAuth ?? { default: PERM_READ_WRITE, users: {} },
      },
    });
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
    await mutateState(
      lobbyRoomDataAddr,
      { extensions: JSON.stringify(normalized) },
      ['jargon.presets', 'jargon.custom_tins'],
    );
  }

  async function setRoomJargon(
    presets: OfficialJargonId[],
    customTins: string[] = [],
  ): Promise<void> {
    await setRoomJargonExtensions([...presets, ...customTins]);
  }

  async function exportLog(
    options: ExportLogOptions = {},
  ): Promise<{ filename: string; mimeType: string; content: string }> {
    return exportRoomOrSceneLog(
      {
        roomId,
        roomName,
        api,
        scenes,
        activeScene,
        globalTabs,
        characters,
        catchupChannel,
      },
      options,
    );
  }

  return {
    get roomId() {
      return roomId;
    },
    get loading() {
      return loading;
    },
    get sceneLoading() {
      return sceneLoading;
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
    get manifests() {
      return manifests;
    },
    get rootManifest() {
      return rootManifest;
    },
    get roomData() {
      return roomData;
    },
    get roomName() {
      return roomName;
    },
    get activeJargonExtensions() {
      return activeJargonExtensions;
    },
    get activeJargonPresets() {
      return activeJargonPresets;
    },
    get activeJargonCustomTins() {
      return activeJargonCustomTins;
    },
    get scenes() {
      return scenes;
    },
    get lobbyScene() {
      return lobbyScene;
    },
    get activeSceneId() {
      return activeSceneId;
    },
    get activeScene() {
      return activeScene;
    },
    get templates() {
      return templates;
    },
    get characters() {
      return characters;
    },
    get globalTabs() {
      return globalTabs;
    },
    get activeTabAddr() {
      return activeTabAddr;
    },
    get activeTabMessages() {
      return activeTabMessages;
    },
    get messagesByChannel() {
      return messagesByChannel;
    },
    get userProfiles() {
      return userProfiles;
    },
    get roomMemberUserIds() {
      return roomMemberUserIds;
    },
    get roomMembers() {
      return roomMembers;
    },
    get roomMembersLoaded() {
      return roomMembersLoaded;
    },
    get activeRoomMemberUserIds() {
      return activeRoomMemberUserIds;
    },
    get activeBgms() {
      return activeBgms;
    },
    get activeBgi() {
      return activeBgi;
    },
    get isAuthenticated() {
      return isAuthenticated;
    },
    get canUseAssets() {
      return canUseAssets;
    },
    get canReadRoom() {
      return canReadRoom;
    },
    get canWriteRoom() {
      return canWriteRoom;
    },
    get canWriteTabletop() {
      return canWriteTabletop;
    },
    get canCreateLocalTab() {
      return canCreateLocalTab;
    },
    get canCreateGlobalTab() {
      return canCreateGlobalTab;
    },
    get canSplitScene() {
      return canSplitScene;
    },
    get isRoomOwner() {
      return isRoomOwner;
    },
    get effectiveRole() {
      return effectiveRole;
    },
    canOwnManifest,
    canWriteState,
    canEditCharacter,
    canDeleteCharacter,
    initialize,
    dispose,
    resyncAfterResume,
    setActiveScene,
    setActiveTab,
    catchupChannel,
    refreshRoomMembers,
    refreshState,
    sendMessage,
    editMessage,
    deleteMessage,
    mutateState,
    createScene,
    renameScene,
    splitScenes,
    createCharacter,
    updateCharacter,
    importCcfoliaCharacter,
    updateCharacterStatus,
    deleteCharacter,
    updateRoomAuth,
    setUserRole,
    createTab,
    addPanel,
    updatePanelOrPiece,
    deletePanelOrPiece,
    placeCharacterPiece,
    setBgi,
    setBgm,
    saveTabletopTemplate,
    overwriteTabletopTemplate,
    applyTabletopTemplate,
    renameTabletopTemplate,
    deleteTabletopTemplate,
    setRoomJargonExtensions,
    setRoomJargon,
    exportLog,
  };
}

export type RoomStore = ReturnType<typeof createRoomStore>;
