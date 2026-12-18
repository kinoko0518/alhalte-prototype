/** LocalStorage-backed client cache for recent rooms. */

export const RECENT_ROOMS_STORAGE_KEY = 'alhalte:recent-rooms:v1';
export const MAX_STORED_RECENT_ROOMS = 16;

export interface RecentRoomEntry {
  roomId: string;
  name: string;
  thumbnail?: string;
  visitedAt: number;
}

export interface RecordRecentRoomInput {
  roomId: string;
  name?: string;
  thumbnail?: string | null;
  visitedAt?: number;
}

function getStorage(storage?: Pick<Storage, 'getItem' | 'setItem'> | null): Pick<Storage, 'getItem' | 'setItem'> | null {
  if (storage !== undefined) return storage;
  if (typeof window === 'undefined') return null;
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

function normalizeEntry(raw: unknown): RecentRoomEntry | null {
  if (!raw || typeof raw !== 'object') return null;
  const obj = raw as Record<string, unknown>;
  const roomId = typeof obj.roomId === 'string' ? obj.roomId.trim() : '';
  if (!roomId) return null;
  const name = typeof obj.name === 'string' ? obj.name.trim() : '';
  const thumbnail =
    typeof obj.thumbnail === 'string' && obj.thumbnail.trim().length > 0
      ? obj.thumbnail.trim()
      : undefined;
  const visitedAt =
    typeof obj.visitedAt === 'number' && Number.isFinite(obj.visitedAt) ? obj.visitedAt : 0;
  return {
    roomId,
    name: name || '名称未設定の部屋',
    ...(thumbnail ? { thumbnail } : {}),
    visitedAt,
  };
}

/** Loads recently visited rooms sorted by `visitedAt` descending. */
export function loadRecentRooms(
  storage?: Pick<Storage, 'getItem' | 'setItem'> | null,
): RecentRoomEntry[] {
  const store = getStorage(storage);
  if (!store) return [];
  try {
    const raw = store.getItem(RECENT_ROOMS_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const dedup = new Map<string, RecentRoomEntry>();
    for (const item of parsed) {
      const norm = normalizeEntry(item);
      if (!norm) continue;
      const existing = dedup.get(norm.roomId);
      if (!existing || norm.visitedAt > existing.visitedAt) {
        dedup.set(norm.roomId, norm);
      }
    }
    return [...dedup.values()]
      .sort((a, b) => b.visitedAt - a.visitedAt)
      .slice(0, MAX_STORED_RECENT_ROOMS);
  } catch {
    return [];
  }
}

function saveRecentRooms(
  entries: RecentRoomEntry[],
  storage?: Pick<Storage, 'getItem' | 'setItem'> | null,
): void {
  const store = getStorage(storage);
  if (!store) return;
  try {
    store.setItem(
      RECENT_ROOMS_STORAGE_KEY,
      JSON.stringify(entries.slice(0, MAX_STORED_RECENT_ROOMS)),
    );
  } catch {
    // Ignore storage quota or private-mode errors
  }
}

/** Records (or updates) a visited room at the top of the recent rooms cache. */
export function recordRecentRoom(
  input: RecordRecentRoomInput,
  storage?: Pick<Storage, 'getItem' | 'setItem'> | null,
): RecentRoomEntry[] {
  const roomId = input.roomId.trim();
  if (!roomId) return loadRecentRooms(storage);

  const existing = loadRecentRooms(storage);
  const prev = existing.find((item) => item.roomId === roomId);
  const nextName = input.name?.trim() || prev?.name || '名称未設定の部屋';
  const nextThumb =
    input.thumbnail !== undefined
      ? input.thumbnail?.trim() || undefined
      : prev?.thumbnail;

  const entry: RecentRoomEntry = {
    roomId,
    name: nextName,
    ...(nextThumb ? { thumbnail: nextThumb } : {}),
    visitedAt: input.visitedAt ?? Date.now(),
  };

  const next = [entry, ...existing.filter((item) => item.roomId !== roomId)].slice(
    0,
    MAX_STORED_RECENT_ROOMS,
  );
  saveRecentRooms(next, storage);
  return next;
}

/** Removes a room from the recent rooms cache (e.g. after room deletion). */
export function removeRecentRoom(
  roomId: string,
  storage?: Pick<Storage, 'getItem' | 'setItem'> | null,
): RecentRoomEntry[] {
  const cleanId = roomId.trim();
  const next = loadRecentRooms(storage).filter((item) => item.roomId !== cleanId);
  saveRecentRooms(next, storage);
  return next;
}

/**
 * Computes how many recent-room cards fit into at most 2 rows of the responsive
 * `.rooms-grid` (`grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 16px`).
 */
export function computeMaxRecentRoomsForTwoRows(
  gridWidthPx: number,
  minColumnWidthPx = 220,
  gapPx = 16,
  fallbackColumns = 4,
): number {
  if (!Number.isFinite(gridWidthPx) || gridWidthPx <= 0) {
    return Math.max(1, fallbackColumns) * 2;
  }
  const cols = Math.max(1, Math.floor((gridWidthPx + gapPx) / (minColumnWidthPx + gapPx)));
  return cols * 2;
}
