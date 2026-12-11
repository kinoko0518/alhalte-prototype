import { stringify as stringifyToml } from 'smol-toml';
import type { AlhalteApi } from './api';
import {
  exportRoomHtml,
  exportSceneHtml,
  type CharacterExportInput,
  type SceneExportInput,
} from './orfevre';
import { resolveCharacterIconUrl } from './resolvers';
import { ROOT_MANIFEST_ID, formatManifestId } from './roomAuth';
import { getScenePieceCharacterIds } from './roomParsers';
import type { CharacterView, ChatMessage, GenerastNode, LogTabRef, SceneView } from './types';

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
 * Exports a single scene or entire room as standalone HTML (baking Jargon-evaluated AST via
 * `orfevre::cuisinier`) or resolved-message TOML (matching the channel cache representation).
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
    const htmlTabs: NonNullable<SceneExportInput['tabs']> = [];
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
        htmlTabs.push({
          name: tab.name,
          messages: msgs.map((m) => {
            const matchedChar =
              ctx.characters.find((c) => sceneCharSet.has(c.manifestId) && c.name === m.speaker) ??
              ctx.characters.find((c) => c.name === m.speaker);
            const iconUrl = matchedChar ? resolveCharacterIconUrl(matchedChar, ctx.api) || null : null;
            const contentAst: GenerastNode[] =
              m.ast.length > 0 ? m.ast : [{ type: 'Text', text: m.content }];
            return {
              head: m.head,
              timestamp: m.timestamp,
              user_id: m.userId || ZERO_UID,
              speaker: m.speaker,
              ...(iconUrl ? { icon_url: iconUrl } : {}),
              content_ast: contentAst,
            };
          }),
        });
      }
    }

    const firstMessageTimestamp = firstTs === Number.MAX_SAFE_INTEGER ? 0 : firstTs;
    const htmlInput: SceneExportInput = {
      manifest_id: scene.manifestId,
      name: scene.name,
      parents: scene.parents,
      first_message_timestamp: firstMessageTimestamp,
      tabs: htmlTabs,
    };
    const tomlInput = {
      manifest_id: scene.manifestId,
      name: scene.name,
      parents: scene.parents,
      first_message_timestamp: firstMessageTimestamp,
      tabs: tomlTabs,
    };
    return { htmlInput, tomlInput };
  };

  const charExports: CharacterExportInput[] = ctx.characters.map((c) => ({
    manifest_id: c.manifestId,
    name: c.name,
    icon_url: resolveCharacterIconUrl(c, ctx.api) || null,
  }));

  if (scope === 'room') {
    const collected = await Promise.all(ctx.scenes.map(collectScene));
    if (format === 'toml') {
      return {
        filename: `${ctx.roomName}-room.toml`,
        mimeType: 'application/toml',
        content: stringifyToml({
          room: {
            room_id: ctx.roomId,
            name: ctx.roomName,
            scenes: collected.map((c) => c.tomlInput),
          },
        }),
      };
    }
    const html = await exportRoomHtml({
      room_id: ctx.roomId,
      name: ctx.roomName,
      scenes: collected.map((c) => c.htmlInput),
      characters: charExports,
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
      content: stringifyToml({ scene: collected.tomlInput }),
    };
  }
  const html = await exportSceneHtml(collected.htmlInput, charExports);
  return {
    filename: `${exportBaseName}.html`,
    mimeType: 'text/html',
    content: html,
  };
}
