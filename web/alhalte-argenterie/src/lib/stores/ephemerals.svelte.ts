import { parse as parseToml } from 'smol-toml';
import {
  BINDING_LOG_EPHEMERAL_PREFIX,
  BINDING_SCENE_EPHEMERAL,
  PERM_READ,
  parseAddress64,
} from '../roomAuth';
import type { BanquetteNotifyEvent, TypingUserInfo } from '../types';
import type { RoomSessionStore } from './roomSession.svelte';

export interface EphemeralsStoreDeps {
  session: RoomSessionStore;
  getActiveTabAddr: () => string;
}

const TYPING_HEARTBEAT_MS = 1500;
const TYPING_IDLE_STOP_MS = 2600;
const TYPING_VIEWER_TTL_MS = 4500;

/**
 * Ephemeral broadcast primitive sub-store (`[[ephemeral]]`):
 * sends/receives zero-persistence TOML events (starting with `[typing]` indicators)
 * independently of persistent `channel` logs and `state` stores.
 */
export function createEphemeralsStore(deps: EphemeralsStoreDeps) {
  const { session } = deps;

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

  function getTypersForChannel(channelAddrHex: string): TypingUserInfo[] {
    const addr = channelAddrHex.toLowerCase();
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
  }

  const activeTabTypers = $derived.by<TypingUserInfo[]>(() =>
    getTypersForChannel(deps.getActiveTabAddr()),
  );

  /** Sends a validated TOML payload to an `[[ephemeral]]` resource address. */
  async function sendEphemeral(
    addrHex: string,
    payload: string | Record<string, unknown>,
  ): Promise<void> {
    if (typeof session.api.sendEphemeral !== 'function') return;
    await session.api.sendEphemeral(session.roomId, addrHex.toLowerCase(), payload);
  }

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
    const typingTable: Record<string, unknown> = {
      channel: channelAddr,
      active,
      ...(speaker ? { speaker } : {}),
    };
    void sendEphemeral(ephemeralAddr, { typing: typingTable }).catch(() => {});
  }

  /** Publishes throttled `[typing]` state for `channelAddrHex` via its matching `[[ephemeral]]`. */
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

  function handleTypingPayload(
    evt: Extract<BanquetteNotifyEvent, { type: 'ephemeral' }>,
    typingTbl: Record<string, unknown>,
  ): void {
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

  /** Handles incoming SSE `ephemeral` events and dispatches known payload tables. */
  function handleEphemeralEvent(
    evt: Extract<BanquetteNotifyEvent, { type: 'ephemeral' }>,
  ): void {
    let parsed: Record<string, unknown>;
    try {
      parsed = parseToml(evt.payload) as Record<string, unknown>;
    } catch {
      return;
    }
    if (parsed.typing && typeof parsed.typing === 'object' && !Array.isArray(parsed.typing)) {
      handleTypingPayload(evt, parsed.typing as Record<string, unknown>);
    }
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

  return {
    get activeTabTypers() {
      return activeTabTypers;
    },
    getTypersForChannel,
    sendEphemeral,
    notifyTyping,
    clearTypingForUser,
    handleEphemeralEvent,
    dispose,
  };
}

export type EphemeralsStore = ReturnType<typeof createEphemeralsStore>;
