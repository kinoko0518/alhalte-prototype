import { stringify as stringifyToml } from 'smol-toml';
import logContentCss from '../styles/log-content.css?raw';
import type { AlhalteApi } from './api';
import { collectActiveMaterialYouTokens } from './materialYou';
import { buildSceneMetroGraph, computeMetroGeometry } from './metroRender';
import { renderGenerastHtml, type MetroGraph } from './orfevre';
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

interface ExportedHtmlMessage {
  speaker: string;
  emotion?: string;
  timestamp: number;
  edited: boolean;
  iconUrl: string;
  bodyHtml: string;
}

interface ExportedHtmlTab {
  id: string;
  name: string;
  messages: ExportedHtmlMessage[];
}

interface ExportedHtmlScene {
  manifestId: string;
  name: string;
  parents: string[];
  firstMessageTimestamp: number;
  localTabs: ExportedHtmlTab[];
}

const ZERO_UID = '00000000000000000000000000000000';

const ACCOUNT_TREE_SVG =
  '<svg viewBox="0 -960 960 960" fill="currentColor" aria-hidden="true"><path d="M600-120v-120H440v-400h-80v120H80v-320h280v120h240v-120h280v320H600v-120h-80v320h80v-120h280v320H600ZM160-600h120v-160H160v160Zm520 0h120v-160H680v160Zm0 400h120v-160H680v160Z"/></svg>';

const ALHALTE_MARK_SYMBOL =
  '<svg style="display:none" aria-hidden="true"><defs><symbol id="alht-mark" viewBox="0 0 100 100"><path fill="currentColor" d="M50 7L14 91c-1 3 1 5 4 5h22c2 0 3-1 3-3V72c0-7 5-12 11-12s11 5 11 12v21c0 2 1 3 3 3h22c3 0 5-2 4-5L50 7z"/></symbol></defs></svg>';

const STANDALONE_JS = `(function(){
var titleEl=document.getElementById('alht-scene-title');
var metroBtn=document.getElementById('alht-metro-toggle');
var metroPop=document.getElementById('alht-metro-popover');
var tabBtns=Array.prototype.slice.call(document.querySelectorAll('[data-tab-target]'));
var tabPanels=Array.prototype.slice.call(document.querySelectorAll('[data-tab-panel]'));
var sceneTabGroups=Array.prototype.slice.call(document.querySelectorAll('[data-scene-tabs]'));
var sceneTriggers=Array.prototype.slice.call(document.querySelectorAll('[data-scene-target]'));

function setMetroOpen(open){
  if(!metroPop||!metroBtn)return;
  metroPop.classList.toggle('alht-hidden',!open);
  metroBtn.setAttribute('aria-expanded',open?'true':'false');
}

function selectTab(tabId){
  tabBtns.forEach(function(b){
    var active=b.getAttribute('data-tab-target')===tabId;
    b.classList.toggle('active',active);
    b.setAttribute('aria-pressed',active?'true':'false');
  });
  tabPanels.forEach(function(p){
    p.classList.toggle('alht-hidden',p.getAttribute('data-tab-panel')!==tabId);
  });
}

function selectScene(sceneId){
  var activeGroup=null;
  sceneTabGroups.forEach(function(g){
    var match=g.getAttribute('data-scene-tabs')===sceneId;
    g.classList.toggle('alht-hidden',!match);
    if(match)activeGroup=g;
  });
  if(titleEl){
    var row=document.querySelector('.alht-metro-row[data-scene-target="'+sceneId+'"]');
    var label=row?row.getAttribute('data-scene-title'):'';
    if(label)titleEl.textContent=label;
  }
  document.querySelectorAll('.alht-metro-row[data-scene-target]').forEach(function(r){
    var active=r.getAttribute('data-scene-target')===sceneId;
    r.classList.toggle('alht-metro-row-active',active);
    r.setAttribute('aria-selected',active?'true':'false');
  });
  document.querySelectorAll('.alht-metro-ring[data-scene-ring]').forEach(function(c){
    c.classList.toggle('alht-hidden',c.getAttribute('data-scene-ring')!==sceneId);
  });
  document.querySelectorAll('.alht-metro-dot[data-scene-dot]').forEach(function(c){
    var active=c.getAttribute('data-scene-dot')===sceneId;
    var color=c.getAttribute('data-lane-color')||'var(--np-color-primary)';
    c.setAttribute('r',active?'7':'5');
    c.setAttribute('fill',active?color:'var(--np-color-surface-container-highest)');
  });
  var firstBtn=activeGroup?activeGroup.querySelector('[data-tab-target]'):null;
  if(!firstBtn)firstBtn=document.querySelector('[data-global-tabs] [data-tab-target]');
  if(firstBtn)selectTab(firstBtn.getAttribute('data-tab-target'));
  setMetroOpen(false);
}

tabBtns.forEach(function(btn){
  btn.addEventListener('click',function(){
    selectTab(btn.getAttribute('data-tab-target'));
  });
});

sceneTriggers.forEach(function(el){
  el.addEventListener('click',function(e){
    e.stopPropagation();
    selectScene(el.getAttribute('data-scene-target'));
  });
});

if(metroBtn&&metroPop){
  metroBtn.addEventListener('click',function(e){
    e.stopPropagation();
    setMetroOpen(metroPop.classList.contains('alht-hidden'));
  });
  document.addEventListener('click',function(e){
    if(!metroPop.classList.contains('alht-hidden')&&!metroPop.contains(e.target)&&e.target!==metroBtn){
      setMetroOpen(false);
    }
  });
  document.addEventListener('keydown',function(e){
    if(e.key==='Escape')setMetroOpen(false);
  });
}
})();`;

