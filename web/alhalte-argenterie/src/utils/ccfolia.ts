/**
 * ccfolia character clipboard JSON parser and converter for Alhalte.
 *
 * References:
 * - ARCHITECTURE.md: `## alhalte-argenterie -> ### キャラクター同期と ccfolia 駒互換読み込み（Issue #300）`
 */

import type { Character, CharacterParameter, CharacterStatus } from '../types/index.js';
import { createDefaultCharacter } from './character.js';

/**
 * Safely parses a numeric value from number or string, returning fallback on failure.
 */
function parseNumeric(val: unknown, fallback = 0): number {
  if (typeof val === 'number') {
    return Number.isFinite(val) ? val : fallback;
  }
  if (typeof val === 'string') {
    const trimmed = val.trim();
    if (trimmed === '') return fallback;
    const parsed = Number(trimmed);
    return Number.isFinite(parsed) ? parsed : fallback;
  }
  return fallback;
}

/**
 * Parses and converts an object decoded from ccfolia character JSON into an Alhalte Character.
 *
 * Throws a descriptive Error if the object is not a valid ccfolia character.
 */
export function parseCcfoliaCharacter(parsed: unknown): Character {
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error('ccfolia 駒データが不正です');
  }

  const obj = parsed as Record<string, unknown>;
  if (obj.kind !== 'character') {
    throw new Error('ccfolia 駒データではありません (kind が "character" ではありません)');
  }

  if (!obj.data || typeof obj.data !== 'object' || Array.isArray(obj.data)) {
    throw new Error('ccfolia 駒データが不正です (data が存在しません)');
  }

  const data = obj.data as Record<string, unknown>;

  const name =
    typeof data.name === 'string' && data.name.trim() !== ''
      ? data.name.trim()
      : '新規キャラクター';

  const initiative = parseNumeric(data.initiative, 0);

  const description =
    typeof data.memo === 'string'
      ? data.memo
      : typeof data.description === 'string'
        ? data.description
        : '';

  const reference =
    typeof data.externalUrl === 'string'
      ? data.externalUrl
      : typeof data.reference === 'string'
        ? data.reference
        : '';

  const chatPalette =
    typeof data.commands === 'string'
      ? data.commands
      : typeof data.chatPalette === 'string'
        ? data.chatPalette
        : '';

  const hideStatus = Boolean(data.hideStatus);

  const color =
    typeof data.color === 'string' && data.color.trim() !== ''
      ? data.color.trim()
      : undefined;

  let iconUrl: string | undefined;
  if (typeof data.iconUrl === 'string' && data.iconUrl.trim() !== '') {
    iconUrl = data.iconUrl.trim();
  } else if (
    Array.isArray(data.faces) &&
    data.faces.length > 0 &&
    typeof data.faces[0] === 'object' &&
    data.faces[0] !== null &&
    typeof (data.faces[0] as Record<string, unknown>).iconUrl === 'string'
  ) {
    const faceIcon = ((data.faces[0] as Record<string, unknown>).iconUrl as string).trim();
    if (faceIcon) iconUrl = faceIcon;
  }

  const statuses: CharacterStatus[] = Array.isArray(data.status)
    ? data.status
        .filter((s): s is Record<string, unknown> => s != null && typeof s === 'object')
        .map((s) => {
          const current = parseNumeric(s.value, 0);
          const max =
            s.max !== undefined && s.max !== null ? parseNumeric(s.max, current) : current;
          return {
            label: String(s.label ?? ''),
            current,
            max,
          };
        })
    : [];

  const parameters: CharacterParameter[] = Array.isArray(data.params)
    ? data.params
        .filter((p): p is Record<string, unknown> => p != null && typeof p === 'object')
        .map((p) => ({
          label: String(p.label ?? ''),
          value: parseNumeric(p.value, 0),
        }))
    : [];

  return createDefaultCharacter({
    name,
    initiative,
    description,
    reference,
    statuses,
    parameters,
    chatPalette,
    hideStatus,
    color,
    iconUrl,
  });
}

/**
 * Parses clipboard JSON string into an Alhalte Character.
 *
 * Throws a descriptive Error if the string is empty, not valid JSON, or not a ccfolia character.
 */
export function parseCcfoliaClipboard(text: string): Character {
  if (!text || !text.trim()) {
    throw new Error('クリップボードが空です');
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new Error('クリップボードのデータが正しいJSON形式ではありません');
  }

  return parseCcfoliaCharacter(parsed);
}
