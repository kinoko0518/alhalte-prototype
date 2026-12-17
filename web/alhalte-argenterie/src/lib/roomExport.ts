import { stringify as stringifyToml } from 'smol-toml';
import logContentCss from '../styles/log-content.css?raw';
import type { AlhalteApi } from './api';
import { collectActiveMaterialYouTokens } from './materialYou';
import { buildMetroGraph, renderGenerastHtml, type MetroGraph } from './orfevre';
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

interface ExportedCharacterRosterItem {
  name: string;
  iconUrl: string;
}

interface ExportedHtmlMessage {
  speaker: string;
  emotion?: string;
  timestamp: number;
  edited: boolean;
  iconUrl: string;
  bodyHtml: string;
}

interface ExportedHtmlScene {
  manifestId: string;
  name: string;
  parents: string[];
  firstMessageTimestamp: number;
  tabs: Array<{ name: string; messages: ExportedHtmlMessage[] }>;
}

const ZERO_UID = '00000000000000000000000000000000';

const STANDALONE_JS = `(function(){
function initTabs(root){
  var btns=root.querySelectorAll('[data-tab-target]');
  var panels=root.querySelectorAll('[data-tab-panel]');
  btns.forEach(function(btn){
    btn.addEventListener('click',function(){
      var t=btn.getAttribute('data-tab-target');
      btns.forEach(function(b){b.classList.toggle('active',b.getAttribute('data-tab-target')===t);});
      panels.forEach(function(p){p.classList.toggle('alht-hidden',p.getAttribute('data-tab-panel')!==t);});
    });
  });
}
document.querySelectorAll('[data-scene-panel]').forEach(initTabs);
var triggers=document.querySelectorAll('[data-scene-target]');
var scenes=document.querySelectorAll('[data-scene-panel]');
if(triggers.length>0&&scenes.length>0){
  triggers.forEach(function(el){
    el.addEventListener('click',function(){
      var t=el.getAttribute('data-scene-target');
      scenes.forEach(function(p){p.classList.toggle('alht-hidden',p.getAttribute('data-scene-panel')!==t);});
      document.querySelectorAll('.alht-export-scene-btn').forEach(function(b){
        b.classList.toggle('active',b.getAttribute('data-scene-target')===t);
      });
    });
  });
}
})();`;

const METRO_LANE_CSS_VARS = [
  'var(--np-color-primary)',
  'var(--np-color-tertiary)',
  'var(--np-color-secondary)',
  'var(--np-color-error)',
];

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
    (lower.startsWith('/') && !lower.startsWith('//'))
  );
}

function formatExportTimestamp(ts: number): string {
  if (!Number.isFinite(ts) || ts <= 0) return '';
  const ms = ts < 1e12 ? ts * 1000 : ts;
  return exportTimeFormatter.format(new Date(ms));
}

const ALHALTE_MARK_SVG =
  '<svg class="alht-avatar-mark" viewBox="0 0 100 100" fill="currentColor" aria-hidden="true"><path d="M50 7L14 91c-1 3 1 5 4 5h22c2 0 3-1 3-3V72c0-7 5-12 11-12s11 5 11 12v21c0 2 1 3 3 3h22c3 0 5-2 4-5L50 7z"/></svg>';

function renderAvatarHtml(_speaker: string, iconUrl: string): string {
  if (iconUrl && isSafeImageUrl(iconUrl)) {
    return `<div class="message-avatar" aria-hidden="true"><img src="${escapeHtml(iconUrl.trim())}" alt=""></div>`;
  }
  return `<div class="message-avatar" aria-hidden="true">${ALHALTE_MARK_SVG}</div>`;
}

function buildThemeRootCss(): string {
  const tokens = collectActiveMaterialYouTokens();
  const decls = Object.entries(tokens)
    .map(([k, v]) => `  ${k}: ${v};`)
    .join('\n');
  return `:root {\n  color-scheme: light dark;\n${decls}\n  --np-shape-corner-medium: 12px;\n  --np-shape-corner-extra-large: 24px;\n  --np-shape-corner-full: 9999px;\n}`;
}

function renderRosterHtml(characters: ExportedCharacterRosterItem[]): string {
  if (characters.length === 0) return '';
  const chips = characters
    .map(
      (ch) =>
        `<span class="alht-export-char-chip">${renderAvatarHtml(ch.name, ch.iconUrl)}<span>${escapeHtml(ch.name)}</span></span>`,
    )
    .join('');
  return `<section class="alht-export-roster" aria-label="キャラクター">${chips}</section>`;
}