const exportTimeFormatter = new Intl.DateTimeFormat('ja-JP', {
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
});

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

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
  if (cleanHeader.startsWith('image/')) {
    return cleanHeader;
  }
  return 'image/png';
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

function renderAvatarHtml(iconUrl: string): string {
  if (iconUrl && isSafeImageUrl(iconUrl)) {
    return `<div class="message-avatar" aria-hidden="true"><img src="${escapeHtml(iconUrl.trim())}" alt=""></div>`;
  }
  return '<div class="message-avatar" aria-hidden="true"><svg class="alht-avatar-mark" aria-hidden="true"><use href="#alht-mark"/></svg></div>';
}

function buildThemeRootCss(): string {
  const tokens = collectActiveMaterialYouTokens();
  const decls = Object.entries(tokens)
    .map(([k, v]) => `  ${k}: ${v};`)
    .join('\n');
  return `:root {\n  color-scheme: light dark;\n${decls}\n  --np-shape-corner-medium: 12px;\n  --np-shape-corner-extra-large: 24px;\n  --np-shape-corner-full: 9999px;\n}`;
}

function renderMetroPopoverHtml(
  graph: MetroGraph,
  activeSceneId: string,
  fallbackTitle: string,
): string {
  const geometry = computeMetroGeometry(graph);
  const rowsHtml = geometry.nodes
    .map(({ node }) => {
      const target = `scene-${escapeHtml(node.manifest_id)}`;
      const isActive = node.manifest_id === activeSceneId;
      const trimmedName = node.name.trim();
      const displayTitle = trimmedName || fallbackTitle || 'ログ';
      const labelHtml = trimmedName
        ? `<span class="alht-metro-row-label">${escapeHtml(trimmedName)}</span>`
        : '';
      return `<button type="button" role="option" aria-selected="${isActive ? 'true' : 'false'}" aria-label="${escapeHtml(trimmedName || `シーン ${node.manifest_id}`)}" class="alht-metro-row${isActive ? ' alht-metro-row-active' : ''}" style="height:${geometry.rowHeight}px;padding-left:${geometry.svgWidth + 8}px" data-scene-target="${target}" data-scene-title="${escapeHtml(displayTitle)}">${labelHtml}</button>`;
    })
    .join('');

  const edgesSvg = geometry.edges
    .map(
      (e) =>
        `<path d="${e.pathD}" fill="none" stroke="${e.color}" stroke-width="2.25" stroke-linecap="round" />`,
    )
    .join('');

  const nodesSvg = geometry.nodes
    .map(({ node, cx, cy, color }) => {
      const target = `scene-${escapeHtml(node.manifest_id)}`;
      const isActive = node.manifest_id === activeSceneId;
      const ringCls = isActive ? 'alht-metro-ring' : 'alht-metro-ring alht-hidden';
      const fill = isActive ? color : 'var(--np-color-surface-container-highest)';
      return [
        `<circle class="${ringCls}" data-scene-ring="${target}" cx="${cx}" cy="${cy}" r="10" fill="none" stroke="${color}" stroke-width="2" opacity="0.35" />`,
        `<circle class="alht-metro-node-hit" data-scene-target="${target}" cx="${cx}" cy="${cy}" r="14" fill="transparent" />`,
        `<circle class="alht-metro-dot" data-scene-dot="${target}" data-lane-color="${color}" cx="${cx}" cy="${cy}" r="${isActive ? 7 : 5}" fill="${fill}" stroke="${color}" stroke-width="2" />`,
      ].join('');
    })
    .join('');

  return `<div id="alht-metro-popover" class="alht-metro-popover alht-hidden" role="dialog" aria-label="シーンメトロ"><div class="alht-metro-canvas" style="min-height:${geometry.svgHeight}px"><div class="alht-metro-rows" role="listbox" aria-label="シーン一覧">${rowsHtml}</div><svg class="alht-metro-svg" width="${geometry.svgWidth}" height="${geometry.svgHeight}" viewBox="0 0 ${geometry.svgWidth} ${geometry.svgHeight}" aria-hidden="true">${edgesSvg}${nodesSvg}</svg></div></div>`;
}

