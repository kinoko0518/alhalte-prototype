/**
 * Core TypeScript types for Alhalte v2 Argenterie.
 * Matches `ARCHITECTURE.md`, `alhalte-core`, `alhalte-maitre-d`, `alhalte-banquette`,
 * `orfevre`, and `jargon` VM specifications.
 */

/** Public user profile returned by `maitre-d`. */
export interface UserProfile {
  user_id: string;
  username: string;
  dispname: string;
  icon?: string;
}

/** Current authenticated session info returned by `GET /maitre-d/current`. */
export interface SessionInfo extends UserProfile {
  expired_at: number;
}

/** Authentication response returned by `POST /maitre-d/auth`. */
export interface AuthResponse extends SessionInfo {
  session_id: string;
}

/** Registration requirements returned by `GET /maitre-d/requirement`. */
export interface RequirementResponse {
  register: {
    username: string;
    password: string;
    dispname: string;
    icon: string;
  };
  login: {
    username: string;
    password: string;
  };
}

/** Payload for `POST /maitre-d/register`. */
export interface RegisterPayload {
  username: string;
  password: string;
  dispname: string;
  icon?: string;
}

/** Room summary returned by `GET /maitre-d/list`. */
export interface RoomSummary {
  room_id: string;
  room_meta: string;
}

/** Room member presence entry returned by `GET /banquette/{room}/members`. */
export interface RoomMember {
  user_id: string;
  active: boolean;
}

/** Owned content-addressed blob metadata returned by `GET /cellar/list`. */
export interface OwnedTin {
  tin_id: string;
  timestamp: number;
  size: number;
  meta?: string;
}

/** Parsed TOML metadata stored in `cellar` for an owned tin. */
export interface TinMeta {
  filename?: string;
  mimetype?: string;
  [key: string]: unknown;
}

/** Result returned by `POST /cellar/store`. */
export interface CellarStoreResult {
  tin_id: string;
  size: number;
}

/** Raw manifest record returned by `GET /banquette/{room}/manifest/list`. */
export interface ManifestRecord {
  manifest_id: string;
  timestamp: number;
  body: string;
}

/**
 * 3-bit `rwo` permission table (`default` + per-UserId overrides),
 * or 8-bit `postmask` table (`(pad:1|OR:3)<<4 | (pad:1|AND:3)`).
 */
export interface AuthMap {
  default: number;
  users: Record<string, number>;
}

/** Standard room role presets defined by `alhalte-core`. */
export type RoomRolePreset = 'gm' | 'pl' | 'spectator' | 'omniscient' | 'denied';

/** Declared `[[state]]`, `[[channel]]`, or `[[ephemeral]]` entry inside a manifest. */
export interface ManifestResourceEntry {
  binding: string;
  ptr: number;
  auth: AuthMap;
  addrHex: string;
}

/** Parsed representation of a room manifest TOML document. */
export interface ParsedManifest {
  manifestId: string;
  manifestNum: number;
  timestamp: number;
  rawBody: string;
  scheme?: string;
  parents: string[];
  metaAuth?: AuthMap;
  roomAuth?: AuthMap;
  postmask?: AuthMap;
  states: ManifestResourceEntry[];
  channels: ManifestResourceEntry[];
  ephemerals: ManifestResourceEntry[];
  extraMeta: Record<string, unknown>;
}

/** 2D dimensions in tabletop logical units. */
export interface Vec2 {
  x: number;
  y: number;
}

/** 3D position `(x, y, z-index)` in tabletop logical units. */
export interface Vec3 {
  x: number;
  y: number;
  z: number;
}

/** Common spatial and lock properties shared by tabletop panels and pieces. */
export interface FieldItemBase {
  id: string;
  locked: boolean;
  size: Vec2;
  pos: Vec3;
}

/** Screen / field panel item stored in a scene tabletop state. */
export interface FieldPanelItem extends FieldItemBase {
  mimetype: string;
  tin: string;
}

/** Character token / piece item placed on a scene tabletop. */
export interface FieldPieceItem extends FieldItemBase {
  linkedTo: string;
}

/** BGM audio track attached to a scene. */
export interface BgmTrack {
  id: string;
  mimetype: string;
  tin: string;
  name?: string;
}

/** Scene foreground image metadata (`bgi.*`, pans/zooms with board). */
export interface BackgroundImage {
  mimetype: string;
  tin: string;
  size: Vec2;
}

/** Static full-screen blurred background image metadata (`bg.*`). */
export interface BackdropImage {
  mimetype: string;
  tin: string;
}

/** Character mutable status bar/counter entry. */
export interface CharacterStatusEntry {
  label: string;
  value: number;
  max?: number;
}

/** Character parameter entry (read-only attribute such as STR/DEX). */
export interface CharacterParameterEntry {
  label: string;
  value: string | number | boolean;
}

/** Character emotion / facial expression icon entry. */
export interface CharacterEmotionEntry {
  label: string;
  icon?: string;
}

/** Resolved view of an `argenterie.character` manifest and its states. */
export interface CharacterView {
  manifestId: string;
  profileStateAddr: string;
  statusStateAddr: string;
  secretStateAddr: string;
  ownerUserIds: string[];
  name: string;
  picture?: string;
  icon?: string;
  canReadStatus: boolean;
  canWriteStatus: boolean;
  initiative: number | null;
  statuses: CharacterStatusEntry[];
  parameters: CharacterParameterEntry[];
  emotions: CharacterEmotionEntry[];
  memo: string;
  refUrl: string;
  chatPalette: string[];
}

