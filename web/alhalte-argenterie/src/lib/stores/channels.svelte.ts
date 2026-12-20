import { parse as parseToml, stringify as stringifyToml } from 'smol-toml';
import {
  declareJargon,
  executeJargon,
  loadJargonEntry,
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
  BINDING_SCENE_EPHEMERAL,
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
  BanquetteNotifyEvent,
  CatchupMessageItem,
  ChannelAppendResult,
  CharacterView,
  ChatMessage,
  LogTabRef,
  ManifestResourceEntry,
  SceneView,
  TypingUserInfo,
} from '../types';
import type { RoomSessionStore } from './roomSession.svelte';
import type { CreateTabOptions, SendMessageOptions } from './types';

export interface ChannelsStoreDeps {
  session: RoomSessionStore;
  getScenes: () => SceneView[];
  getActiveScene: () => SceneView | undefined;
  getSceneSwitching: () => boolean;
  getCharacters: () => CharacterView[];
  ensureSceneTabletopsLoaded: () => Promise<void>;
  ensureAllCharactersLoaded: () => Promise<void>;
  ensureCharacterLoaded: (charId: string, includeSecret?: boolean) => Promise<void>;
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

  // Ephemeral typing indicator state (per channel address -> senderKey -> TypingUserInfo)
  const TYPING_HEARTBEAT_MS = 1500;
  const TYPING_IDLE_STOP_MS = 2600;
  const TYPING_VIEWER_TTL_MS = 4500;
  let typingByChannel = $state<Record<string, Record<string, TypingUserInfo>>>({});
  let typingPruneTimer: ReturnType<typeof setInterval> | null = null;
  let localTypingIdleTimer: ReturnType<typeof setTimeout> | null = null;
  let lastTypingSent: {
    channelAddr: string;
    ephemeralAddr: string;
    active: boolean;
    speaker: string;
    at: number;
  } | null = null;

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

  const activeTabTypers = $derived.by<TypingUserInfo[]>(() => {
    const addr = activeTabAddr.toLowerCase();
    const map = addr ? typingByChannel[addr] : undefined;
    if (!map) return [];
    const now = Date.now();
    return Object.values(map)
      .filter((t) => t.expiresAt > now)
      .map((t) => {
        if (t.name) return t;
        const prof = t.userId ? session.userProfiles[t.userId] : undefined;
        return {
          ...t,
          name: prof?.dispname || prof?.username || 'だれか',
        };
      });
  });

  function resolveTypingEphemeralAddr(channelAddrHex: string): string | null {
    const addr = channelAddrHex.toLowerCase();
    if (!addr) return null;
    const { manifestId, localId } = parseAddress64(addr);
    const manifest = session.manifests.find((m) => m.manifestId === manifestId);
    if (!manifest) return null;

    // 1. Tab-scoped ephemeral (used by secret tabs so typing never leaks to wider readers)
    const tabBinding = `${BINDING_LOG_EPHEMERAL_PREFIX}${localId}`;
    const tabEph = manifest.ephemerals.find((e) => e.binding === tabBinding);
    if (tabEph) {
      return session.canWriteEphemeral(tabEph.addrHex) ? tabEph.addrHex : null;
    }

    // 2. Scene/lobby-scoped ephemeral (only when tab is not narrower than the scene ephemeral)
    const sceneEph = manifest.ephemerals.find((e) => e.binding === BINDING_SCENE_EPHEMERAL);
    if (!sceneEph) return null;

    const ch = manifest.channels.find((c) => c.ptr === localId);
    if (
      ch &&
      (ch.auth.default & PERM_READ) === 0 &&
      (sceneEph.auth.default & PERM_READ) !== 0
    ) {
      return null;
    }
    return session.canWriteEphemeral(sceneEph.addrHex) ? sceneEph.addrHex : null;
  }

  function ensureTypingPruneTimer(): void {
    if (typingPruneTimer !== null) return;
    typingPruneTimer = setInterval(() => {
      const now = Date.now();
      let changed = false;
      let anyRemaining = false;
      const nextAll: Record<string, Record<string, TypingUserInfo>> = {};
      for (const [chAddr, senders] of Object.entries(typingByChannel)) {
        const nextSenders: Record<string, TypingUserInfo> = {};
        for (const [key, info] of Object.entries(senders)) {
          if (info.expiresAt > now) {
            nextSenders[key] = info;
            anyRemaining = true;
          } else {
            changed = true;
          }
        }
        if (Object.keys(nextSenders).length > 0) {
          nextAll[chAddr] = nextSenders;
        }
      }
      if (changed) {
        typingByChannel = nextAll;
      }
      if (!anyRemaining && typingPruneTimer !== null) {
        clearInterval(typingPruneTimer);
        typingPruneTimer = null;
      }
    }, 1000);
  }

