import { parse as parseToml } from 'smol-toml';
import type { AlhalteApi } from './api';
import { executeJargon, type JargonScript } from './jargon';
import { renderGenerastHtml } from './orfevre';
import {
  PERM_OWNERSHIP,
  evalCAuth,
  formatManifestId,
  parseAddress64,
  type PostmaskTable,
} from './roomAuth';
import { decodeBase64Bytes, parseStateLeaf } from './roomParsers';
import type {
  CatchupMessageItem,
  CharacterView,
  ChatMessage,
  GenerastNode,
  ParsedManifest,
  SceneView,
  UserProfile,
} from './types';

/** Cached message timeline state for a single channel address. */
export interface ChannelCacheEntry {
  localHeadSeq: number;
  rawItems: Map<number, CatchupMessageItem>;
  messages: ChatMessage[];
}

/** External store dependencies required by {@link resolveChannelTimeline}. */
export interface JargonTimelineContext {
  roomId: string;
  api: Pick<AlhalteApi, 'getSnapshots' | 'resolveUsers'>;
  manifests: ParsedManifest[];
  postmaskTable: PostmaskTable | undefined;
  isRoomOwner: boolean;
  characters: CharacterView[];
  scenes: SceneView[];
  activeScene: SceneView | undefined;
  snapshotCache: Map<string, Record<string, string>>;
  userProfiles: Record<string, UserProfile>;
  onUserProfilesUpdated: (nextProfiles: Record<string, UserProfile>) => void;
  resolveActiveJargonScripts: () => Promise<JargonScript[]>;
}

/**
 * Maps Jargon-declared status/parameter keys (e.g. `me.status.HP-current`,
 * `<charId>.parameter.SAN`, `me.status.*`) to canonical state leaf keys stored
 * in the character's `argenterie.character.status` state (`argenterie.status.<label>.value`,
 * `argenterie.status.<label>.max`, `argenterie.parameter.<label>`).
 */
export function resolveCharacterStatusSnapshotKeys(
  declaredKeys: string[],
  charManifestId: string,
  allStatusKeys: string[],
): string[] {
  const normCharId = formatManifestId(charManifestId);
  const out = new Set<string>();
  const allSet = new Set(allStatusKeys);

  for (const raw of declaredKeys) {
    let key = raw;
    if (key.startsWith('me.')) {
      key = key.slice(3);
    } else if (key.startsWith(`${normCharId}.`)) {
      key = key.slice(normCharId.length + 1);
    }

    if (key === 'status.*' || key === '*') {
      for (const k of allStatusKeys) {
        if (k.startsWith('argenterie.status.') || key === '*') out.add(k);
      }
      continue;
    }
    if (key === 'parameter.*') {
      for (const k of allStatusKeys) {
        if (k.startsWith('argenterie.parameter.')) out.add(k);
      }
      continue;
    }

    if (key.startsWith('status.')) {
      const rest = key.slice('status.'.length);
      if (rest.endsWith('-current')) {
        const label = rest.slice(0, -'-current'.length);
        out.add(`argenterie.status.${label}.value`);
        if (allSet.has(`argenterie.status.${label}`)) {
          out.add(`argenterie.status.${label}`);
        }
      } else if (rest.endsWith('-max')) {
        const label = rest.slice(0, -'-max'.length);
        out.add(`argenterie.status.${label}.max`);
      } else if (rest.endsWith('.value') || rest.endsWith('.max')) {
        out.add(`argenterie.status.${rest}`);
      } else {
        out.add(`argenterie.status.${rest}`);
        out.add(`argenterie.status.${rest}.value`);
      }
      continue;
    }

    if (key.startsWith('parameter.')) {
      const label = key.slice('parameter.'.length);
      out.add(`argenterie.parameter.${label}`);
      continue;
    }

    out.add(key);
  }

  return [...out];
}

/**
 * Projects locked state snapshots into a Jargon `world` map along with
 * `deniedKeys` / `deniedPrefixes` when the speaker's secret state is unreadable.
 */
