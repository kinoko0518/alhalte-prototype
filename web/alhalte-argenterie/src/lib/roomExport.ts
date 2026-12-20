import { stringify as stringifyToml } from 'smol-toml';
import logContentCss from '../styles/log-content.css?raw';
import type { AlhalteApi } from './api';
import { collectActiveMaterialYouTokens } from './materialYou';
import {
  type ExportedHtmlMessageInput,
  type ExportedHtmlSceneInput,
  type ExportedHtmlTabInput,
  exportStandaloneHtmlSync,
  initOrfevreWasm,
  serializeMessageTomlSync,
} from './orfevre';
import { resolveAssetUrl, resolveCharacterIconUrl } from './resolvers';
import { ROOT_MANIFEST_ID, formatManifestId } from './roomAuth';
import { getScenePieceCharacterIds } from './roomParsers';
import type { CharacterView, ChatMessage, LogTabRef, SceneView } from './types';

export interface ExportLogOptions {
  scope?: 'scene' | 'room';
  sceneManifestId?: string;
  format?: 'html' | 'toml';
}

export interface RoomExportContext {
  roomId: string;
  roomName: string;
  api: AlhalteApi;
  scenes: SceneView[];
  activeScene: SceneView | undefined;
  globalTabs: LogTabRef[];
  characters: CharacterView[];
  catchupChannel: (addrHex: string) => Promise<ChatMessage[]>;
}

const ZERO_UID = '00000000000000000000000000000000';

const exportTimeFormatter = new Intl.DateTimeFormat('ja-JP', {
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
});

function isSafeImageUrl(url: string): boolean {
  const trimmed = url.trim();
  if (!trimmed) return false;
  const lower = trimmed.toLowerCase();
  return (
    lower.startsWith('https://') ||
    lower.startsWith('http://') ||
    lower.startsWith('data:image/png;') ||
    lower.startsWith('data:image/jpeg;') ||
    lower.startsWith('data:image/webp;') ||
    lower.startsWith('data:image/gif;') ||
    lower.startsWith('data:image/avif;') ||
    lower.startsWith('data:image/svg+xml;') ||
    (lower.startsWith('/') && !lower.startsWith('//'))
  );
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = '';
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

function sniffImageMime(bytes: Uint8Array, headerType?: string | null): string {
  if (
    bytes.length >= 8 &&
    bytes[0] === 0x89 &&
    bytes[1] === 0x50 &&
    bytes[2] === 0x4e &&
    bytes[3] === 0x47
  ) {
    return 'image/png';
  }
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return 'image/jpeg';
  }
  if (
    bytes.length >= 12 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50
  ) {
    return 'image/webp';
  }
  if (
    bytes.length >= 6 &&
    bytes[0] === 0x47 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x38
  ) {
    return 'image/gif';
  }
  if (
    bytes.length >= 12 &&
    bytes[4] === 0x66 &&
    bytes[5] === 0x74 &&
    bytes[6] === 0x79 &&
    bytes[7] === 0x70 &&
    bytes[8] === 0x61 &&
    bytes[9] === 0x76 &&
    bytes[10] === 0x69 &&
    bytes[11] === 0x66
  ) {
    return 'image/avif';
  }
  const cleanHeader = headerType?.split(';')[0]?.trim().toLowerCase() ?? '';
  return cleanHeader.startsWith('image/') ? cleanHeader : 'image/png';
}

function extractTinHexFromUrl(url: string): string | null {
  const m = /\/cellar\/([0-9a-f]{64})\/download(?:$|\?)/i.exec(url);
  return m ? m[1].toLowerCase() : null;
}

/**
 * Resolves and statically bakes an icon URL into a Base64 `data:image/...` URI
 * so exported standalone HTML displays all icons offline without external requests.
 */
function createIconBaker(api: AlhalteApi) {
  const cache = new Map<string, Promise<string>>();

  return (url: string): Promise<string> => {
    const trimmed = url.trim();
    if (!trimmed) return Promise.resolve('');
    if (trimmed.startsWith('data:image/')) return Promise.resolve(trimmed);

    const existing = cache.get(trimmed);
    if (existing) return existing;

    const task = (async () => {
      try {
        const tinHex = extractTinHexFromUrl(trimmed);
        if (tinHex && typeof api.download === 'function') {
          const bytes = await api.download(tinHex);
          if (bytes.length > 0) {
            const mime = sniffImageMime(bytes);
            return `data:${mime};base64,${bytesToBase64(bytes)}`;
          }
        }
        if (typeof fetch === 'function') {
          const res = await fetch(trimmed, { credentials: 'include' });
          if (res.ok) {
            const bytes = new Uint8Array(await res.arrayBuffer());
            if (bytes.length > 0) {
              const mime = sniffImageMime(bytes, res.headers.get('content-type'));
              return `data:${mime};base64,${bytesToBase64(bytes)}`;
            }
          }
        }
      } catch {
        // Fallback to original URL if fetch is unavailable in offline/mocked contexts
      }
      return isSafeImageUrl(trimmed) ? trimmed : '';
    })();

    cache.set(trimmed, task);
    return task;
  };
}