function renderMetroHtml(graph: MetroGraph): string {
  const laneStep = 28;
  const rowStep = 36;
  const padX = 24;
  const padY = 20;
  const width = padX * 2 + Math.max(graph.lane_count, 1) * laneStep + 240;
  const height = padY * 2 + Math.max(graph.nodes.length, 1) * rowStep;

  const pos = new Map<string, [number, number]>();
  for (const node of graph.nodes) {
    pos.set(node.manifest_id, [padX + node.lane * laneStep, padY + node.row * rowStep]);
  }

  const edgesSvg = graph.edges
    .map((e) => {
      const p1 = pos.get(e.from);
      const p2 = pos.get(e.to);
      if (!p1 || !p2) return '';
      const color = METRO_LANE_CSS_VARS[e.to_lane % METRO_LANE_CSS_VARS.length];
      const midY = Math.round((p1[1] + p2[1]) / 2);
      return `<path d="M ${p1[0]} ${p1[1]} C ${p1[0]} ${midY}, ${p2[0]} ${midY}, ${p2[0]} ${p2[1]}" fill="none" stroke="${color}" stroke-width="2.5" />`;
    })
    .join('');

  const labelX = padX + Math.max(graph.lane_count, 1) * laneStep + 12;
  const nodesSvg = graph.nodes
    .map((n) => {
      const p = pos.get(n.manifest_id);
      if (!p) return '';
      const color = METRO_LANE_CSS_VARS[n.lane % METRO_LANE_CSS_VARS.length];
      const target = `scene-${escapeHtml(n.manifest_id)}`;
      return `<g class="alht-metro-node" data-scene-target="${target}"><circle cx="${p[0]}" cy="${p[1]}" r="6" fill="${color}" /><text x="${labelX}" y="${p[1] + 4}" fill="var(--np-color-on-surface)" font-size="13">${escapeHtml(n.name)}</text></g>`;
    })
    .join('');

  const buttons = graph.nodes
    .map((n, idx) => {
      const target = `scene-${escapeHtml(n.manifest_id)}`;
      const active = idx === 0 ? ' active' : '';
      const label = n.name.trim() || `#${idx + 1}`;
      return `<button type="button" class="alht-export-pill-btn alht-export-scene-btn${active}" data-scene-target="${target}">${escapeHtml(label)}</button>`;
    })
    .join('');

  return `<div class="alht-export-metro"><svg class="alht-metro-svg" viewBox="0 0 ${width} ${height}" width="${width}" height="${height}" role="img" aria-label="シーンメトロ">${edgesSvg}${nodesSvg}</svg><div class="alht-export-pills">${buttons}</div></div>`;
}

function renderSceneSectionHtml(scene: ExportedHtmlScene, hidden: boolean): string {
  const domId = `scene-${escapeHtml(scene.manifestId)}`;
  const hiddenCls = hidden ? ' alht-hidden' : '';
  const heading = scene.name.trim()
    ? `<h2 class="alht-export-scene-title">${escapeHtml(scene.name)}</h2>`
    : '';

  const tabsNav =
    scene.tabs.length > 0
      ? `<nav class="alht-export-pills" role="tablist">${scene.tabs
          .map((t, idx) => {
            const tabId = `${domId}-tab-${idx}`;
            const active = idx === 0 ? ' active' : '';
            return `<button type="button" class="alht-export-pill-btn${active}" data-tab-target="${tabId}">${escapeHtml(t.name)}</button>`;
          })
          .join('')}</nav>`
      : '';

  const tabPanels = scene.tabs
    .map((t, idx) => {
      const tabId = `${domId}-tab-${idx}`;
      const tabHidden = idx === 0 ? '' : ' alht-hidden';
      const msgsHtml = t.messages
        .map((m) => {
          const emotionHtml = m.emotion
            ? `<span class="message-emotion">[${escapeHtml(m.emotion)}]</span>`
            : '';
          const timeStr = formatExportTimestamp(m.timestamp);
          const timeHtml = timeStr ? `<time class="message-time">${escapeHtml(timeStr)}</time>` : '';
          const editedHtml = m.edited ? `<span class="message-edited">(編集済み)</span>` : '';
          return `<article class="message-card"><div class="message-row">${renderAvatarHtml(m.speaker, m.iconUrl)}<div class="message-content-col"><div class="message-meta"><span class="message-speaker">${escapeHtml(m.speaker)}</span>${emotionHtml}${timeHtml}${editedHtml}</div><div class="message-body">${m.bodyHtml}</div></div></div></article>`;
        })
        .join('');
      return `<div class="alht-export-log-surface${tabHidden}" data-tab-panel="${tabId}">${msgsHtml}</div>`;
    })
    .join('');

  return `<section class="alht-export-scene${hiddenCls}" data-scene-panel="${domId}">${heading}${tabsNav}${tabPanels}</section>`;
}

