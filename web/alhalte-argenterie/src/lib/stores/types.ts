import type { JargonScript } from '../jargon';
import type { AuthMap } from '../roomAuth';
import type {
  CharacterEmotionEntry,
  CharacterParameterEntry,
  CharacterStatusEntry,
  FieldPieceItem,
  MessageAttachment,
  Vec2,
  Vec3,
} from '../types';

export interface SendMessageOptions {
  speaker?: string;
  characterId?: string;
  emotion?: string;
  replyTo?: string;
  attachments?: MessageAttachment[];
  staging?: string;
  scripts?: JargonScript[];
}

export interface CreateSceneOptions {
  parents?: string[];
  copyTabletopFrom?: string;
  tabs?: string[];
  isSecret?: boolean;
  allowedUserIds?: string[];
  assignedUserIds?: string[];
  initialPieces?: Array<Omit<FieldPieceItem, 'id'> & { id?: string }>;
}

export interface SplitSceneTargetSpec {
  name?: string;
  isSecret?: boolean;
  templateSceneId?: string | null;
  userIds: string[];
}

export interface CreateCharacterInput {
  name: string;
  picture?: string;
  icon?: string;
  hideStatus?: boolean;
  initiative?: number | null;
  statuses?: CharacterStatusEntry[];
  parameters?: CharacterParameterEntry[];
  emotions?: CharacterEmotionEntry[];
  memo?: string;
  refUrl?: string;
  chatPalette?: string[];
}

export interface UpdateCharacterStatusInput {
  initiative?: number | null;
  statuses?: CharacterStatusEntry[];
  parameters?: CharacterParameterEntry[];
}

export interface UpdateRoomAuthInput {
  rAuth?: AuthMap;
  postmask?: AuthMap;
}

export interface CreateTabOptions {
  secret?: boolean;
  defaultAuth?: number;
  allowedUsers?: string[];
  /** Explicit `c-auth` table; overrides `secret`/`defaultAuth`/`allowedUsers` when provided. */
  auth?: AuthMap;
}

export interface UpdateTabSettingsInput {
  name?: string;
  auth?: AuthMap;
}

export interface PendingStateDelta {
  incrn: string;
  seq: number;
  set: Record<string, string>;
  delete: string[];
}

export interface StateCacheEntry {
  incrn: string;
  seq: number;
  entries: Record<string, string>;
  awaitingRead: boolean;
  pendingDeltas: PendingStateDelta[];
}

export type PlacePieceOptions = { pos?: Partial<Vec3>; size?: Partial<Vec2> };