export function buildWorldFromLocks(
  locks: Record<string, Record<string, string>>,
  speakerChar: CharacterView | undefined,
  deniedStateAddrs?: ReadonlySet<string>,
): {
  world: Record<string, unknown>;
  deniedKeys: string[];
  deniedPrefixes: string[];
} {
  const world: Record<string, unknown> = {};
  const deniedKeys: string[] = [];
  const deniedPrefixes: string[] = [];

  for (const [addrHex, kv] of Object.entries(locks)) {
    const { manifestId } = parseAddress64(addrHex);
    const isCharStatus = speakerChar && addrHex === speakerChar.statusStateAddr;
    const isCharSecret = speakerChar && addrHex === speakerChar.secretStateAddr;

    for (const [k, rawVal] of Object.entries(kv)) {
      const parsedVal = parseStateLeaf(rawVal);
      world[`${addrHex}.${k}`] = parsedVal;
      if (isCharStatus) {
        if (k.startsWith('argenterie.status.')) {
          const rest = k.slice('argenterie.status.'.length);
          world[`${manifestId}.status.${rest}`] = parsedVal;
          if (rest.endsWith('.value')) {
            const label = rest.slice(0, -'.value'.length);
            world[`${manifestId}.status.${label}-current`] = parsedVal;
            world[`${manifestId}.status.${label}`] = parsedVal;
          } else if (rest.endsWith('.max')) {
            const label = rest.slice(0, -'.max'.length);
            world[`${manifestId}.status.${label}-max`] = parsedVal;
          }
        } else if (k.startsWith('argenterie.parameter.')) {
          world[`${manifestId}.parameter.${k.slice('argenterie.parameter.'.length)}`] = parsedVal;
        } else {
          world[`${manifestId}.status.${k}`] = parsedVal;
        }
      } else if (isCharSecret) {
        const clean = k.startsWith('secret.') ? k.slice('secret.'.length) : k;
        world[`${manifestId}.secret.${clean}`] = parsedVal;
      } else {
        world[`${manifestId}.${k}`] = parsedVal;
      }
    }
  }

  if (speakerChar) {
    const hasSecretLock = speakerChar.secretStateAddr in locks;
    if (!hasSecretLock) {
      deniedPrefixes.push(`${speakerChar.manifestId}.secret.`);
      deniedKeys.push(`${speakerChar.manifestId}.secret.pepper`);
    }
    const statusDenied =
      (deniedStateAddrs?.has(speakerChar.statusStateAddr) ?? false) ||
      (!speakerChar.canReadStatus && !(speakerChar.statusStateAddr in locks));
    if (statusDenied) {
      deniedPrefixes.push(`${speakerChar.manifestId}.status.`);
      deniedPrefixes.push(`${speakerChar.manifestId}.parameter.`);
    }
  }

  return { world, deniedKeys, deniedPrefixes };
}

/**
 * Resolves a channel's raw catchup messages into an ordered {@link ChatMessage} timeline:
 * fetches missing lock snapshots, applies `OverwrapMap` (Normal/Insert/Edit/Delete),
 * resolves speaker profiles, executes Jargon scripts, and renders HTML.
 */