function formatExportTimestamp(ts: number): string {
  if (!Number.isFinite(ts) || ts <= 0) return '';
  const ms = ts < 1e12 ? ts * 1000 : ts;
  return exportTimeFormatter.format(new Date(ms));
}

function toResolvedMessageTomlEntry(m: ChatMessage): Record<string, unknown> {
  const entry: Record<string, unknown> = {
    head: m.head,
    timestamp: m.timestamp,
    entropy: m.entropy,
    user_id: m.userId || ZERO_UID,
    speaker: m.speaker,
    content: m.content,
  };
  if (m.icon !== undefined) entry.icon = m.icon;
  if (m.emotion) entry.emotion = m.emotion;
  if (m.replyTo) entry.reply_to = m.replyTo;
  if (m.attachments.length > 0) entry.attachments = m.attachments;
  if (m.staging) entry.staging = m.staging;
  if (m.locks && Object.keys(m.locks).length > 0) entry.lock = m.locks;
  return entry;
}

/**
 * Serializes a single resolved message into a canonical `[message]` TOML block
 * via `orfevre::emporter::serialize_message_toml`.
 */
export function serializeMessageToml(m: ChatMessage): string {
  return serializeMessageTomlSync({
    head: m.head,
    timestamp: m.timestamp,
    entropy: m.entropy,
    userId: m.userId || ZERO_UID,
    speaker: m.speaker,
    content: m.content,
    ...(m.icon !== undefined ? { icon: m.icon } : {}),
    ...(m.emotion ? { emotion: m.emotion } : {}),
    ...(m.replyTo ? { replyTo: m.replyTo } : {}),
    ...(m.attachments.length > 0 ? { attachments: m.attachments } : {}),
    ...(m.staging ? { staging: m.staging } : {}),
    ...(m.locks && Object.keys(m.locks).length > 0 ? { locks: m.locks } : {}),
  });
}

/**
 * Exports a single scene or entire room as standalone Argenterie-styled HTML
 * (rendered by `orfevre::emporter::export_standalone_html` with Base64-baked icons
 * and active Material You theme tokens) or resolved-message TOML.
 */