function wrapStandaloneHtml(
  title: string,
  characters: ExportedCharacterRosterItem[],
  bodyHtml: string,
): string {
  const safeTitle = escapeHtml(title);
  const fullCss = `${buildThemeRootCss()}\n${logContentCss}`;
  return `<!DOCTYPE html>
<html lang="ja">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${safeTitle}</title>
<style>
${fullCss}
</style>
</head>
<body class="alht-export-body">
<main class="alht-export-container">
<header class="alht-export-header"><h1>${safeTitle}</h1></header>
${renderRosterHtml(characters)}
${bodyHtml}
</main>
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
 * `log-content.css`, active Material You tokens, and Jargon-evaluated `renderedHtml`)
 * or resolved-message TOML.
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

  const collectScene = async (scene: SceneView) => {
    const sceneCharSet = new Set(getScenePieceCharacterIds(scene));
    const tabs = [...scene.localTabs, ...(scene.isLobby ? [] : ctx.globalTabs)].filter(
      (t) => t.canRead,
    );
    const htmlTabs: ExportedHtmlScene['tabs'] = [];
    const tomlTabs: Array<{ name: string; messages: Record<string, unknown>[] }> = [];
    let firstTs = Number.MAX_SAFE_INTEGER;

    for (const tab of tabs) {
      const msgs = (await ctx.catchupChannel(tab.addrHex)).filter((m) => !m.deleted);
      for (const m of msgs) {
        if (m.timestamp < firstTs) firstTs = m.timestamp;
      }

      if (format === 'toml') {
        tomlTabs.push({
          name: tab.name,
          messages: msgs.map(toResolvedMessageTomlEntry),
        });
      } else {
        const renderedMessages: ExportedHtmlMessage[] = [];
        for (const m of msgs) {
          const matchedChar =
            (m.characterId ? ctx.characters.find((c) => c.manifestId === m.characterId) : undefined) ??
            ctx.characters.find((c) => sceneCharSet.has(c.manifestId) && c.name === m.speaker) ??
            ctx.characters.find((c) => c.name === m.speaker);
          const iconUrl =
            m.icon !== undefined
              ? m.icon
                ? resolveAssetUrl(m.icon, ctx.api)
                : ''
              : matchedChar
                ? resolveCharacterIconUrl(matchedChar, ctx.api)
                : '';
          const bodyHtml =
            m.renderedHtml ||
            (m.ast.length > 0 ? await renderGenerastHtml(m.ast) : escapeHtml(m.content));
          renderedMessages.push({
            speaker: m.speaker,
            emotion: m.emotion,
            timestamp: m.timestamp,
            edited: m.edited,
            iconUrl,
            bodyHtml,
          });
        }
        htmlTabs.push({ name: tab.name, messages: renderedMessages });
      }
    }

    const firstMessageTimestamp = firstTs === Number.MAX_SAFE_INTEGER ? 0 : firstTs;
    const htmlScene: ExportedHtmlScene = {
      manifestId: scene.manifestId,
      name: scene.name,
      parents: scene.parents,
      firstMessageTimestamp,
      tabs: htmlTabs,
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

  const roster: ExportedCharacterRosterItem[] = ctx.characters.map((c) => ({
    name: c.name,
    iconUrl: resolveCharacterIconUrl(c, ctx.api),
  }));

  if (scope === 'room') {
    const collected = await Promise.all(ctx.scenes.map(collectScene));
    const graph = await buildMetroGraph(
      collected.map((c) => ({
        manifest_id: c.htmlScene.manifestId,
        name: c.htmlScene.name,
        parents: c.htmlScene.parents,
        first_message_timestamp: c.htmlScene.firstMessageTimestamp,
      })),
    );
    const byId = new Map(collected.map((c) => [c.htmlScene.manifestId, c.htmlScene]));
    const scenesHtml = graph.nodes
      .map((node, idx) => {
        const sc = byId.get(node.manifest_id);
        return sc ? renderSceneSectionHtml(sc, idx !== 0) : '';
      })
      .join('\n');
    const html = wrapStandaloneHtml(ctx.roomName, roster, `${renderMetroHtml(graph)}\n${scenesHtml}`);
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
  const html = wrapStandaloneHtml(
    exportBaseName,
    roster,
    renderSceneSectionHtml(collected.htmlScene, false),
  );
  return {
    filename: `${exportBaseName}.html`,
    mimeType: 'text/html',
    content: html,
  };
}