function renderTabPanelHtml(tab: ExportedHtmlTab, hidden: boolean): string {
  const hiddenCls = hidden ? ' alht-hidden' : '';
  const body =
    tab.messages.length > 0
      ? tab.messages
          .map((m) => {
            const emotionHtml = m.emotion
              ? `<span class="message-emotion">[${escapeHtml(m.emotion)}]</span>`
              : '';
            const timeStr = formatExportTimestamp(m.timestamp);
            const timeHtml = timeStr
              ? `<time class="message-time">${escapeHtml(timeStr)}</time>`
              : '';
            const editedHtml = m.edited ? '<span class="message-edited">(編集済み)</span>' : '';
            return `<article class="message-card"><div class="message-row">${renderAvatarHtml(m.iconUrl)}<div class="message-content-col"><div class="message-meta"><span class="message-speaker">${escapeHtml(m.speaker)}</span>${emotionHtml}${timeHtml}${editedHtml}</div><div class="message-body">${m.bodyHtml}</div></div></div></article>`;
          })
          .join('')
      : '<p class="alht-export-empty">メッセージはありません。</p>';
  return `<div class="alht-export-log-surface${hiddenCls}" data-tab-panel="${escapeHtml(tab.id)}">${body}</div>`;
}

function wrapStandaloneHtml(params: {
  pageTitle: string;
  initialSceneTitle: string;
  metroPopoverHtml?: string;
  tabBarHtml: string;
  panelsHtml: string;
}): string {
  const safePageTitle = escapeHtml(params.pageTitle);
  const safeSceneTitle = escapeHtml(params.initialSceneTitle);
  const fullCss = `${buildThemeRootCss()}\n${logContentCss}`;
  const metroControlHtml = params.metroPopoverHtml
    ? `<div class="alht-export-header-actions"><button type="button" id="alht-metro-toggle" class="alht-export-icon-btn" aria-label="シーンメトロ" aria-expanded="false" aria-controls="alht-metro-popover">${ACCOUNT_TREE_SVG}</button>${params.metroPopoverHtml}</div>`
    : '';
  return `<!DOCTYPE html>
<html lang="ja">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${safePageTitle}</title>
<style>
${fullCss}
</style>
</head>
<body class="alht-export-body">
${ALHALTE_MARK_SYMBOL}
<div class="alht-export-container">
<div class="alht-export-topbar">
<header class="alht-export-header"><h1 id="alht-scene-title" class="alht-export-header-title">${safeSceneTitle}</h1>${metroControlHtml}</header>
${params.tabBarHtml}
</div>
<main class="alht-export-messages">
${params.panelsHtml}
</main>
</div>
<script>${STANDALONE_JS}</script>
</body>
</html>
`;
}