export async function resolveChannelTimeline(
  ctx: JargonTimelineContext,
  channelAddrHex: string,
  entry: ChannelCacheEntry,
): Promise<ChatMessage[]> {
  const { manifestId, localId } = parseAddress64(channelAddrHex);
  const chManifest = ctx.manifests.find((m) => m.manifestId === manifestId);
  const chResource = chManifest?.channels.find((c) => c.ptr === localId);
  const channelOwnerIds = new Set<string>();
  if (chResource) {
    for (const [uid, bits] of Object.entries(chResource.auth.users)) {
      const eff = evalCAuth(
        { default: bits, users: { [uid]: bits } },
        ctx.postmaskTable,
        uid,
      );
      if ((eff & PERM_OWNERSHIP) !== 0) {
        channelOwnerIds.add(uid);
      }
    }
  }

  const decoder = new TextDecoder();
  const sortedRaw = [...entry.rawItems.values()].sort((a, b) => a.seq - b.seq);

  // 1. Parse raw message TOML payloads and collect missing lock snapshots.
  const parsedItems: Array<{
    raw: CatchupMessageItem;
    msgTbl: Record<string, unknown>;
    op: 'normal' | 'edit' | 'delete' | 'insert';
    target?: string;
    snapRefs: Record<string, number>;
  }> = [];
  const missingByState = new Map<string, Set<number>>();

  for (const raw of sortedRaw) {
    const text =
      raw.payload !== undefined
        ? raw.payload
        : decoder.decode(decodeBase64Bytes(raw.payload_b64));
    let rootTbl: Record<string, unknown> = {};
    try {
      rootTbl = parseToml(text) as Record<string, unknown>;
    } catch {
      rootTbl = {};
    }
    const msgTbl =
      rootTbl.message && typeof rootTbl.message === 'object'
        ? (rootTbl.message as Record<string, unknown>)
        : {};

    let op: 'normal' | 'edit' | 'delete' | 'insert' = 'normal';
    let target: string | undefined;
    if (typeof msgTbl.op === 'string' && typeof msgTbl.target === 'string') {
      if (msgTbl.op === 'edit' || msgTbl.op === 'delete' || msgTbl.op === 'insert') {
        op = msgTbl.op;
        target = msgTbl.target.toLowerCase();
      }
    } else if (typeof msgTbl.edit === 'string') {
      op = 'edit';
      target = msgTbl.edit.toLowerCase();
    } else if (typeof msgTbl.delete === 'string') {
      op = 'delete';
      target = msgTbl.delete.toLowerCase();
    } else if (typeof msgTbl.insert === 'string') {
      op = 'insert';
      target = msgTbl.insert.toLowerCase();
    }

    const snapRefs: Record<string, number> = {};
    const lockTbl =
      msgTbl.lock && typeof msgTbl.lock === 'object'
        ? (msgTbl.lock as Record<string, unknown>)
        : undefined;
    const snapTbl =
      lockTbl?.snap && typeof lockTbl.snap === 'object'
        ? (lockTbl.snap as Record<string, unknown>)
        : undefined;
    if (snapTbl) {
      for (const [addrHex, snapVal] of Object.entries(snapTbl)) {
        const normAddr = addrHex.toLowerCase();
        const snapNum = typeof snapVal === 'bigint' ? Number(snapVal) : Number(snapVal);
        if (Number.isFinite(snapNum) && snapNum > 0) {
          snapRefs[normAddr] = snapNum;
          const cacheKey = `${normAddr}:${snapNum}`;
          if (!ctx.snapshotCache.has(cacheKey)) {
            let set = missingByState.get(normAddr);
            if (!set) {
              set = new Set<number>();
              missingByState.set(normAddr, set);
            }
            set.add(snapNum);
          }
        }
      }
    }

    parsedItems.push({ raw, msgTbl, op, target, snapRefs });
  }

  // Batch-fetch missing snapshots
  const deniedSnapshotAddrs = new Set<string>();
  for (const [addrHex, snapsSet] of missingByState.entries()) {
    try {
      const fetched = await ctx.api.getSnapshots(ctx.roomId, addrHex, [...snapsSet]);
      for (const item of fetched) {
        ctx.snapshotCache.set(`${addrHex}:${item.snap}`, item.entries);
      }
    } catch {
      // State snapshot may be unreadable (e.g. secret state denied to current viewer);
      // cache empty denial marker so Jargon treats it as denied.
      deniedSnapshotAddrs.add(addrHex);
      for (const s of snapsSet) {
        ctx.snapshotCache.set(`${addrHex}:${s}`, {});
      }
    }
  }

  // 2. Apply OverwrapMap rules (Normal / Insert / Edit / Delete)
  interface OverwrapEntry {
    head: string;
    seq: number;
    timestamp: number;
    entropy: string;
    userId: string;
    msgTbl: Record<string, unknown>;
    locks: Record<string, Record<string, string>>;
    edited: boolean;
    deleted: boolean;
  }

  const timeline: string[] = [];
  const entriesByHead = new Map<string, OverwrapEntry>();

  const collectLocks = (snapRefs: Record<string, number>): Record<string, Record<string, string>> => {
    const locks: Record<string, Record<string, string>> = {};
    for (const [addrHex, snapNum] of Object.entries(snapRefs)) {
      const entries = ctx.snapshotCache.get(`${addrHex}:${snapNum}`);
      if (entries && Object.keys(entries).length > 0) {
        locks[addrHex] = entries;
      }
    }
    return locks;
  };

  for (const item of parsedItems) {
    const head = item.raw.head.toLowerCase();
    const author = (item.raw.account_id ?? '').toLowerCase();

    if (item.op === 'normal') {
      entriesByHead.set(head, {
        head,
        seq: item.raw.seq,
        timestamp: item.raw.timestamp,
        entropy: item.raw.entropy,
        userId: author,
        msgTbl: item.msgTbl,
        locks: collectLocks(item.snapRefs),
        edited: false,
        deleted: false,
      });
      timeline.push(head);
    } else if (item.op === 'insert' && item.target) {
      const targetEntry = entriesByHead.get(item.target);
      if (!targetEntry || targetEntry.seq >= item.raw.seq) continue;
      entriesByHead.set(head, {
        head,
        seq: item.raw.seq,
        timestamp: item.raw.timestamp,
        entropy: item.raw.entropy,
        userId: author,
        msgTbl: item.msgTbl,
        locks: collectLocks(item.snapRefs),
        edited: false,
        deleted: false,
      });
      const pos = timeline.indexOf(item.target);
      if (pos !== -1) timeline.splice(pos, 0, head);
    } else if (item.op === 'edit' && item.target) {
      const orig = entriesByHead.get(item.target);
      if (!orig || orig.seq >= item.raw.seq || orig.deleted) continue;
      const canMod =
        (author !== '' && author === orig.userId) ||
        channelOwnerIds.has(author) ||
        ctx.isRoomOwner;
      if (!canMod) continue;
      orig.entropy = item.raw.entropy;
      orig.msgTbl = item.msgTbl;
      orig.locks = collectLocks(item.snapRefs);
      orig.edited = true;
    } else if (item.op === 'delete' && item.target) {
      const orig = entriesByHead.get(item.target);
      if (!orig || orig.seq >= item.raw.seq) continue;
      const canMod =
        (author !== '' && author === orig.userId) ||
        channelOwnerIds.has(author) ||
        ctx.isRoomOwner;
      if (!canMod) continue;
      orig.deleted = true;
    }
  }

  // 3. Resolve missing speaker UserProfiles
  let currentProfiles = ctx.userProfiles;
  const unknownUids = new Set<string>();
  for (const e of entriesByHead.values()) {
    if (e.userId && !(e.userId in currentProfiles)) {
      unknownUids.add(e.userId);
    }
  }
  if (unknownUids.size > 0) {
    try {
      const profiles = await ctx.api.resolveUsers([...unknownUids]);
      const nextProfiles = { ...currentProfiles };
      for (const p of profiles) {
        nextProfiles[p.user_id.toLowerCase()] = p;
      }
      currentProfiles = nextProfiles;
      ctx.onUserProfilesUpdated(nextProfiles);
    } catch {
      // Ignore profile resolution failure
    }
  }

  // 4. Execute Jargon + orfevre HTML rendering per message
  const jargonScripts = await ctx.resolveActiveJargonScripts();
  const msgScene = ctx.scenes.find((s) => s.manifestId === manifestId) ?? ctx.activeScene;

  const resolved: ChatMessage[] = [];
  for (const head of timeline) {
    const e = entriesByHead.get(head);
    if (!e) continue;

    if (e.deleted) {
      resolved.push({
        head: e.head,
        seq: e.seq,
        timestamp: e.timestamp,
        entropy: e.entropy,
        userId: e.userId,
        speaker: '',
        content: '',
        ast: [],
        renderedHtml: '',
        attachments: [],
        deleted: true,
        edited: e.edited,
      });
      continue;
    }

    const content = typeof e.msgTbl.content === 'string' ? e.msgTbl.content : '';
    const charId =
      typeof e.msgTbl.character_id === 'string'
        ? formatManifestId(e.msgTbl.character_id)
        : undefined;
    const speakerChar = charId ? ctx.characters.find((c) => c.manifestId === charId) : undefined;
    const speaker =
      typeof e.msgTbl.speaker === 'string' && e.msgTbl.speaker.length > 0
        ? e.msgTbl.speaker
        : speakerChar?.name ??
          currentProfiles[e.userId]?.dispname ??
          currentProfiles[e.userId]?.username ??
          '匿名';

    let ast: GenerastNode[] = [{ type: 'Text', text: content }];
    let jargonAttrs: Record<string, unknown> = {};

    if (jargonScripts.length > 0 && content.length > 0) {
      try {
        const { world, deniedKeys, deniedPrefixes } = buildWorldFromLocks(
          e.locks,
          speakerChar,
          deniedSnapshotAddrs,
        );
        const out = await executeJargon(jargonScripts, {
          input: content,
          entropy: e.entropy,
          speaker_state_prefix: speakerChar?.manifestId,
          scene_state_prefix: msgScene?.manifestId,
          world,
          denied_keys: deniedKeys,
          denied_prefixes: deniedPrefixes,
        });
        ast = out.ast;
        jargonAttrs = out.attributes;
      } catch {
        ast = [{ type: 'Text', text: content }];
      }
    }

    const renderedHtml = await renderGenerastHtml(ast);
    const attachments = Array.isArray(e.msgTbl.attachments)
      ? e.msgTbl.attachments.map(String)
      : [];
    const staging =
      typeof e.msgTbl.staging === 'string'
        ? e.msgTbl.staging
        : typeof jargonAttrs['staging.diceroll'] === 'string'
          ? jargonAttrs['staging.diceroll']
          : undefined;

    resolved.push({
      head: e.head,
      seq: e.seq,
      timestamp: e.timestamp,
      entropy: e.entropy,
      userId: e.userId,
      speaker,
      emotion: typeof e.msgTbl.emotion === 'string' ? e.msgTbl.emotion : undefined,
      content,
      ast,
      renderedHtml,
      ...(Object.keys(e.locks).length > 0 ? { locks: e.locks } : {}),
      staging,
      replyTo: typeof e.msgTbl.reply_to === 'string' ? e.msgTbl.reply_to : undefined,
      attachments,
      deleted: false,
      edited: e.edited,
    });
  }

  return resolved;
}
