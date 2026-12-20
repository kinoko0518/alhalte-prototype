import type { AlhalteApi } from './api';
import { executeJargonBatch, type JargonExecuteInput, type JargonScript } from './jargon';
import {
  buildWorldFromLocksSync,
  initOrfevreWasm,
  renderGenerastNodesSync,
  resolveCharacterStatusSnapshotKeysSync,
  resolveOverwrapTimelineSync,
} from './orfevre';
import {
  PERM_OWNERSHIP,
  evalCAuth,
  parseAddress64,
  type PostmaskTable,
} from './roomAuth';
import type {
  CatchupMessageItem,
  CharacterView,
  ChatMessage,
  GenerastNode,
  ParsedManifest,
  SceneView,
  UserProfile,
} from './types';

/** Cached Jargon evaluation + rendered HTML for a single resolved message head. */
export interface ResolvedMessageCacheItem {
  fingerprint: string;
  ast: GenerastNode[];
  jargonAttrs: Record<string, unknown>;
  renderedHtml: string;
}

/** Cached message timeline state for a single channel address. */
export interface ChannelCacheEntry {
  localHeadSeq: number;
  rawItems: Map<number, CatchupMessageItem>;
  messages: ChatMessage[];
  /** Incremental per-head Jargon/HTML evaluation cache (`O(1)` for unchanged messages). */
  evalCache?: Map<string, ResolvedMessageCacheItem>;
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
 * in `argenterie.character.status` via `carte::resolve_character_status_snapshot_keys`.
 */
export function resolveCharacterStatusSnapshotKeys(
  declaredKeys: string[],
  charManifestId: string,
  allStatusKeys: string[],
): string[] {
  return resolveCharacterStatusSnapshotKeysSync(declaredKeys, charManifestId, allStatusKeys);
}

/**
 * Projects locked state snapshots into a Jargon `world` map along with
 * `deniedKeys` / `deniedPrefixes` via `carte::build_world_from_locks`.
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
  return buildWorldFromLocksSync(
    locks,
    speakerChar
      ? {
          manifestId: speakerChar.manifestId,
          statusStateAddr: speakerChar.statusStateAddr,
          secretStateAddr: speakerChar.secretStateAddr,
          canReadStatus: speakerChar.canReadStatus,
        }
      : null,
    deniedStateAddrs ? [...deniedStateAddrs] : [],
  );
}

function fnv1aHex(str: string): string {
  let hash = 0x811c9dc5;
  for (let i = 0; i < str.length; i += 1) {
    hash ^= str.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0).toString(16).padStart(8, '0');
}

function fingerprintScripts(scripts: JargonScript[]): string {
  return scripts.map((s) => `${s.name}:${s.code.length}:${fnv1aHex(s.code)}`).join('|');
}

function fingerprintLocks(
  locks: Record<string, Record<string, string>>,
  deniedKeys: string[],
  deniedPrefixes: string[],
): string {
  const parts: string[] = [];
  for (const addr of Object.keys(locks).sort()) {
    const kv = locks[addr];
    const kvParts = Object.keys(kv)
      .sort()
      .map((k) => `${k}=${kv[k]}`);
    parts.push(`${addr}:{${kvParts.join(',')}}`);
  }
  if (deniedKeys.length > 0) parts.push(`dk:${deniedKeys.join(',')}`);
  if (deniedPrefixes.length > 0) parts.push(`dp:${deniedPrefixes.join(',')}`);
  return fnv1aHex(parts.join(';'));
}

/**
 * Resolves a channel's raw catchup messages into an ordered {@link ChatMessage} timeline:
 * 1. Applies `OverwrapMap` (`Normal`/`Insert`/`Edit`/`Delete`) in Rust (`carte`).
 * 2. Parallel-fetches missing lock snapshots and speaker `UserProfile`s.
 * 3. Reuses cached Jargon/HTML evaluations for unchanged message heads (`O(1)` incremental).
 * 4. Evaluates only uncached messages in a single `executeJargonBatch` call + sync `orfevre` HTML.
 */
export async function resolveChannelTimeline(
  ctx: JargonTimelineContext,
  channelAddrHex: string,
  entry: ChannelCacheEntry,
): Promise<ChatMessage[]> {
  await initOrfevreWasm();

  const { manifestId, localId } = parseAddress64(channelAddrHex);
  const chManifest = ctx.manifests.find((m) => m.manifestId === manifestId);
  const chResource = chManifest?.channels.find((c) => c.ptr === localId);
  const channelOwnerIds: string[] = [];
  if (chResource) {
    for (const [uid, bits] of Object.entries(chResource.auth.users)) {
      const eff = evalCAuth(
        { default: bits, users: { [uid]: bits } },
        ctx.postmaskTable,
        uid,
      );
      if ((eff & PERM_OWNERSHIP) !== 0) {
        channelOwnerIds.push(uid);
      }
    }
  }

  const sortedRaw = [...entry.rawItems.values()].sort((a, b) => a.seq - b.seq);

  // 1. OverwrapMap resolution in Rust (`carte::resolve_overwrap_timeline`)
  const overwrapped = resolveOverwrapTimelineSync(sortedRaw, channelOwnerIds, ctx.isRoomOwner);

  // 2. Collect and parallel-fetch missing lock snapshots
  const missingByState = new Map<string, Set<number>>();
  for (const item of overwrapped) {
    if (item.deleted) continue;
    for (const [addrHex, snapNum] of Object.entries(item.snapRefs)) {
      const cacheKey = `${addrHex}:${snapNum}`;
      if (!ctx.snapshotCache.has(cacheKey)) {
        let set = missingByState.get(addrHex);
        if (!set) {
          set = new Set<number>();
          missingByState.set(addrHex, set);
        }
        set.add(snapNum);
      }
    }
  }

  const deniedSnapshotAddrs = new Set<string>();
  if (missingByState.size > 0) {
    await Promise.all(
      [...missingByState.entries()].map(async ([addrHex, snapsSet]) => {
        try {
          const fetched = await ctx.api.getSnapshots(ctx.roomId, addrHex, [...snapsSet]);
          for (const item of fetched) {
            ctx.snapshotCache.set(`${addrHex}:${item.snap}`, item.entries);
          }
        } catch {
          deniedSnapshotAddrs.add(addrHex);
          for (const s of snapsSet) {
            ctx.snapshotCache.set(`${addrHex}:${s}`, {});
          }
        }
      }),
    );
  }

  // 3. Resolve missing speaker UserProfiles
  let currentProfiles = ctx.userProfiles;
  const unknownUids = new Set<string>();
  for (const item of overwrapped) {
    if (item.userId && !(item.userId in currentProfiles)) {
      unknownUids.add(item.userId);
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

  // 4. Incremental cache check + single batch Jargon evaluation for uncached items
  const jargonScripts = await ctx.resolveActiveJargonScripts();
  const scriptsFp = fingerprintScripts(jargonScripts);
  const msgScene = ctx.scenes.find((s) => s.manifestId === manifestId) ?? ctx.activeScene;
  const charById = new Map(ctx.characters.map((c) => [c.manifestId, c]));

  const prevEvalCache = entry.evalCache ?? new Map<string, ResolvedMessageCacheItem>();
  const nextEvalCache = new Map<string, ResolvedMessageCacheItem>();

  interface PendingEval {
    msgIndex: number;
    head: string;
    fingerprint: string;
    content: string;
    jargonInput: JargonExecuteInput;
  }

  const resolved: ChatMessage[] = new Array(overwrapped.length);
  const pendingEvals: PendingEval[] = [];

  for (let i = 0; i < overwrapped.length; i += 1) {
    const e = overwrapped[i];

    if (e.deleted) {
      resolved[i] = {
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
      };
      continue;
    }

    const locks: Record<string, Record<string, string>> = {};
    for (const [addrHex, snapNum] of Object.entries(e.snapRefs)) {
      const entries = ctx.snapshotCache.get(`${addrHex}:${snapNum}`);
      if (entries && Object.keys(entries).length > 0) {
        locks[addrHex] = entries;
      }
    }

    const speakerChar = e.characterId ? charById.get(e.characterId) : undefined;
    const speaker =
      e.speaker && e.speaker.length > 0
        ? e.speaker
        : speakerChar?.name ??
          currentProfiles[e.userId]?.dispname ??
          currentProfiles[e.userId]?.username ??
          '匿名';

    const worldProj =
      jargonScripts.length > 0 && e.content.length > 0
        ? buildWorldFromLocks(locks, speakerChar, deniedSnapshotAddrs)
        : { world: {}, deniedKeys: [], deniedPrefixes: [] };

    const msgFp = `${scriptsFp}|${e.entropy}|${speakerChar?.manifestId ?? ''}|${msgScene?.manifestId ?? ''}|${fnv1aHex(e.content)}|${e.content.length}|${fingerprintLocks(locks, worldProj.deniedKeys, worldProj.deniedPrefixes)}`;

    const cached = prevEvalCache.get(e.head);
    if (cached && cached.fingerprint === msgFp) {
      nextEvalCache.set(e.head, cached);
      const staging =
        e.staging ??
        (typeof cached.jargonAttrs['staging.diceroll'] === 'string'
          ? (cached.jargonAttrs['staging.diceroll'] as string)
          : undefined);
      resolved[i] = {
        head: e.head,
        seq: e.seq,
        timestamp: e.timestamp,
        entropy: e.entropy,
        userId: e.userId,
        ...(e.characterId ? { characterId: e.characterId } : {}),
        speaker,
        ...(e.icon !== undefined ? { icon: e.icon } : {}),
        ...(e.emotion ? { emotion: e.emotion } : {}),
        content: e.content,
        ast: cached.ast,
        renderedHtml: cached.renderedHtml,
        ...(Object.keys(locks).length > 0 ? { locks } : {}),
        ...(staging ? { staging } : {}),
        ...(e.replyTo ? { replyTo: e.replyTo } : {}),
        attachments: e.attachments,
        deleted: false,
        edited: e.edited,
      };
      continue;
    }

    // Placeholder entry; filled after batch evaluation below
    resolved[i] = {
      head: e.head,
      seq: e.seq,
      timestamp: e.timestamp,
      entropy: e.entropy,
      userId: e.userId,
      ...(e.characterId ? { characterId: e.characterId } : {}),
      speaker,
      ...(e.icon !== undefined ? { icon: e.icon } : {}),
      ...(e.emotion ? { emotion: e.emotion } : {}),
      content: e.content,
      ast: [{ type: 'Text', text: e.content }],
      renderedHtml: '',
      ...(Object.keys(locks).length > 0 ? { locks } : {}),
      ...(e.staging ? { staging: e.staging } : {}),
      ...(e.replyTo ? { replyTo: e.replyTo } : {}),
      attachments: e.attachments,
      deleted: false,
      edited: e.edited,
    };

    if (jargonScripts.length > 0 && e.content.length > 0) {
      pendingEvals.push({
        msgIndex: i,
        head: e.head,
        fingerprint: msgFp,
        content: e.content,
        jargonInput: {
          input: e.content,
          entropy: e.entropy,
          speaker_state_prefix: speakerChar?.manifestId,
          scene_state_prefix: msgScene?.manifestId,
          world: worldProj.world,
          denied_keys: worldProj.deniedKeys,
          denied_prefixes: worldProj.deniedPrefixes,
        },
      });
    } else {
      const ast: GenerastNode[] = [{ type: 'Text', text: e.content }];
      const renderedHtml = renderGenerastNodesSync(ast);
      resolved[i].ast = ast;
      resolved[i].renderedHtml = renderedHtml;
      nextEvalCache.set(e.head, {
        fingerprint: msgFp,
        ast,
        jargonAttrs: {},
        renderedHtml,
      });
    }
  }

  if (pendingEvals.length > 0) {
    let batchResults;
    try {
      batchResults = await executeJargonBatch(
        jargonScripts,
        pendingEvals.map((p) => p.jargonInput),
      );
    } catch {
      batchResults = pendingEvals.map((p) => ({
        ok: false,
        ast: [{ type: 'Text' as const, text: p.content }],
        deltas: {},
        attributes: {},
      }));
    }

    for (let idx = 0; idx < pendingEvals.length; idx += 1) {
      const pending = pendingEvals[idx];
      const out = batchResults[idx];
      const ast: GenerastNode[] =
        out && out.ok && Array.isArray(out.ast)
          ? out.ast
          : [{ type: 'Text', text: pending.content }];
      const jargonAttrs: Record<string, unknown> =
        out && out.ok && out.attributes ? out.attributes : {};
      const renderedHtml = renderGenerastNodesSync(ast);

      const msg = resolved[pending.msgIndex];
      msg.ast = ast;
      msg.renderedHtml = renderedHtml;
      if (!msg.staging && typeof jargonAttrs['staging.diceroll'] === 'string') {
        msg.staging = jargonAttrs['staging.diceroll'] as string;
      }

      nextEvalCache.set(pending.head, {
        fingerprint: pending.fingerprint,
        ast,
        jargonAttrs,
        renderedHtml,
      });
    }
  }

  entry.evalCache = nextEvalCache;
  return resolved;
}
