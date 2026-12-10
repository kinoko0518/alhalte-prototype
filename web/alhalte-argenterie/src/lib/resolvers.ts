import type { AlhalteApi } from './api';
import type { CharacterView, UserProfile } from './types';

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