  function clearTypingForUser(channelAddrHex: string, userId: string | undefined): void {
    const uid = userId?.trim().toLowerCase();
    if (!uid) return;
    const addr = channelAddrHex.toLowerCase();
    const existing = typingByChannel[addr];
    if (!existing || !(uid in existing)) return;
    const nextSenders = { ...existing };
    delete nextSenders[uid];
    const nextAll = { ...typingByChannel };
    if (Object.keys(nextSenders).length === 0) {
      delete nextAll[addr];
    } else {
      nextAll[addr] = nextSenders;
    }
    typingByChannel = nextAll;
  }

  function dispatchTypingEphemeral(
    ephemeralAddr: string,
    channelAddr: string,
    active: boolean,
    speaker: string,
  ): void {
    if (typeof session.api.sendEphemeral !== 'function') return;
    const typingTable: Record<string, unknown> = {
      channel: channelAddr,
      active,
      ...(speaker ? { speaker } : {}),
    };
    void session.api
      .sendEphemeral(session.roomId, ephemeralAddr, { typing: typingTable })
      .catch(() => {});
  }

  function notifyTyping(channelAddrHex: string, active: boolean, speaker = ''): void {
    const channelAddr = channelAddrHex.toLowerCase();
    if (!channelAddr) return;
    const trimmedSpeaker = speaker.trim();

    if (localTypingIdleTimer !== null) {
      clearTimeout(localTypingIdleTimer);
      localTypingIdleTimer = null;
    }

    if (!active) {
      if (
        lastTypingSent &&
        lastTypingSent.active &&
        lastTypingSent.channelAddr === channelAddr
      ) {
        dispatchTypingEphemeral(
          lastTypingSent.ephemeralAddr,
          channelAddr,
          false,
          trimmedSpeaker || lastTypingSent.speaker,
        );
        lastTypingSent = {
          ...lastTypingSent,
          active: false,
          at: Date.now(),
        };
      }
      return;
    }

    const ephemeralAddr = resolveTypingEphemeralAddr(channelAddr);
    if (!ephemeralAddr) return;

    const now = Date.now();
    const shouldSendNow =
      !lastTypingSent ||
      !lastTypingSent.active ||
      lastTypingSent.channelAddr !== channelAddr ||
      lastTypingSent.ephemeralAddr !== ephemeralAddr ||
      lastTypingSent.speaker !== trimmedSpeaker ||
      now - lastTypingSent.at >= TYPING_HEARTBEAT_MS;

    if (shouldSendNow) {
      dispatchTypingEphemeral(ephemeralAddr, channelAddr, true, trimmedSpeaker);
      lastTypingSent = {
        channelAddr,
        ephemeralAddr,
        active: true,
        speaker: trimmedSpeaker,
        at: now,
      };
    }

    localTypingIdleTimer = setTimeout(() => {
      localTypingIdleTimer = null;
      notifyTyping(channelAddr, false, trimmedSpeaker);
    }, TYPING_IDLE_STOP_MS);
  }

  function handleEphemeralEvent(
    evt: Extract<BanquetteNotifyEvent, { type: 'ephemeral' }>,
  ): void {
    let parsed: Record<string, unknown>;
    try {
      parsed = parseToml(evt.payload) as Record<string, unknown>;
    } catch {
      return;
    }
    const typingTbl =
      parsed.typing && typeof parsed.typing === 'object' && !Array.isArray(parsed.typing)
        ? (parsed.typing as Record<string, unknown>)
        : null;
    if (!typingTbl) return;

    const channelAddr =
      typeof typingTbl.channel === 'string' ? typingTbl.channel.trim().toLowerCase() : '';
    if (!channelAddr) return;

    const senderUid = evt.account_id?.trim().toLowerCase();
    const selfUid = session.currentUserId?.trim().toLowerCase();
    if (senderUid && selfUid && senderUid === selfUid) {
      return;
    }

    const speaker = typeof typingTbl.speaker === 'string' ? typingTbl.speaker.trim() : '';
    const senderKey = senderUid || (speaker ? `anon:${speaker}` : `anon:${evt.ephemeral}`);
    const isActive = typingTbl.active !== false;

    const curChannel = typingByChannel[channelAddr] ?? {};
    if (!isActive) {
      if (!(senderKey in curChannel)) return;
      const nextSenders = { ...curChannel };
      delete nextSenders[senderKey];
      const nextAll = { ...typingByChannel };
      if (Object.keys(nextSenders).length === 0) {
        delete nextAll[channelAddr];
      } else {
        nextAll[channelAddr] = nextSenders;
      }
      typingByChannel = nextAll;
      return;
    }

    if (senderUid && !session.userProfiles[senderUid]) {
      void session.resolveUserProfiles([senderUid]);
    }
    typingByChannel = {
      ...typingByChannel,
      [channelAddr]: {
        ...curChannel,
        [senderKey]: {
          key: senderKey,
          ...(senderUid ? { userId: senderUid } : {}),
          name: speaker,
          expiresAt: Date.now() + TYPING_VIEWER_TTL_MS,
        },
      },
    };
    ensureTypingPruneTimer();
  }

