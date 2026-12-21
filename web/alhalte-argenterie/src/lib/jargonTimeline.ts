import type { AlhalteApi } from './api';
import {
  executeJargonBatch,
  loadJargonPipeline,
  type JargonExecuteInput,
  type JargonScript,
} from './jargon';
import {
  initOrfevreWasm,
  renderGenerastNodesSync,
  resolveOverwrapTimelineSync,
  type ResolvedOverwrapMessage,
} from './orfevre';
import {
  PERM_OWNERSHIP,
  evalCAuth,
  formatManifestId,
  parseAddress64,
  type PostmaskTable,
} from './roomAuth';
import { parseStateLeaf } from './roomParsers';
import type {
  CatchupMessageItem,
  CharacterView,
  ChatMessage,
  GenerastNode,
  ParsedManifest,
  SceneView,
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
  /** Incremental OverwrapMap cache (appended in O(Δ) when new items contain no edit/delete/insert). */
  overwrapped?: ResolvedOverwrapMessage[];
  lastOverwrapSeq?: number;
  /** Incremental per-head Jargon/HTML evaluation cache (`O(1)` for unchanged messages). */
  evalCache?: Map<string, ResolvedMessageCacheItem>;
}

/** External store dependencies required by {@link resolveChannelTimeline}. */
export interface JargonTimelineContext {
  roomId: string;
  api: Pick<AlhalteApi, 'getSnapshots' | 'download'>;
  manifests: ParsedManifest[];
  postmaskTable: PostmaskTable | undefined;
  isRoomOwner: boolean;
  characters: CharacterView[];
  scenes: SceneView[];
  activeScene: SceneView | undefined;
  snapshotCache: Map<string, Record<string, string>>;
  /** Current room Jargon `tin_id` pipeline (used only as fallback when a legacy message lacks `lock.extensions`). */
  activeJargonExtensions: readonly string[];
}

