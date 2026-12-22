import { stringify as stringifyToml } from 'smol-toml';
import {
  declareJargon,
  executeJargon,
  loadJargonPipeline,
  type JargonScript,
} from '../jargon';
import {
  buildWorldFromLocks,
  resolveChannelTimeline,
  resolveCharacterStatusSnapshotKeys,
  type ChannelCacheEntry,
  type JargonTimelineContext,
} from '../jargonTimeline';
import {
  BINDING_LOBBY_LOG_PREFIX,
  BINDING_LOG_EPHEMERAL_PREFIX,
  BINDING_SCENE_LOG_PREFIX,
  PERM_ALL,
  PERM_NONE,
  PERM_OWNERSHIP,
  PERM_READ,
  PERM_READ_WRITE,
  PERM_WRITE,
  ROOT_MANIFEST_ID,
  evalCAuth,
  formatAddress64,
  formatManifestId,
  parseAddress64,
  parseHead96,
} from '../roomAuth';
import { exportRoomOrSceneLog, type ExportLogOptions } from '../roomExport';
import type {
  AuthMap,
  BanquetteNotifyEvent,
  CatchupMessageItem,
  ChannelAppendResult,
  CharacterView,
  ChatMessage,
  LogTabRef,
  ManifestResourceEntry,
  SceneView,
} from '../types';
import type { RoomSessionStore } from './roomSession.svelte';
import type { CreateTabOptions, SendMessageOptions, UpdateTabSettingsInput } from './types';

export interface ChannelsStoreDeps {
  session: RoomSessionStore;
  getScenes: () => SceneView[];
  getActiveScene: () => SceneView | undefined;
  getSceneSwitching: () => boolean;
  getCharacters: () => CharacterView[];
  ensureSceneTabletopsLoaded: () => Promise<void>;
  ensureAllCharactersLoaded: () => Promise<void>;
  ensureCharacterLoaded: (charId: string, includeSecret?: boolean) => Promise<void>;
  onMessageAuthorObserved?: (channelAddr: string, userId: string) => void;
}

/**
 * Channels & logs sub-store: log tabs, incremental message timeline cache,
 * Jargon declare/execute/delta writeback, send/edit/delete, and HTML/TOML export.
 */