  function dispose(): void {
    if (typingPruneTimer !== null) {
      clearInterval(typingPruneTimer);
      typingPruneTimer = null;
    }
    if (localTypingIdleTimer !== null) {
      clearTimeout(localTypingIdleTimer);
      localTypingIdleTimer = null;
    }
  }

  const sceneLoading = $derived(
    session.loading ||
      deps.getSceneSwitching() ||
      (Boolean(activeTabAddr) &&
        (loadingChannelAddrs[activeTabAddr] ?? 0) > 0 &&
        !(activeTabAddr in channelCache)),
  );

  async function resolveActiveJargonScripts(): Promise<JargonScript[]> {
    const scripts: JargonScript[] = [];
    for (const entry of session.activeJargonExtensions) {
      try {
        scripts.push(await loadJargonEntry(entry, session.api));
      } catch {
        // Ignore unavailable official preset or missing cellar tin
      }
    }
    return scripts;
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
      userProfiles: session.userProfiles,
      onUserProfilesUpdated: (nextProfiles) => {
        session.setUserProfiles(nextProfiles);
      },
      resolveActiveJargonScripts,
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
          clearTypingForUser(addr, item.account_id);
        }
      }

      const updatedEntry: ChannelCacheEntry = {
        localHeadSeq: maxSeq,
        rawItems: nextRaw,
        messages: existing.messages,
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

    let lockedIcon = '';
    if (speakerChar) {
      const matchedEmo = options.emotion
        ? speakerChar.emotions.find((e) => e.label === options.emotion)
        : undefined;
      if (matchedEmo?.icon?.trim()) {
        lockedIcon = matchedEmo.icon.trim();
      } else if (speakerChar.icon?.trim()) {
        lockedIcon = speakerChar.icon.trim();
      } else if (speakerChar.picture?.trim()) {
        lockedIcon = speakerChar.picture.trim();
      }
    } else if (session.currentUser?.icon?.trim()) {
      lockedIcon = session.currentUser.icon.trim();
    }

    const msgTable: Record<string, unknown> = {
      content,
      ...(options.speaker ? { speaker: options.speaker } : {}),
      ...(speakerChar ? { character_id: speakerChar.manifestId } : {}),
      icon: lockedIcon,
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
          await session.mutateState(speakerChar.statusStateAddr, statusMutateSet);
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

  async function createTab(
    sceneManifestId: string | null,
    tabName: string,
    options: CreateTabOptions = {},
  ): Promise<string> {
    const isGlobal = sceneManifestId === null;
    const targetId = isGlobal ? ROOT_MANIFEST_ID : formatManifestId(sceneManifestId);
    const target = session.manifests.find((m) => m.manifestId === targetId);
    if (!target) throw new Error(`Manifest ${targetId} not found`);

    const nextPtr =
      target.channels.reduce((max, c) => (c.ptr > max ? c.ptr : max), 0) + 1;
    const uid = session.currentUserId?.toLowerCase();
    const bindingPrefix = isGlobal ? BINDING_LOBBY_LOG_PREFIX : BINDING_SCENE_LOG_PREFIX;
    const tabUsers: Record<string, number> = uid ? { [uid]: PERM_ALL } : {};
    if (options.secret) {
      for (const rawUid of options.allowedUsers ?? []) {
        const norm = rawUid.trim().toLowerCase();
        if (norm && norm !== uid) tabUsers[norm] = PERM_READ_WRITE;
      }
    }
    const tabAuth = {
      default: options.secret ? PERM_NONE : (options.defaultAuth ?? PERM_READ_WRITE),
      users: tabUsers,
    };
    const nextEphemerals = target.ephemerals.map(({ binding, ptr, auth }) => ({
      binding,
      ptr,
      auth,
    }));
    if (options.secret) {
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
          binding: `${bindingPrefix}${tabName}`,
          ptr: nextPtr,
          auth: tabAuth,
        },
      ],
      ephemerals: nextEphemerals,
    });
    return formatAddress64(targetId, nextPtr);
  }

  async function exportLog(
    options: ExportLogOptions = {},
  ): Promise<{ filename: string; mimeType: string; content: string }> {
    await Promise.all([
      deps.ensureSceneTabletopsLoaded(),
      deps.ensureAllCharactersLoaded(),
    ]);
    return exportRoomOrSceneLog(
      {
        roomId: session.roomId,
        roomName: session.roomName,
        api: session.api,
        scenes: deps.getScenes(),
        activeScene: deps.getActiveScene(),
        globalTabs,
        characters: deps.getCharacters(),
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
    get activeTabTypers() {
      return activeTabTypers;
    },
    get sceneLoading() {
      return sceneLoading;
    },
    buildTabRef,
    catchupChannel,
    setActiveTab,
    handleChannelHeadEvent,
    handleEphemeralEvent,
    notifyTyping,
    dispose,
    syncActiveTabOnManifestReload,
    resyncOtherChannels,
    sendMessage,
    editMessage,
    deleteMessage,
    createTab,
    exportLog,
  };
}

export type ChannelsStore = ReturnType<typeof createChannelsStore>;