export async function exportRoomOrSceneLog(
  ctx: RoomExportContext,
  options: ExportLogOptions = {},
): Promise<{ filename: string; mimeType: string; content: string }> {
  await initOrfevreWasm();

  const scope = options.scope ?? 'scene';
  const format = options.format ?? 'html';
  const targetSceneId = options.sceneManifestId
    ? formatManifestId(options.sceneManifestId)
    : ctx.activeScene?.manifestId ?? ROOT_MANIFEST_ID;

  const bakeIcon = createIconBaker(ctx.api);
  const iconTable: Record<string, string> = {};
  const iconIdByUrl = new Map<string, string>();
  const registerIcon = (bakedUrl: string): string | undefined => {
    if (!bakedUrl) return undefined;
    const existing = iconIdByUrl.get(bakedUrl);
    if (existing) return existing;
    const id = `i${iconIdByUrl.size}`;
    iconIdByUrl.set(bakedUrl, id);
    iconTable[id] = bakedUrl;
    return id;
  };

  const renderTabMessages = async (
    tab: LogTabRef,
    sceneCharSet: ReadonlySet<string>,
  ): Promise<{ messages: ExportedHtmlMessageInput[]; firstTs: number }> => {
    const msgs = (await ctx.catchupChannel(tab.addrHex)).filter((m) => !m.deleted);
    let firstTs = Number.MAX_SAFE_INTEGER;
    const renderedMessages: ExportedHtmlMessageInput[] = [];
    for (const m of msgs) {
      if (m.timestamp < firstTs) firstTs = m.timestamp;
      const matchedChar =
        (m.characterId ? ctx.characters.find((c) => c.manifestId === m.characterId) : undefined) ??
        ctx.characters.find((c) => sceneCharSet.has(c.manifestId) && c.name === m.speaker) ??
        ctx.characters.find((c) => c.name === m.speaker);
      const rawIconUrl =
        m.icon !== undefined
          ? m.icon
            ? resolveAssetUrl(m.icon, ctx.api)
            : ''
          : matchedChar
            ? resolveCharacterIconUrl(matchedChar, ctx.api)
            : '';
      const bakedIconUrl = rawIconUrl ? await bakeIcon(rawIconUrl) : '';
      const iconId = registerIcon(bakedIconUrl);
      renderedMessages.push({
        speaker: m.speaker,
        ...(m.emotion ? { emotion: m.emotion } : {}),
        timeText: formatExportTimestamp(m.timestamp),
        edited: m.edited,
        ...(iconId ? { iconId } : {}),
        ...(m.renderedHtml ? { bodyHtml: m.renderedHtml } : {}),
        ...(m.ast.length > 0 ? { ast: m.ast } : {}),
        content: m.content,
      });
    }
    return { messages: renderedMessages, firstTs };
  };

  const collectScene = async (scene: SceneView) => {
    const sceneCharSet = new Set(getScenePieceCharacterIds(scene));
    const readableLocalTabs = scene.localTabs.filter((t) => t.canRead);
    const localHtmlTabs: ExportedHtmlTabInput[] = [];
    const tomlTabs: Array<{ name: string; messages: Record<string, unknown>[] }> = [];
    let firstTs = Number.MAX_SAFE_INTEGER;

    if (format === 'toml') {
      const tabs = [...readableLocalTabs, ...ctx.globalTabs.filter((t) => t.canRead)];
      for (const tab of tabs) {
        const msgs = (await ctx.catchupChannel(tab.addrHex)).filter((m) => !m.deleted);
        for (const m of msgs) {
          if (m.timestamp < firstTs) firstTs = m.timestamp;
        }
        tomlTabs.push({
          name: tab.name,
          messages: msgs.map(toResolvedMessageTomlEntry),
        });
      }
    } else {
      for (const tab of readableLocalTabs) {
        const res = await renderTabMessages(tab, sceneCharSet);
        if (res.firstTs < firstTs) firstTs = res.firstTs;
        localHtmlTabs.push({
          id: `tab-${tab.addrHex}`,
          name: tab.name,
          messages: res.messages,
        });
      }
    }

    const firstMessageTimestamp = firstTs === Number.MAX_SAFE_INTEGER ? 0 : firstTs;
    const htmlScene: ExportedHtmlSceneInput = {
      manifestId: scene.manifestId,
      name: scene.name,
      parents: scene.parents,
      firstMessageTimestamp,
      localTabs: localHtmlTabs,
    };
    const tomlScene = {
      manifest_id: scene.manifestId,
      name: scene.name,
      parents: scene.parents,
      first_message_timestamp: firstMessageTimestamp,
      tabs: tomlTabs,
    };
    return { htmlScene, tomlScene };
  };

  const collectGlobalHtmlTabs = async (): Promise<ExportedHtmlTabInput[]> => {
    const emptyCharSet = new Set<string>();
    const readableGlobals = ctx.globalTabs.filter((t) => t.canRead);
    const out: ExportedHtmlTabInput[] = [];
    for (const tab of readableGlobals) {
      const res = await renderTabMessages(tab, emptyCharSet);
      out.push({
        id: `tab-${tab.addrHex}`,
        name: tab.name,
        messages: res.messages,
      });
    }
    return out;
  };

  const themeTokens = collectActiveMaterialYouTokens();

  if (scope === 'room') {
    const [collected, globalHtmlTabs] = await Promise.all([
      Promise.all(ctx.scenes.map(collectScene)),
      collectGlobalHtmlTabs(),
    ]);
    const htmlScenes = collected.map((c) => c.htmlScene);
    const initialScene =
      htmlScenes.find((s) => s.manifestId === ROOT_MANIFEST_ID) ?? htmlScenes[0];
    const initialSceneId = initialScene?.manifestId ?? ROOT_MANIFEST_ID;
    const initialSceneTitle = initialScene?.name.trim() || ctx.roomName || 'ログ';
    const initialTabId = initialScene?.localTabs[0]?.id ?? globalHtmlTabs[0]?.id ?? '';

    const html = exportStandaloneHtmlSync({
      pageTitle: ctx.roomName || 'Alhalte Log',
      initialSceneTitle,
      initialSceneId,
      initialTabId,
      fallbackTitle: ctx.roomName || 'ログ',
      includeMetro: true,
      themeTokens,
      logContentCss,
      scenes: htmlScenes,
      globalTabs: globalHtmlTabs,
      icons: iconTable,
    });
    return {
      filename: `${ctx.roomName}-room.html`,
      mimeType: 'text/html',
      content: html,
    };
  }

  const scene = ctx.scenes.find((s) => s.manifestId === targetSceneId) ?? ctx.activeScene;
  if (!scene) throw new Error(`Scene ${targetSceneId} not found`);
  const collected = await collectScene(scene);
  const exportBaseName = scene.name || (scene.isLobby ? ctx.roomName : scene.manifestId);
  if (format === 'toml') {
    return {
      filename: `${exportBaseName}.toml`,
      mimeType: 'application/toml',
      content: stringifyToml({ scene: collected.tomlScene }),
    };
  }

  const globalHtmlTabs = await collectGlobalHtmlTabs();
  const initialSceneTitle =
    scene.name.trim() || (scene.isLobby ? ctx.roomName : 'ログ') || 'ログ';
  const initialTabId = collected.htmlScene.localTabs[0]?.id ?? globalHtmlTabs[0]?.id ?? '';

  const html = exportStandaloneHtmlSync({
    pageTitle: exportBaseName,
    initialSceneTitle,
    initialSceneId: collected.htmlScene.manifestId,
    initialTabId,
    fallbackTitle: ctx.roomName || 'ログ',
    includeMetro: false,
    themeTokens,
    logContentCss,
    scenes: [collected.htmlScene],
    globalTabs: globalHtmlTabs,
    icons: iconTable,
  });
  return {
    filename: `${exportBaseName}.html`,
    mimeType: 'text/html',
    content: html,
  };
}