const OVERWRAP_OP_RE = /\bop\s*=\s*["'](?:edit|delete|insert)["']/;

/**
 * Maps Jargon-declared status/parameter keys (e.g. `me.status.HP.value`,
 * `me.status.HP.max`, `<charId>.parameter.SAN`, `me.status.*`) to canonical
 * state leaf keys stored in `argenterie.character.status`.
 */
export function resolveCharacterStatusSnapshotKeys(
  declaredKeys: string[],
  charManifestId: string,
  allStatusKeys: string[],
): string[] {
  const prefixChar = `${formatManifestId(charManifestId)}.`;
  const out = new Set<string>();

  for (const raw of declaredKeys) {
    const key = raw.startsWith('me.')
      ? raw.slice(3)
      : raw.startsWith(prefixChar)
        ? raw.slice(prefixChar.length)
        : raw;

    if (key === 'status.*' || key === '*') {
      for (const k of allStatusKeys) {
        if (key === '*' || k.startsWith('argenterie.status.')) out.add(k);
      }
    } else if (key === 'parameter.*') {
      for (const k of allStatusKeys) {
        if (k.startsWith('argenterie.parameter.')) out.add(k);
      }
    } else if (key.startsWith('status.')) {
      out.add(`argenterie.status.${key.slice('status.'.length)}`);
    } else if (key.startsWith('parameter.')) {
      out.add(`argenterie.parameter.${key.slice('parameter.'.length)}`);
    } else {
      out.add(key);
    }
  }

  return [...out].sort();
}

/**
 * Projects locked state snapshots into a Jargon `world` map along with
 * `deniedKeys` / `deniedPrefixes` in pure TS (zero WASM map copy overhead).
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

  const statusAddr = speakerChar?.statusStateAddr.toLowerCase();
  const secretAddr = speakerChar?.secretStateAddr.toLowerCase();

  for (const [addrHex, kv] of Object.entries(locks)) {
    const normAddr = addrHex.toLowerCase();
    const manifestHex = parseAddress64(normAddr).manifestId;
    const isCharStatus = statusAddr !== undefined && normAddr === statusAddr;
    const isCharSecret = secretAddr !== undefined && normAddr === secretAddr;

    for (const [k, rawVal] of Object.entries(kv)) {
      const parsedVal = parseStateLeaf(rawVal);
      const val = parsedVal !== undefined ? parsedVal : rawVal;
      world[`${normAddr}.${k}`] = val;

      if (isCharStatus) {
        if (k.startsWith('argenterie.status.')) {
          world[`${manifestHex}.status.${k.slice('argenterie.status.'.length)}`] = val;
        } else if (k.startsWith('argenterie.parameter.')) {
          world[`${manifestHex}.parameter.${k.slice('argenterie.parameter.'.length)}`] = val;
        } else {
          world[`${manifestHex}.status.${k}`] = val;
        }
      } else if (isCharSecret) {
        const clean = k.startsWith('secret.') ? k.slice('secret.'.length) : k;
        world[`${manifestHex}.secret.${clean}`] = val;
      } else {
        world[`${manifestHex}.${k}`] = val;
      }
    }
  }

  if (speakerChar && statusAddr && secretAddr) {
    const lockAddrs = new Set(Object.keys(locks).map((a) => a.toLowerCase()));
    if (!lockAddrs.has(secretAddr)) {
      deniedPrefixes.push(`${speakerChar.manifestId}.secret.`);
      deniedKeys.push(`${speakerChar.manifestId}.secret.pepper`);
    }
    const statusDenied =
      Boolean(deniedStateAddrs?.has(statusAddr)) ||
      (!speakerChar.canReadStatus && !lockAddrs.has(statusAddr));
    if (statusDenied) {
      deniedPrefixes.push(`${speakerChar.manifestId}.status.`);
      deniedPrefixes.push(`${speakerChar.manifestId}.parameter.`);
    }
  }

  return { world, deniedKeys, deniedPrefixes };
}

function fnv1aHex(str: string): string {
  let hash = 0x811c9dc5;
  for (let i = 0; i < str.length; i += 1) {
    hash ^= str.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0).toString(16).padStart(8, '0');
}

function fingerprintLocksWithoutWasm(
  locks: Record<string, Record<string, string>>,
  speakerChar: CharacterView | undefined,
  deniedStateAddrs: ReadonlySet<string>,
): string {
  const parts: string[] = [];
  for (const addr of Object.keys(locks).sort()) {
    const kv = locks[addr];
    const kvParts = Object.keys(kv)
      .sort()
      .map((k) => `${k}=${kv[k]}`);
    parts.push(`${addr}:{${kvParts.join(',')}}`);
  }
  if (speakerChar) {
    const statusAddr = speakerChar.statusStateAddr.toLowerCase();
    const secretAddr = speakerChar.secretStateAddr.toLowerCase();
    parts.push(
      `sp:${speakerChar.manifestId}:${speakerChar.canReadStatus ? 1 : 0}:${deniedStateAddrs.has(statusAddr) ? 1 : 0}:${deniedStateAddrs.has(secretAddr) ? 1 : 0}`,
    );
  }
  return fnv1aHex(parts.join(';'));
}

function resolveOverwrapIncremental(
  entry: ChannelCacheEntry,
  channelOwnerIds: string[],
  isRoomOwner: boolean,
): ResolvedOverwrapMessage[] {
  const prevOverwrapped = entry.overwrapped;
  const prevSeq = entry.lastOverwrapSeq ?? 0;

  if (prevOverwrapped && prevSeq > 0) {
    const deltaRaw: CatchupMessageItem[] = [];
    let hasMutationOp = false;
    let maxSeq = prevSeq;
    for (const item of entry.rawItems.values()) {
      if (item.seq > prevSeq) {
        deltaRaw.push(item);
        if (item.seq > maxSeq) maxSeq = item.seq;
        if (OVERWRAP_OP_RE.test(item.payload)) {
          hasMutationOp = true;
        }
      }
    }
    if (deltaRaw.length === 0) {
      return prevOverwrapped;
    }
    if (!hasMutationOp) {
      deltaRaw.sort((a, b) => a.seq - b.seq);
      const appended = resolveOverwrapTimelineSync(deltaRaw, channelOwnerIds, isRoomOwner);
      const merged = [...prevOverwrapped, ...appended];
      entry.overwrapped = merged;
      entry.lastOverwrapSeq = maxSeq;
      return merged;
    }
  }

  const sortedRaw = [...entry.rawItems.values()].sort((a, b) => a.seq - b.seq);
  const full = resolveOverwrapTimelineSync(sortedRaw, channelOwnerIds, isRoomOwner);
  entry.overwrapped = full;
  entry.lastOverwrapSeq = sortedRaw.length > 0 ? sortedRaw[sortedRaw.length - 1].seq : 0;
  return full;
}

/**
 * Resolves a channel's raw catchup messages into an ordered {@link ChatMessage} timeline:
 * 1. Incrementally applies `OverwrapMap` (`O(Δ)` for append-only messages, full rebuild on Edit/Delete/Insert).
 * 2. Parallel-fetches missing lock snapshots.
 * 3. Reuses cached Jargon/HTML evaluations WITHOUT invoking WASM (`buildWorldFromLocks`) on cache hit.
 * 4. Evaluates only uncached messages grouped by their locked `extensions` `tin_id` pipeline via `executeJargonBatch`.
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

  // 1. Incremental OverwrapMap resolution in Rust (`carte::resolve_overwrap_timeline`)
  const overwrapped = resolveOverwrapIncremental(entry, channelOwnerIds, ctx.isRoomOwner);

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

  // 3. Incremental cache check (zero WASM calls on hit) + per-pipeline batch grouping on miss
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
  const pendingByPipeline = new Map<string, { extTins: string[]; items: PendingEval[] }>();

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
    // Canonical locked speaker name (never falls back to live character/profile state)
    const speaker = e.speaker?.trim() || 'Anonymous';
    const effectiveExtensions =
      e.extensions !== undefined ? e.extensions : [...ctx.activeJargonExtensions];
    const pipelineKey = effectiveExtensions.join(',');

    const msgFp = `${pipelineKey}|${e.entropy}|${speakerChar?.manifestId ?? ''}|${msgScene?.manifestId ?? ''}|${fnv1aHex(e.content)}|${e.content.length}|${fingerprintLocksWithoutWasm(locks, speakerChar, deniedSnapshotAddrs)}`;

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
        ...(e.picture !== undefined ? { picture: e.picture } : {}),
        ...(e.emotion ? { emotion: e.emotion } : {}),
        content: e.content,
        ast: cached.ast,
        renderedHtml: cached.renderedHtml,
        ...(Object.keys(locks).length > 0 ? { locks } : {}),
        ...(e.extensions !== undefined ? { extensions: e.extensions } : {}),
        ...(staging ? { staging } : {}),
        ...(e.replyTo ? { replyTo: e.replyTo } : {}),
        attachments: e.attachments,
        deleted: false,
        edited: e.edited,
      };
      continue;
    }

    resolved[i] = {
      head: e.head,
      seq: e.seq,
      timestamp: e.timestamp,
      entropy: e.entropy,
      userId: e.userId,
      ...(e.characterId ? { characterId: e.characterId } : {}),
      speaker,
      ...(e.icon !== undefined ? { icon: e.icon } : {}),
      ...(e.picture !== undefined ? { picture: e.picture } : {}),
      ...(e.emotion ? { emotion: e.emotion } : {}),
      content: e.content,
      ast: [{ type: 'Text', text: e.content }],
      renderedHtml: '',
      ...(Object.keys(locks).length > 0 ? { locks } : {}),
      ...(e.extensions !== undefined ? { extensions: e.extensions } : {}),
      ...(e.staging ? { staging: e.staging } : {}),
      ...(e.replyTo ? { replyTo: e.replyTo } : {}),
      attachments: e.attachments,
      deleted: false,
      edited: e.edited,
    };

    if (effectiveExtensions.length > 0 && e.content.length > 0) {
      // Cache miss only: project locks into Jargon world via WASM
      const worldProj = buildWorldFromLocks(locks, speakerChar, deniedSnapshotAddrs);
      let group = pendingByPipeline.get(pipelineKey);
      if (!group) {
        group = { extTins: effectiveExtensions, items: [] };
        pendingByPipeline.set(pipelineKey, group);
      }
      group.items.push({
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
          writable_prefixes: speakerChar ? [`${speakerChar.manifestId}.status.`] : [],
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

  for (const { extTins, items } of pendingByPipeline.values()) {
    let scripts: JargonScript[];
    try {
      scripts = await loadJargonPipeline(extTins, ctx.api);
    } catch {
      scripts = [];
    }

    let batchResults: Array<{
      ok: boolean;
      ast: GenerastNode[];
      deltas: Record<string, unknown>;
      attributes: Record<string, unknown>;
      error?: string;
    }>;
    if (scripts.length > 0) {
      try {
        batchResults = await executeJargonBatch(
          scripts,
          items.map((p) => p.jargonInput),
        );
      } catch (err) {
        console.warn('[Alhalte] Jargon batch execution failed:', err);
        batchResults = items.map((p) => ({
          ok: false,
          ast: [{ type: 'Text' as const, text: p.content }],
          deltas: {},
          attributes: {},
        }));
      }
    } else {
      batchResults = items.map((p) => ({
        ok: true,
        ast: [{ type: 'Text' as const, text: p.content }],
        deltas: {},
        attributes: {},
      }));
    }

    for (let idx = 0; idx < items.length; idx += 1) {
      const pending = items[idx];
      const out = batchResults[idx];
      if (out && !out.ok && out.error) {
        console.warn(`[Alhalte] Jargon error on message ${pending.head}:`, out.error);
      }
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