/** Serializes a resolved message into the same TOML structure as a resolved channel cache entry. */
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

/** Serializes a single resolved message into a `[message]` TOML block for clipboard copy / export. */
export function serializeMessageToml(m: ChatMessage): string {
  return stringifyToml({ message: toResolvedMessageTomlEntry(m) });
}

/**
 * Exports a single scene or entire room as standalone Argenterie-styled HTML (sharing
 * `log-content.css`, `metroRender.ts`, active Material You tokens, Jargon-evaluated
 * `renderedHtml`, and Base64-baked static icons) or resolved-message TOML.
 */
export async function exportRoomOrSceneLog(
  ctx: RoomExportContext,
  options: ExportLogOptions = {},
): Promise<{ filename: string; mimeType: string; content: string }> {
  const scope = options.scope ?? 'scene';
  const format = options.format ?? 'html';
  const targetSceneId = options.sceneManifestId
    ? formatManifestId(options.sceneManifestId)
    : ctx.activeScene?.manifestId ?? ROOT_MANIFEST_ID;

  const bakeIcon = createIconBaker(ctx.api);

  const renderTabMessages = async (
    tab: LogTabRef,
    sceneCharSet: ReadonlySet<string>,
  ): Promise<{ messages: ExportedHtmlMessage[]; firstTs: number }> => {
    const msgs = (await ctx.catchupChannel(tab.addrHex)).filter((m) => !m.deleted);
    let firstTs = Number.MAX_SAFE_INTEGER;
    const renderedMessages: ExportedHtmlMessage[] = [];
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
      const bodyHtml =
        m.renderedHtml ||
        (m.ast.length > 0 ? await renderGenerastHtml(m.ast) : escapeHtml(m.content));
      renderedMessages.push({
        speaker: m.speaker,
        emotion: m.emotion,
        timestamp: m.timestamp,
        edited: m.edited,
        iconUrl: bakedIconUrl,
        bodyHtml,
      });
    }
    return { messages: renderedMessages, firstTs };
  };

  const collectScene = async (scene: SceneView) => {
    const sceneCharSet = new Set(getScenePieceCharacterIds(scene));
    const readableLocalTabs = scene.localTabs.filter((t) => t.canRead);
    const localHtmlTabs: ExportedHtmlTab[] = [];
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
    const htmlScene: ExportedHtmlScene = {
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

  const collectGlobalHtmlTabs = async (): Promise<ExportedHtmlTab[]> => {
    const emptyCharSet = new Set<string>();
    const readableGlobals = ctx.globalTabs.filter((t) => t.canRead);
    const out: ExportedHtmlTab[] = [];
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

  const buildTabBarHtml = (
    scenesList: ExportedHtmlScene[],
    activeSceneId: string,
    globalHtmlTabs: ExportedHtmlTab[],
    initialTabId: string,
  ): string => {
    const localGroupsHtml = scenesList
      .map((sc) => {
        const isActiveScene = sc.manifestId === activeSceneId;
        const hiddenCls = isActiveScene ? '' : ' alht-hidden';
        const btns = sc.localTabs
          .map((t) => {
            const active = t.id === initialTabId;
            return `<button type="button" class="alht-export-tab-btn${active ? ' active' : ''}" aria-pressed="${active ? 'true' : 'false'}" data-tab-target="${escapeHtml(t.id)}">${escapeHtml(t.name)}</button>`;
          })
          .join('');
        return `<span class="alht-export-tab-group${hiddenCls}" data-scene-tabs="scene-${escapeHtml(sc.manifestId)}">${btns}</span>`;
      })
      .join('');

    const hasAnyLocal = scenesList.some((sc) => sc.localTabs.length > 0);
    const dividerHtml =
      hasAnyLocal && globalHtmlTabs.length > 0
        ? '<span class="alht-export-tab-divider" aria-hidden="true"></span>'
        : '';

    const globalGroupHtml =
      globalHtmlTabs.length > 0
        ? `<span class="alht-export-tab-group" data-global-tabs="true">${globalHtmlTabs
            .map((t) => {
              const active = t.id === initialTabId;
              return `<button type="button" class="alht-export-tab-btn${active ? ' active' : ''}" aria-pressed="${active ? 'true' : 'false'}" data-tab-target="${escapeHtml(t.id)}">${escapeHtml(t.name)}</button>`;
            })
            .join('')}</span>`
        : '';

    return `<nav class="alht-export-tab-bar" role="region" aria-label="ログチャンネルタブ">${localGroupsHtml}${dividerHtml}${globalGroupHtml}</nav>`;
  };

  if (scope === 'room') {
    const [collected, globalHtmlTabs, graph] = await Promise.all([
      Promise.all(ctx.scenes.map(collectScene)),
      collectGlobalHtmlTabs(),
      buildSceneMetroGraph(ctx.scenes),
    ]);
    const byId = new Map(collected.map((c) => [c.htmlScene.manifestId, c.htmlScene]));
    const orderedScenes = graph.nodes
      .map((node) => byId.get(node.manifest_id))
      .filter((s): s is ExportedHtmlScene => Boolean(s));

    const initialScene = orderedScenes[0];
    const initialSceneId = initialScene?.manifestId ?? ROOT_MANIFEST_ID;
    const initialSceneTitle = initialScene?.name.trim() || ctx.roomName || 'ログ';
    const initialTabId =
      initialScene?.localTabs[0]?.id ?? globalHtmlTabs[0]?.id ?? '';

    const tabBarHtml = buildTabBarHtml(orderedScenes, initialSceneId, globalHtmlTabs, initialTabId);
    const allTabs: ExportedHtmlTab[] = [
      ...orderedScenes.flatMap((sc) => sc.localTabs),
      ...globalHtmlTabs,
    ];
    const panelsHtml = allTabs
      .map((t) => renderTabPanelHtml(t, t.id !== initialTabId))
      .join('\n');

    const html = wrapStandaloneHtml({
      pageTitle: ctx.roomName || 'Alhalte Log',
      initialSceneTitle,
      metroPopoverHtml: renderMetroPopoverHtml(graph, initialSceneId, ctx.roomName || 'ログ'),
      tabBarHtml,
      panelsHtml,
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
  const initialSceneTitle = scene.name.trim() || (scene.isLobby ? ctx.roomName : 'ログ') || 'ログ';
  const initialTabId =
    collected.htmlScene.localTabs[0]?.id ?? globalHtmlTabs[0]?.id ?? '';
  const tabBarHtml = buildTabBarHtml(
    [collected.htmlScene],
    collected.htmlScene.manifestId,
    globalHtmlTabs,
    initialTabId,
  );
  const allTabs: ExportedHtmlTab[] = [...collected.htmlScene.localTabs, ...globalHtmlTabs];
  const panelsHtml = allTabs
    .map((t) => renderTabPanelHtml(t, t.id !== initialTabId))
    .join('\n');

  const html = wrapStandaloneHtml({
    pageTitle: exportBaseName,
    initialSceneTitle,
    tabBarHtml,
    panelsHtml,
  });
  return {
    filename: `${exportBaseName}.html`,
    mimeType: 'text/html',
    content: html,
  };
}
