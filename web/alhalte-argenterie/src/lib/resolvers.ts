import { parse as parseToml, stringify as stringifyToml } from 'smol-toml';
import type { AlhalteApi } from './api';
import type { CharacterView, TinMeta, UserProfile } from './types';

export type AssetUrlResolver = (tinOrUrl: string) => string;

/**
 * Resolves a 64-hex `TinId` or direct URL (`http(s)://`, `/`, `data:`, `blob:`)
 * into a browser-loadable URL.
 */
export function resolveAssetUrl(
  tinOrUrl: string | undefined | null,
  api?: Pick<AlhalteApi, 'downloadUrl'>,
  customResolver?: AssetUrlResolver,
): string {
  const raw = tinOrUrl?.trim();
  if (!raw) return '';
  if (
    raw.startsWith('http://') ||
    raw.startsWith('https://') ||
    raw.startsWith('/') ||
    raw.startsWith('data:') ||
    raw.startsWith('blob:')
  ) {
    return raw;
  }
  if (customResolver) return customResolver(raw);
  if (api) return api.downloadUrl(raw);
  return `/cellar/${encodeURIComponent(raw)}/download`;
}

/**
 * Resolves a character's icon URL consistently across CharacterIsland,
 * LogPanel, character roster, and HTML export (`icon` falling back to `picture`).
 */
export function resolveCharacterIconUrl(
  char: Pick<CharacterView, 'icon' | 'picture'> | undefined | null,
  api?: Pick<AlhalteApi, 'downloadUrl'>,
  customResolver?: AssetUrlResolver,
): string {
  if (!char) return '';
  return resolveAssetUrl(char.icon || char.picture, api, customResolver);
}

/**
 * Resolves a character's standing picture URL for NovelLayer / board pieces,
 * honoring an optional `emotion` label or direct tin/URL, falling back to
 * `picture` and then `icon`.
 */
export function resolveCharacterPictureUrl(
  char: Pick<CharacterView, 'picture' | 'icon' | 'emotions'> | undefined | null,
  emotion?: string | null,
  api?: Pick<AlhalteApi, 'downloadUrl'>,
  customResolver?: AssetUrlResolver,
): string {
  const trimmedEmotion = emotion?.trim();
  if (trimmedEmotion) {
    const matched = char?.emotions?.find((e) => e.label === trimmedEmotion);
    if (matched?.icon) {
      return resolveAssetUrl(matched.icon, api, customResolver);
    }
    if (
      /^[0-9a-f]{64}$/i.test(trimmedEmotion) ||
      trimmedEmotion.startsWith('http://') ||
      trimmedEmotion.startsWith('https://') ||
      trimmedEmotion.startsWith('/') ||
      trimmedEmotion.startsWith('data:') ||
      trimmedEmotion.startsWith('blob:')
    ) {
      return resolveAssetUrl(trimmedEmotion, api, customResolver);
    }
  }
  if (!char) return '';
  return resolveAssetUrl(char.picture || char.icon, api, customResolver);
}

/** Returns a single-character avatar fallback initial for a character or display name. */
export function resolveInitial(name: string | undefined | null, fallback = '?'): string {
  const trimmed = name?.trim();
  if (!trimmed) return fallback;
  return Array.from(trimmed)[0]?.toUpperCase() ?? fallback;
}

/** Resolves a user profile's avatar URL. */
export function resolveUserAvatarUrl(
  user: Pick<UserProfile, 'icon'> | undefined | null,
  api?: Pick<AlhalteApi, 'downloadUrl'>,
  customResolver?: AssetUrlResolver,
): string {
  if (!user?.icon) return '';
  return resolveAssetUrl(user.icon, api, customResolver);
}

/** Resolves a human-readable display name for a user profile. */
export function resolveUserDisplayName(
  user: Pick<UserProfile, 'dispname' | 'username' | 'user_id'> | undefined | null,
  fallback = 'PL',
): string {
  if (!user) return fallback;
  return user.dispname?.trim() || user.username?.trim() || user.user_id.slice(0, 8) || fallback;
}

/** Formats a byte length into a concise human-readable label (e.g. `142 KB`, `1.8 MB`). */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '0 B';
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

/**
 * Safely parses a `cellar` TOML metadata document into a {@link TinMeta} object.
 * Returns `{}` if the input is empty or invalid TOML, extracting string
 * `filename` and `mimetype` alongside any extra fields.
 */
export function parseTinMeta(metaToml: string | undefined | null): TinMeta {
  if (!metaToml || !metaToml.trim()) return {};
  try {
    const parsed = parseToml(metaToml);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return {};
    }
    const out: TinMeta = {};
    for (const [key, val] of Object.entries(parsed as Record<string, unknown>)) {
      if (key === 'filename' || key === 'mimetype') {
        if (typeof val === 'string' && val.length > 0) {
          out[key] = val;
        }
      } else {
        out[key] = val;
      }
    }
    return out;
  } catch {
    return {};
  }
}

/**
 * Serializes a {@link TinMeta} object into a TOML string, omitting
 * `undefined`, `null`, and empty string fields. Returns `''` when empty.
 */
export function serializeTinMeta(meta: TinMeta): string {
  const clean: Record<string, unknown> = {};
  for (const [key, val] of Object.entries(meta)) {
    if (val === undefined || val === null) continue;
    if (typeof val === 'string' && val.length === 0) continue;
    clean[key] = val;
  }
  if (Object.keys(clean).length === 0) return '';
  return stringifyToml(clean);
}

/** Parsed representation of `maitre-d` `room_meta` (TOML with legacy plain-text fallback). */
export interface RoomMeta {
  name: string;
  thumbnail?: string;
}

/**
 * Parses `room_meta` from `GET /maitre-d/list`.
 * Supports TOML (`name = "..."`, `thumbnail = "<tin_id>"`) as well as legacy
 * plain-text room titles.
 */
export function parseRoomMeta(raw: string | undefined | null): RoomMeta {
  const trimmed = raw?.trim() ?? '';
  if (!trimmed) return { name: '' };
  try {
    const parsed = parseToml(trimmed);
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
      const obj = parsed as Record<string, unknown>;
      if (typeof obj.name === 'string' || typeof obj.thumbnail === 'string') {
        const name = typeof obj.name === 'string' ? obj.name.trim() : '';
        const thumb = typeof obj.thumbnail === 'string' ? obj.thumbnail.trim() : '';
        return {
          name,
          ...(thumb ? { thumbnail: thumb } : {}),
        };
      }
    }
  } catch {
    // Plain-text legacy room_meta
  }
  return { name: trimmed };
}

/** Serializes {@link RoomMeta} into a compact TOML string for `room_meta`. */
export function serializeRoomMeta(meta: RoomMeta): string {
  const clean: Record<string, string> = {};
  const name = meta.name?.trim() ?? '';
  const thumbnail = meta.thumbnail?.trim() ?? '';
  if (name) clean.name = name;
  if (thumbnail) clean.thumbnail = thumbnail;
  if (Object.keys(clean).length === 0) return '';
  return stringifyToml(clean);
}

/**
 * Encodes an arbitrary UTF-8 string (such as TOML metadata containing
 * Japanese filenames) into standard Base64 safely in both browsers and Node.
 */
export function encodeUtf8Base64(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = '';
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const chunk = bytes.subarray(i, i + chunkSize);
    binary += String.fromCharCode(...chunk);
  }
  return btoa(binary);
}
