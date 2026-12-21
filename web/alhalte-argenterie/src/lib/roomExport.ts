import logContentCss from '../styles/log-content.css?raw';
import type { AlhalteApi } from './api';
import {
  buildStandaloneHtmlWithIcons,
  type HtmlExportWorkerRequest,
  type HtmlExportWorkerResponse,
  type RawExportIconPayload,
} from './exportHtml.worker';
import { collectActiveMaterialYouTokens } from './materialYou';
import {
  type ExportMessageTomlInput,
  type ExportedHtmlMessageInput,
  type ExportedHtmlSceneInput,
  type ExportedHtmlTabInput,
  type StandaloneHtmlExportRequest,
  exportSceneTomlSync,
  initOrfevreWasm,
  serializeMessageTomlSync,
} from './orfevre';
import { isDirectAssetUrl, isTinHex } from './resolvers';
import { ROOT_MANIFEST_ID, formatManifestId } from './roomAuth';
import type { ChatMessage, LogTabRef, SceneView } from './types';

export type ExportLogOptions =
  | { scope?: 'scene'; sceneManifestId?: string; format?: 'html' | 'toml' }
  | { scope: 'room'; sceneManifestId?: string; format?: 'html' };

export interface RoomExportContext {
  roomId: string;
  roomName: string;
  api: AlhalteApi;
  scenes: SceneView[];
  activeScene: SceneView | undefined;
  globalTabs: LogTabRef[];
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

let htmlWorker: Worker | null = null;
let htmlWorkerSeq = 0;

function runStandaloneHtmlBuild(
  request: StandaloneHtmlExportRequest,
  rawIcons: Record<string, RawExportIconPayload>,
): Promise<string> {
  const canUseWorker =
    typeof Worker !== 'undefined' &&
    typeof window !== 'undefined' &&
    typeof document !== 'undefined';

  if (!canUseWorker) {
    return buildStandaloneHtmlWithIcons(request, rawIcons);
  }

  return new Promise<string>((resolve, reject) => {
    try {
      if (!htmlWorker) {
        htmlWorker = new Worker(new URL('./exportHtml.worker.ts', import.meta.url), {
          type: 'module',
        });
      }
      const worker = htmlWorker;
      const id = ++htmlWorkerSeq;

      const onMessage = (ev: MessageEvent<HtmlExportWorkerResponse>) => {
        if (ev.data.id !== id) return;
        cleanup();
        if (ev.data.ok && ev.data.htmlBytes) {
          resolve(new TextDecoder().decode(ev.data.htmlBytes));
        } else {
          reject(new Error(ev.data.error ?? 'HTML export worker failed'));
        }
      };

      const onError = (err: ErrorEvent) => {
        cleanup();
        htmlWorker?.terminate();
        htmlWorker = null;
        reject(new Error(err.message || 'HTML export worker error'));
      };

      const cleanup = () => {
        worker.removeEventListener('message', onMessage);
        worker.removeEventListener('error', onError);
      };

      worker.addEventListener('message', onMessage);
      worker.addEventListener('error', onError);

      const transfer: Transferable[] = [];
      for (const entry of Object.values(rawIcons)) {
        if (entry.bytes && entry.bytes.byteOffset === 0 && entry.bytes.byteLength === entry.bytes.buffer.byteLength) {
          transfer.push(entry.bytes.buffer);
        }
      }
      const msg: HtmlExportWorkerRequest = { id, request, rawIcons };
      worker.postMessage(msg, transfer);
    } catch {
      // Fallback inline if Worker construction is restricted by CSP/test environment
      void buildStandaloneHtmlWithIcons(request, rawIcons).then(resolve, reject);
    }
  });
}

function formatExportTimestamp(ts: number): string {
  if (!Number.isFinite(ts) || ts <= 0) return '';
  const ms = ts < 1e12 ? ts * 1000 : ts;
  return exportTimeFormatter.format(new Date(ms));
}

function toExportMessageTomlInput(m: ChatMessage): ExportMessageTomlInput {
  return {
    head: m.head,
    timestamp: m.timestamp,
    entropy: m.entropy,
    userId: m.userId || ZERO_UID,
    speaker: m.speaker,
    content: m.content,
    ...(m.icon !== undefined ? { icon: m.icon } : {}),
    ...(m.picture !== undefined ? { picture: m.picture } : {}),
    ...(m.emotion ? { emotion: m.emotion } : {}),
    ...(m.replyTo ? { replyTo: m.replyTo } : {}),
    ...(m.attachments.length > 0 ? { attachments: m.attachments } : {}),
    ...(m.staging ? { staging: m.staging } : {}),
    ...(m.locks && Object.keys(m.locks).length > 0 ? { locks: m.locks } : {}),
    ...(m.extensions !== undefined ? { extensions: m.extensions } : {}),
  };
}

/**
 * Serializes a single resolved message into a canonical `[message]` TOML block
 * via `orfevre::emporter::serialize_message_toml`.
 */
export function serializeMessageToml(m: ChatMessage): string {
  return serializeMessageTomlSync(toExportMessageTomlInput(m));
}

/**
 * Fetches raw icon bytes once per unique `tin_id` / URL so Base64 encoding and
 * standalone HTML generation can run off the main thread in `exportHtml.worker.ts`.
 */
function createRawIconCollector(api: AlhalteApi) {
  const idByKey = new Map<string, string>();
  const tasks = new Map<string, Promise<RawExportIconPayload>>();

  const register = (rawIconRef: string | undefined): string | undefined => {
    const key = rawIconRef?.trim();
    if (!key) return undefined;
    const existing = idByKey.get(key);
    if (existing) return existing;

    const iconId = `i${idByKey.size}`;
    idByKey.set(key, iconId);

    const task = (async (): Promise<RawExportIconPayload> => {
      if (key.startsWith('data:image/')) {
        return { fallbackUrl: key };
      }
      try {
        if (isTinHex(key) && typeof api.download === 'function') {
          const bytes = await api.download(key.toLowerCase());
          if (bytes.length > 0) {
            return { bytes: new Uint8Array(bytes) };
          }
        } else if (isDirectAssetUrl(key) && typeof fetch === 'function') {
          const res = await fetch(key, { credentials: 'include' });
          if (res.ok) {
            const bytes = new Uint8Array(await res.arrayBuffer());
            if (bytes.length > 0) {
              return { bytes, headerType: res.headers.get('content-type') ?? undefined };
            }
          }
          return { fallbackUrl: key };
        }
      } catch {
        // Ignore download errors in offline/mocked contexts
      }
      return isDirectAssetUrl(key) ? { fallbackUrl: key } : {};
    })();

    tasks.set(iconId, task);
    return iconId;
  };

  const resolveAll = async (): Promise<Record<string, RawExportIconPayload>> => {
    const entries = await Promise.all(
      [...tasks.entries()].map(async ([iconId, task]) => [iconId, await task] as const),
    );
    return Object.fromEntries(entries);
  };

  return { register, resolveAll };
}

/** Exports a single scene's readable local + global tabs as canonical `[scene]` TOML via `orfevre`. */
export async function exportSceneTomlLog(
  ctx: RoomExportContext,
  sceneManifestId?: string,
): Promise<{ filename: string; mimeType: string; content: string }> {
  await initOrfevreWasm();

  const targetSceneId = sceneManifestId
    ? formatManifestId(sceneManifestId)
    : ctx.activeScene?.manifestId ?? ROOT_MANIFEST_ID;
  const scene = ctx.scenes.find((s) => s.manifestId === targetSceneId) ?? ctx.activeScene;
  if (!scene) throw new Error(`Scene ${targetSceneId} not found`);

  const tabs = [
    ...scene.localTabs.filter((t) => t.canRead),
    ...ctx.globalTabs.filter((t) => t.canRead),
  ];

  let firstTs = Number.MAX_SAFE_INTEGER;
  const tomlTabs = [];
  for (const tab of tabs) {
    const msgs = (await ctx.catchupChannel(tab.addrHex)).filter((m) => !m.deleted);
    for (const m of msgs) {
      if (m.timestamp < firstTs) firstTs = m.timestamp;
    }
    tomlTabs.push({
      name: tab.name,
      messages: msgs.map(toExportMessageTomlInput),
    });
  }

  const exportBaseName = scene.name || (scene.isLobby ? ctx.roomName : scene.manifestId);
  const content = exportSceneTomlSync({
    manifestId: scene.manifestId,
    name: scene.name,
    parents: scene.parents,
    firstMessageTimestamp: firstTs === Number.MAX_SAFE_INTEGER ? 0 : firstTs,
    tabs: tomlTabs,
  });

  return {
    filename: `${exportBaseName}.toml`,
    mimeType: 'application/toml',
    content,
  };
}

/**
 * Exports a single scene or entire room as standalone Argenterie-styled HTML.
 * Base64 icon baking and `orfevre::emporter` HTML generation execute inside a
 * dedicated Web Worker in browsers to keep the main thread responsive.
 */
export async function exportStandaloneHtmlLog(
  ctx: RoomExportContext,
  options: { scope?: 'scene' | 'room'; sceneManifestId?: string } = {},
): Promise<{ filename: string; mimeType: string; content: string }> {
  const scope = options.scope ?? 'scene';
  const targetSceneId = options.sceneManifestId
    ? formatManifestId(options.sceneManifestId)
    : ctx.activeScene?.manifestId ?? ROOT_MANIFEST_ID;

  const iconCollector = createRawIconCollector(ctx.api);

  const collectTabHtml = async (
    tab: LogTabRef,
  ): Promise<{ tab: ExportedHtmlTabInput; firstTs: number }> => {
    const msgs = (await ctx.catchupChannel(tab.addrHex)).filter((m) => !m.deleted);
    let firstTs = Number.MAX_SAFE_INTEGER;
    const messages: ExportedHtmlMessageInput[] = msgs.map((m) => {
      if (m.timestamp < firstTs) firstTs = m.timestamp;
      // Canonical locked icon only (no legacy character/profile fallback)
      const iconId = iconCollector.register(m.icon);
      return {
        speaker: m.speaker || 'Anonymous',
        ...(m.emotion ? { emotion: m.emotion } : {}),
        timeText: formatExportTimestamp(m.timestamp),
        edited: m.edited,
        ...(iconId ? { iconId } : {}),
        ...(m.renderedHtml ? { bodyHtml: m.renderedHtml } : {}),
        ...(m.ast.length > 0 ? { ast: m.ast } : {}),
        content: m.content,
      };
    });
    return {
      tab: { id: `tab-${tab.addrHex}`, name: tab.name, messages },
      firstTs,
    };
  };

  const collectSceneHtml = async (scene: SceneView): Promise<ExportedHtmlSceneInput> => {
    const readableLocalTabs = scene.localTabs.filter((t) => t.canRead);
    const tabResults = await Promise.all(readableLocalTabs.map(collectTabHtml));
    let firstTs = Number.MAX_SAFE_INTEGER;
    const localTabs: ExportedHtmlTabInput[] = [];
    for (const res of tabResults) {
      if (res.firstTs < firstTs) firstTs = res.firstTs;
      localTabs.push(res.tab);
    }
    return {
      manifestId: scene.manifestId,
      name: scene.name,
      parents: scene.parents,
      firstMessageTimestamp: firstTs === Number.MAX_SAFE_INTEGER ? 0 : firstTs,
      localTabs,
    };
  };

  const collectGlobalHtmlTabs = async (): Promise<ExportedHtmlTabInput[]> => {
    const readableGlobals = ctx.globalTabs.filter((t) => t.canRead);
    const results = await Promise.all(readableGlobals.map(collectTabHtml));
    return results.map((r) => r.tab);
  };

  const themeTokens = collectActiveMaterialYouTokens();

  if (scope === 'room') {
    const [htmlScenes, globalHtmlTabs] = await Promise.all([
      Promise.all(ctx.scenes.map(collectSceneHtml)),
      collectGlobalHtmlTabs(),
    ]);
    const rawIcons = await iconCollector.resolveAll();
    const initialScene =
      htmlScenes.find((s) => s.manifestId === ROOT_MANIFEST_ID) ?? htmlScenes[0];
    const initialSceneId = initialScene?.manifestId ?? ROOT_MANIFEST_ID;
    const initialSceneTitle = initialScene?.name.trim() || ctx.roomName || 'ログ';
    const initialTabId = initialScene?.localTabs[0]?.id ?? globalHtmlTabs[0]?.id ?? '';

    const html = await runStandaloneHtmlBuild(
      {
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
      },
      rawIcons,
    );
    return {
      filename: `${ctx.roomName}-room.html`,
      mimeType: 'text/html',
      content: html,
    };
  }

  const scene = ctx.scenes.find((s) => s.manifestId === targetSceneId) ?? ctx.activeScene;
  if (!scene) throw new Error(`Scene ${targetSceneId} not found`);

  const [htmlScene, globalHtmlTabs] = await Promise.all([
    collectSceneHtml(scene),
    collectGlobalHtmlTabs(),
  ]);
  const rawIcons = await iconCollector.resolveAll();

  const exportBaseName = scene.name || (scene.isLobby ? ctx.roomName : scene.manifestId);
  const initialSceneTitle =
    scene.name.trim() || (scene.isLobby ? ctx.roomName : 'ログ') || 'ログ';
  const initialTabId = htmlScene.localTabs[0]?.id ?? globalHtmlTabs[0]?.id ?? '';

  const html = await runStandaloneHtmlBuild(
    {
      pageTitle: exportBaseName,
      initialSceneTitle,
      initialSceneId: htmlScene.manifestId,
      initialTabId,
      fallbackTitle: ctx.roomName || 'ログ',
      includeMetro: false,
      themeTokens,
      logContentCss,
      scenes: [htmlScene],
      globalTabs: globalHtmlTabs,
    },
    rawIcons,
  );

  return {
    filename: `${exportBaseName}.html`,
    mimeType: 'text/html',
    content: html,
  };
}

/** Dispatches to {@link exportSceneTomlLog} or {@link exportStandaloneHtmlLog}. */
export async function exportRoomOrSceneLog(
  ctx: RoomExportContext,
  options: ExportLogOptions = {},
): Promise<{ filename: string; mimeType: string; content: string }> {
  if (options.format === 'toml') {
    return exportSceneTomlLog(ctx, options.sceneManifestId);
  }
  return exportStandaloneHtmlLog(ctx, {
    scope: options.scope ?? 'scene',
    sceneManifestId: options.sceneManifestId,
  });
}