/** Descriptor for a log tab channel (`argenterie.scene.log.<tab>`). */
export interface LogTabRef {
  name: string;
  addrHex: string;
  binding: string;
  isGlobal: boolean;
  manifestId: string;
  channelPtr: number;
  canRead: boolean;
  canWrite: boolean;
  isOwner: boolean;
}

/** Resolved view of an `argenterie.scene` manifest (or lobby manifest 0). */
export interface SceneView {
  manifestId: string;
  name: string;
  isLobby: boolean;
  tabletopStateAddr: string;
  parents: string[];
  userIds: string[];
  localTabs: LogTabRef[];
  panels: FieldPanelItem[];
  pieces: FieldPieceItem[];
  bgms: BgmTrack[];
  bgi?: BackgroundImage;
  bg?: BackdropImage;
}

/** Resolved view of an `argenterie.template` manifest and its saved tabletop snapshot. */
export interface TabletopTemplateView {
  manifestId: string;
  name: string;
  tabletopStateAddr: string;
  panels: FieldPanelItem[];
  pieces: FieldPieceItem[];
  bgms: BgmTrack[];
  bgi?: BackgroundImage;
  bg?: BackdropImage;
  canWrite: boolean;
  canDelete: boolean;
}

/** Structured message attachment entry stored under `[[message.attachments]]`. */
export interface MessageAttachment {
  tin: string;
  name: string;
  mime?: string;
}

/** Resolved chat message in a log tab channel. */
export interface ChatMessage {
  head: string;
  seq: number;
  timestamp: number;
  entropy: string;
  userId: string;
  characterId?: string;
  speaker: string;
  /** Icon tin/URL locked at send time (`''` means explicitly no icon at send time). */
  icon?: string;
  /** Standing picture tin/URL locked at send time for NovelLayer. */
  picture?: string;
  emotion?: string;
  content: string;
  /** Jargon-evaluated `Generast` AST nodes (shared by live view & HTML export). */
  ast: GenerastNode[];
  renderedHtml: string;
  /** Resolved state lock snapshots keyed by 64-bit state address hex. */
  locks?: Record<string, Record<string, string>>;
  /** Jargon extension `TinId` pipeline locked at send time. */
  extensions?: string[];
  staging?: string;
  replyTo?: string;
  attachments: MessageAttachment[];
  deleted: boolean;
  edited: boolean;
}

/** `Generast` rich-text AST node matching `orfevre::carte::GenerastNode` and `jargon/lib/generast.luau`. */
export type GenerastNode =
  | { type: 'Text'; text: string }
  | { type: 'Bold'; children: GenerastNode[] }
  | { type: 'Italic'; children: GenerastNode[] }
  | { type: 'Size'; scale: number; children: GenerastNode[] }
  | { type: 'TextColor'; rgba: number; children: GenerastNode[] }
  | { type: 'Ruby'; ruby: string; children: GenerastNode[] }
  | { type: 'Boten'; children: GenerastNode[] }
  | { type: 'Bosen'; children: GenerastNode[] }
  | { type: 'Indent'; count: number; children: GenerastNode[] }
  | { type: 'LowFlying'; count: number; children: GenerastNode[] }
  | { type: 'Wrap'; count: number; children: GenerastNode[] }
  | { type: 'Pill'; rgba: number; children: GenerastNode[] }
  | { type: 'Freeze'; children: GenerastNode[] };

/** Result returned by `POST /banquette/{room}/channel/{hex}/append`. */
export interface ChannelAppendResult {
  head: string;
  seq: number;
  timestamp: number;
  entropy: string;
}

/** Single message item returned by `GET /banquette/{room}/channel/{hex}/catchup`. */
export interface CatchupMessageItem {
  head: string;
  seq: number;
  timestamp: number;
  entropy: string;
  account_id?: string;
  payload: string;
}

/** Response returned by `GET /banquette/{room}/state/{hex}/read`. */
export interface StateReadResponse {
  incrn: string;
  seq: number;
  entries: Record<string, string>;
}

/** Response returned by `POST /banquette/{room}/state/{hex}/mutate`. */
export interface StateMutateResponse {
  incrn: string;
  seq: number;
}

/** Single snapshot item returned by `POST /banquette/{room}/state/{hex}/snapshot/get`. */
export interface SnapshotItem {
  snap: number;
  entries: Record<string, string>;
}

/** Response returned by `POST /banquette/{room}/ephemeral/{hex}/send`. */
export interface EphemeralSendResponse {
  timestamp: number;
}

/** Active typer indicator entry tracked per channel from `ephemeral` SSE events. */
export interface TypingUserInfo {
  key: string;
  userId?: string;
  name: string;
  expiresAt: number;
}

/** Real-time SSE notification event emitted by `GET /banquette/{room}/notify`. */
export type BanquetteNotifyEvent =
  | {
      type: 'channel_head';
      channel: string;
      head: string;
    }
  | {
      type: 'state_delta';
      state: string;
      incrn: string;
      seq: number;
      set: Record<string, string>;
      delete: string[];
    }
  | {
      type: 'ephemeral';
      ephemeral: string;
      account_id?: string;
      timestamp: number;
      payload: string;
    }
  | {
      type: 'manifest_new';
      manifest_id: string;
      timestamp: number;
    }
  | {
      type: 'manifest_set';
      manifest_id: string;
      timestamp: number;
    }
  | {
      type: 'member_presence';
      user_id: string;
      active: boolean;
    };
