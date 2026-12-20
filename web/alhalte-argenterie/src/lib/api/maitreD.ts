import { encodeUtf8Base64 } from '../resolvers';
import type {
  AuthResponse,
  RegisterPayload,
  RequirementResponse,
  RoomSummary,
  SessionInfo,
  UserProfile,
} from '../types';
import {
  type AlhalteHttpClient,
  type TomlRecord,
  parseUserProfile,
  toNumber,
} from './client';

/** `maitre-d` endpoint bindings (accounts, sessions, rooms). */
export function createMaitreDApi(client: AlhalteHttpClient) {
  return {
    /** `GET {base}/maitre-d/requirement` */
    async getRequirement(): Promise<RequirementResponse> {
      const parsed = await client.getToml('/maitre-d/requirement');
      const reg = (parsed.register ?? {}) as TomlRecord;
      const login = (parsed.login ?? {}) as TomlRecord;
      return {
        register: {
          username: String(reg.username ?? 'required:[a-z0-9_]{3,32}'),
          password: String(reg.password ?? 'required'),
          dispname: String(reg.dispname ?? 'required'),
          icon: String(reg.icon ?? 'optional:base64'),
        },
        login: {
          username: String(login.username ?? 'required:[a-z0-9_]{3,32}'),
          password: String(login.password ?? 'required'),
        },
      };
    },

    /** `POST {base}/maitre-d/register` */
    async register(payload: RegisterPayload): Promise<UserProfile> {
      const body: Record<string, unknown> = {
        username: payload.username,
        password: payload.password,
        dispname: payload.dispname,
      };
      if (payload.icon !== undefined && payload.icon !== '') {
        body.icon = payload.icon;
      }
      const parsed = await client.sendToml('POST', '/maitre-d/register', body);
      return parseUserProfile(parsed);
    },

    /** `POST {base}/maitre-d/auth` */
    async auth(username: string, password: string): Promise<AuthResponse> {
      const parsed = await client.sendToml('POST', '/maitre-d/auth', { username, password });
      return {
        ...parseUserProfile(parsed),
        session_id: String(parsed.session_id ?? ''),
        expired_at: toNumber(parsed.expired_at),
      };
    },

    /** `GET {base}/maitre-d/current` */
    async current(): Promise<SessionInfo> {
      const parsed = await client.getToml('/maitre-d/current');
      return {
        ...parseUserProfile(parsed),
        expired_at: toNumber(parsed.expired_at),
      };
    },

    /** `POST {base}/maitre-d/logout` */
    async logout(): Promise<void> {
      await client.request('POST', '/maitre-d/logout');
    },

    /** `PUT {base}/maitre-d/account` */
    async updateAccount(input: { dispname?: string; icon?: string }): Promise<SessionInfo> {
      const body: Record<string, unknown> = {};
      if (input.dispname !== undefined) body.dispname = input.dispname;
      if (input.icon !== undefined) body.icon = input.icon;
      const parsed = await client.sendToml('PUT', '/maitre-d/account', body);
      return {
        ...parseUserProfile(parsed),
        expired_at: toNumber(parsed.expired_at),
      };
    },

    /** `POST {base}/maitre-d/import-room` (Content-Type: application/zip) */
    async importRoom(
      zipBytes: Uint8Array | ArrayBuffer,
      roomMeta?: string,
    ): Promise<{ room_id: string }> {
      const body = zipBytes instanceof Uint8Array ? zipBytes : new Uint8Array(zipBytes);
      const headers: Record<string, string> = { 'Content-Type': 'application/zip' };
      if (roomMeta && roomMeta.trim().length > 0) {
        headers['X-Alhalte-Room-Meta'] = encodeUtf8Base64(roomMeta);
      }
      const res = await client.request('POST', '/maitre-d/import-room', {
        headers,
        body: new Blob([new Uint8Array(body)], { type: 'application/zip' }),
      });
      const parsed = await client.parseTomlResponse(res);
      return { room_id: String(parsed.room_id ?? '') };
    },

    /** `PUT {base}/maitre-d/room/{room}/meta` */
    async updateRoomMeta(roomId: string, roomMeta: string): Promise<void> {
      await client.sendToml('PUT', `/maitre-d/room/${encodeURIComponent(roomId)}/meta`, {
        room_meta: roomMeta,
      });
    },

    /** `DELETE {base}/maitre-d/room/{room}/delete` */
    async deleteRoom(roomId: string): Promise<void> {
      await client.request('DELETE', `/maitre-d/room/${encodeURIComponent(roomId)}/delete`);
    },

    /** `GET {base}/maitre-d/list` */
    async listRooms(): Promise<RoomSummary[]> {
      const parsed = await client.getToml('/maitre-d/list');
      const rooms = Array.isArray(parsed.rooms) ? parsed.rooms : [];
      return rooms.map((entry) => {
        const r = entry as TomlRecord;
        return {
          room_id: String(r.room_id ?? ''),
          room_meta: String(r.room_meta ?? ''),
        };
      });
    },

    /** `GET {base}/maitre-d/user/{username}` */
    async lookupUser(username: string): Promise<UserProfile> {
      const parsed = await client.getToml(`/maitre-d/user/${encodeURIComponent(username)}`);
      return parseUserProfile(parsed);
    },

    /** `POST {base}/maitre-d/users` */
    async resolveUsers(userIds: string[]): Promise<UserProfile[]> {
      if (userIds.length === 0) return [];
      const parsed = await client.sendToml('POST', '/maitre-d/users', { user_ids: userIds });
      const users = Array.isArray(parsed.users) ? parsed.users : [];
      return users.map((entry) => parseUserProfile(entry as TomlRecord));
    },
  };
}