export function createChannelsStore(deps: ChannelsStoreDeps) {
  const { session } = deps;

  let channelCache = $state<Record<string, ChannelCacheEntry>>({});
  let loadingChannelAddrs = $state<Record<string, number>>({});
  let activeTabAddr = $state<string>('');
  const snapshotCache = new Map<string, Record<string, string>>();

  function buildTabRef(
    manifestId: string,
    ch: ManifestResourceEntry,
    isGlobal: boolean,
  ): LogTabRef {
    const cBits = evalCAuth(ch.auth, session.postmaskTable, session.currentUserId);
    const prefix = isGlobal ? BINDING_LOBBY_LOG_PREFIX : BINDING_SCENE_LOG_PREFIX;
    const rawName = ch.binding.startsWith(prefix) ? ch.binding.slice(prefix.length) : ch.binding;
    return {
      name: rawName || (isGlobal ? '雑談' : 'シーン'),
      addrHex: ch.addrHex,
      binding: ch.binding,
      isGlobal,
      manifestId,
      channelPtr: ch.ptr,
      canRead: session.canReadRoom && (cBits & PERM_READ) !== 0,
      canWrite: session.canWriteRoom && (cBits & PERM_WRITE) !== 0,
      isOwner: (cBits & PERM_OWNERSHIP) !== 0,
    };
  }

  const globalTabs = $derived.by<LogTabRef[]>(() => {
    const root = session.rootManifest;
    if (!root) return [];
    return root.channels
      .filter((ch) => ch.binding.startsWith(BINDING_LOBBY_LOG_PREFIX))
      .map((ch) => buildTabRef(root.manifestId, ch, true));
  });

  const activeTabMessages = $derived(
    activeTabAddr ? (channelCache[activeTabAddr]?.messages ?? []) : [],
  );

  const sceneLoading = $derived(
    session.loading ||
      deps.getSceneSwitching() ||
      (Boolean(activeTabAddr) &&
        (loadingChannelAddrs[activeTabAddr] ?? 0) > 0 &&
        !(activeTabAddr in channelCache)),
  );

  async function resolveActiveJargonScripts(): Promise<JargonScript[]> {
    return loadJargonPipeline(session.activeJargonExtensions, session.api);
  }

  function createTimelineContext(): JargonTimelineContext {
    return {
      roomId: session.roomId,
      api: session.api,
      manifests: session.manifests,
      postmaskTable: session.postmaskTable,
      isRoomOwner: session.isRoomOwner,
      characters: deps.getCharacters(),
      scenes: deps.getScenes(),
      activeScene: deps.getActiveScene(),
      snapshotCache,
      activeJargonExtensions: session.activeJargonExtensions,
    };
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
      const items = await session.api.catchupChannel(session.roomId, addr, existing.localHeadSeq);
      if (items.length === 0 && addr in channelCache) {
        return existing.messages;
      }

      const nextRaw = new Map(existing.rawItems);
      let maxSeq = existing.localHeadSeq;
      for (const item of items) {
        nextRaw.set(item.seq, item);
        if (item.seq > maxSeq) maxSeq = item.seq;
        if (item.account_id) {
          deps.onMessageAuthorObserved?.(addr, item.account_id);
        }
      }

      const updatedEntry: ChannelCacheEntry = {
        localHeadSeq: maxSeq,
        rawItems: nextRaw,
        messages: existing.messages,
        overwrapped: existing.overwrapped,
        lastOverwrapSeq: existing.lastOverwrapSeq,
        evalCache: existing.evalCache,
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

  async function setActiveTab(channelAddrHex: string): Promise<void> {
    const addr = channelAddrHex.toLowerCase();
    activeTabAddr = addr;
    await catchupChannel(addr);
  }

  function handleChannelHeadEvent(
    evt: Extract<BanquetteNotifyEvent, { type: 'channel_head' }>,
  ): void {
    const { channelAddr, seq } = parseHead96(evt.head);
    const addr = (evt.channel || channelAddr).toLowerCase();
    const curSeq = channelCache[addr]?.localHeadSeq ?? 0;
    if (seq > curSeq || addr === activeTabAddr) {
      void catchupChannel(addr);
    }
  }

  async function syncActiveTabOnManifestReload(): Promise<void> {
    const candidateTabs = [
      ...(deps.getActiveScene()?.localTabs ?? []),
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
  }

  async function resyncOtherChannels(): Promise<void> {
    const otherChannels = Object.keys(channelCache).filter((addr) => addr !== activeTabAddr);
    if (otherChannels.length > 0) {
      await Promise.allSettled(otherChannels.map((addr) => catchupChannel(addr)));
    }
  }

  async function sendMessage(
    channelAddrHex: string,
    content: string,
    options: SendMessageOptions = {},
  ): Promise<ChannelAppendResult> {
    const addr = channelAddrHex.toLowerCase();
    const { manifestId } = parseAddress64(addr);
    const msgScene =
      deps.getScenes().find((s) => s.manifestId === manifestId) ?? deps.getActiveScene();

    if (options.characterId) {
      await deps.ensureCharacterLoaded(options.characterId, false);
    }
    const speakerChar = options.characterId
      ? deps.getCharacters().find((c) => c.manifestId === formatManifestId(options.characterId!))
      : undefined;

    const lockedExtensions = [...session.activeJargonExtensions];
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
          await session.ensureStatesLoaded([speakerChar.statusStateAddr], false);
          const allStatusKeys = Object.keys(session.getStateEntries(speakerChar.statusStateAddr));
          const takeKeys = resolveCharacterStatusSnapshotKeys(
            statusKeys,
            speakerChar.manifestId,
            allStatusKeys,
          );
          if (takeKeys.length > 0) {
            const snap = await session.api.takeSnapshot(
              session.roomId,
              speakerChar.statusStateAddr,
              takeKeys,
            );
            snapMap[speakerChar.statusStateAddr] = snap.snap;
          }
        }
        if (secretKeys.length > 0) {
          try {
            await session.ensureStatesLoaded([speakerChar.secretStateAddr], false);
            const secretEntries = session.getStateEntries(speakerChar.secretStateAddr);
            const secretSnapKeys = Object.keys(
              Object.keys(secretEntries).length > 0 ? secretEntries : { pepper: '' },
            );
            const snap = await session.api.takeSnapshot(
              session.roomId,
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
        const ttKeys = Object.keys(session.getStateEntries(msgScene.tabletopStateAddr));
        if (ttKeys.length > 0) {
          const snap = await session.api.takeSnapshot(
            session.roomId,
            msgScene.tabletopStateAddr,
            ttKeys,
          );
          snapMap[msgScene.tabletopStateAddr] = snap.snap;
        }
      }
    }

    const lockedSpeaker =
      options.speaker?.trim() ||
      speakerChar?.name?.trim() ||
      session.currentUser?.dispname?.trim() ||
      session.currentUser?.username?.trim() ||
      'Anonymous';

    let lockedIcon = '';
    let lockedPicture = '';
    if (speakerChar) {
      const matchedEmo = options.emotion
        ? speakerChar.emotions.find((e) => e.label === options.emotion)
        : undefined;
      if (matchedEmo?.icon?.trim()) {
        lockedIcon = matchedEmo.icon.trim();
        lockedPicture = matchedEmo.icon.trim();
      } else {
        if (speakerChar.icon?.trim()) {
          lockedIcon = speakerChar.icon.trim();
        } else if (speakerChar.picture?.trim()) {
          lockedIcon = speakerChar.picture.trim();
        }
        if (speakerChar.picture?.trim()) {
          lockedPicture = speakerChar.picture.trim();
        } else if (speakerChar.icon?.trim()) {
          lockedPicture = speakerChar.icon.trim();
        }
      }
    } else if (session.currentUser?.icon?.trim()) {
      lockedIcon = session.currentUser.icon.trim();
    }

    const lockTable: Record<string, unknown> = {
      extensions: lockedExtensions,
    };
    if (Object.keys(snapMap).length > 0) {
      lockTable.snap = snapMap;
    }

    const msgTable: Record<string, unknown> = {
      content,
      speaker: lockedSpeaker,
      ...(speakerChar ? { character_id: speakerChar.manifestId } : {}),
      icon: lockedIcon,
      picture: lockedPicture,
      ...(options.emotion ? { emotion: options.emotion } : {}),
      ...(options.replyTo ? { reply_to: options.replyTo } : {}),
      ...(options.attachments && options.attachments.length > 0
        ? { attachments: options.attachments }
        : {}),
      ...(options.staging ? { staging: options.staging } : {}),
      lock: lockTable,
    };

    const payloadToml = stringifyToml({ message: msgTable });
    const appendRes = await session.api.appendChannel(session.roomId, addr, payloadToml);

    if (scripts.length > 0 && speakerChar && speakerChar.canWriteStatus && content.length > 0) {
      try {
        const locksForRun: Record<string, Record<string, string>> = {};
        for (const [stAddr, snapNum] of Object.entries(snapMap)) {
          const cachedEntries = session.getStateEntries(stAddr);
          if (Object.keys(cachedEntries).length > 0) {
            locksForRun[stAddr] = cachedEntries;
          } else {
            const fetched = await session.api.getSnapshots(session.roomId, stAddr, [snapNum]);
            if (fetched[0]) locksForRun[stAddr] = fetched[0].entries;
          }
        }
        const { world, deniedKeys, deniedPrefixes } = buildWorldFromLocks(
          locksForRun,
          speakerChar,
        );
        const statusPrefix = `${speakerChar.manifestId}.status.`;
        const execOut = await executeJargon(scripts, {
          input: content,
          entropy: appendRes.entropy,
          speaker_state_prefix: speakerChar.manifestId,
          scene_state_prefix: msgScene?.manifestId,
          world,
          denied_keys: deniedKeys,
          denied_prefixes: deniedPrefixes,
          writable_prefixes: [statusPrefix],
        });

        const statusMutateSet: Record<string, unknown> = {};
        for (const [k, v] of Object.entries(execOut.deltas)) {
          if (k.startsWith(statusPrefix)) {
            const rest = k.slice(statusPrefix.length);
            statusMutateSet[`argenterie.status.${rest}`] = v;
          }
        }
        if (Object.keys(statusMutateSet).length > 0) {
          await session.mutateState(speakerChar.statusStateAddr, statusMutateSet);
        }
      } catch (err) {
        console.warn('[Alhalte] Jargon delta writeback failed:', err);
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
    const res = await session.api.appendChannel(session.roomId, addr, payload);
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
    const res = await session.api.appendChannel(session.roomId, addr, payload);
    await catchupChannel(addr);
    return res;
  }

  function normalizeContentAuth(src: AuthMap): AuthMap {
    const users: Record<string, number> = {};
    for (const [rawUid, bits] of Object.entries(src.users)) {
      const norm = rawUid.trim().toLowerCase();
      if (norm) users[norm] = bits & PERM_ALL;
    }
    return { default: src.default & PERM_ALL, users };
  }

  function hasCustomTabRestrictions(auth: AuthMap): boolean {
    if (auth.default === PERM_NONE) return true;
    return Object.values(auth.users).some((bits) => (bits & PERM_READ) === 0);
  }

  async function createTab(
    sceneManifestId: string | null,
    tabName: string,
    options: CreateTabOptions = {},
  ): Promise<string> {
    const trimmedName = tabName.trim();
    if (!trimmedName) throw new Error('タブ名を入力してください');

    const isGlobal = sceneManifestId === null;
    const targetId = isGlobal ? ROOT_MANIFEST_ID : formatManifestId(sceneManifestId);
    const target = session.manifests.find((m) => m.manifestId === targetId);
    if (!target) throw new Error(`Manifest ${targetId} not found`);

    const nextPtr =
      target.channels.reduce((max, c) => (c.ptr > max ? c.ptr : max), 0) + 1;
    const uid = session.currentUserId?.toLowerCase();
    const bindingPrefix = isGlobal ? BINDING_LOBBY_LOG_PREFIX : BINDING_SCENE_LOG_PREFIX;

    let tabAuth: AuthMap;
    if (options.auth) {
      tabAuth = normalizeContentAuth(options.auth);
    } else {
      const tabUsers: Record<string, number> = uid ? { [uid]: PERM_ALL } : {};
      if (options.secret) {
        for (const rawUid of options.allowedUsers ?? []) {
          const norm = rawUid.trim().toLowerCase();
          if (norm && norm !== uid) tabUsers[norm] = PERM_READ_WRITE;
        }
      }
      tabAuth = {
        default: options.secret ? PERM_NONE : (options.defaultAuth ?? PERM_READ_WRITE),
        users: tabUsers,
      };
    }

    const nextEphemerals = target.ephemerals.map(({ binding, ptr, auth }) => ({
      binding,
      ptr,
      auth,
    }));
    if (options.secret || hasCustomTabRestrictions(tabAuth)) {
      const nextEphPtr =
        nextEphemerals.reduce((max, e) => (e.ptr > max ? e.ptr : max), 0) + 1;
      nextEphemerals.push({
        binding: `${BINDING_LOG_EPHEMERAL_PREFIX}${nextPtr}`,
        ptr: nextEphPtr,
        auth: { default: tabAuth.default, users: { ...tabAuth.users } },
      });
    }
    await session.persistManifestFrom(target, {
      channels: [
        ...target.channels.map(({ binding, ptr, auth }) => ({ binding, ptr, auth })),
        {
          binding: `${bindingPrefix}${trimmedName}`,
          ptr: nextPtr,
          auth: tabAuth,
        },
      ],
      ephemerals: nextEphemerals,
    });
    return formatAddress64(targetId, nextPtr);
  }

  async function updateTabSettings(
    tabAddrHex: string,
    updates: UpdateTabSettingsInput,
  ): Promise<void> {
    const { manifestId, localId } = parseAddress64(tabAddrHex);
    const target = session.manifests.find((m) => m.manifestId === manifestId);
    if (!target) throw new Error(`Manifest ${manifestId} not found`);

    const existing = target.channels.find((c) => c.ptr === localId);
    if (!existing) throw new Error(`Channel ${tabAddrHex} not found`);

    const isGlobal = existing.binding.startsWith(BINDING_LOBBY_LOG_PREFIX);
    const prefix = isGlobal ? BINDING_LOBBY_LOG_PREFIX : BINDING_SCENE_LOG_PREFIX;
    const nextName =
      updates.name !== undefined ? updates.name.trim() : existing.binding.slice(prefix.length);
    if (!nextName) throw new Error('タブ名を入力してください');

    const nextBinding = `${prefix}${nextName}`;
    const nextAuth = updates.auth ? normalizeContentAuth(updates.auth) : existing.auth;

    const nextChannels = target.channels.map((c) =>
      c.ptr === localId
        ? { binding: nextBinding, ptr: c.ptr, auth: nextAuth }
        : { binding: c.binding, ptr: c.ptr, auth: c.auth },
    );

    const ephBinding = `${BINDING_LOG_EPHEMERAL_PREFIX}${localId}`;
    let foundEph = false;
    const nextEphemerals = target.ephemerals.map((e) => {
      if (e.binding === ephBinding) {
        foundEph = true;
        return {
          binding: e.binding,
          ptr: e.ptr,
          auth: { default: nextAuth.default, users: { ...nextAuth.users } },
        };
      }
      return { binding: e.binding, ptr: e.ptr, auth: e.auth };
    });
    if (!foundEph && hasCustomTabRestrictions(nextAuth)) {
      const nextEphPtr =
        nextEphemerals.reduce((max, e) => (e.ptr > max ? e.ptr : max), 0) + 1;
      nextEphemerals.push({
        binding: ephBinding,
        ptr: nextEphPtr,
        auth: { default: nextAuth.default, users: { ...nextAuth.users } },
      });
    }

    await session.persistManifestFrom(target, {
      channels: nextChannels,
      ephemerals: nextEphemerals,
    });
  }

  async function exportLog(
    options: ExportLogOptions = {},
  ): Promise<{ filename: string; mimeType: string; content: string }> {
    await deps.ensureSceneTabletopsLoaded();
    return exportRoomOrSceneLog(
      {
        roomId: session.roomId,
        roomName: session.roomName,
        api: session.api,
        scenes: deps.getScenes(),
        activeScene: deps.getActiveScene(),
        globalTabs,
        catchupChannel,
      },
      options,
    );
  }

  return {
    get activeTabAddr() {
      return activeTabAddr;
    },
    set activeTabAddr(addr: string) {
      activeTabAddr = addr;
    },
    get globalTabs() {
      return globalTabs;
    },
    get activeTabMessages() {
      return activeTabMessages;
    },
    get sceneLoading() {
      return sceneLoading;
    },
    buildTabRef,
    catchupChannel,
    setActiveTab,
    handleChannelHeadEvent,
    syncActiveTabOnManifestReload,
    resyncOtherChannels,
    sendMessage,
    editMessage,
    deleteMessage,
    createTab,
    updateTabSettings,
    exportLog,
  };
}

export type ChannelsStore = ReturnType<typeof createChannelsStore>;
