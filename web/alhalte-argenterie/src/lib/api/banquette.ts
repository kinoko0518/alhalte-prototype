import type {
  BanquetteNotifyEvent,
  CatchupMessageItem,
  ChannelAppendResult,
  EphemeralSendResponse,
  ManifestRecord,
  RoomMember,
  SnapshotItem,
  StateMutateResponse,
  StateReadResponse,
} from '../types';
import {
  type AlhalteHttpClient,
  type TomlRecord,
  decodeStateDeltaSet,
  normalizeIncrnHex,
  sanitizeTomlTable,
  toNumber,
  toOptionalString,
  toStringRecord,
} from './client';

/** `banquette` room actor endpoints (manifests, channels, states, snapshots, members, SSE). */
export function createBanquetteApi(client: AlhalteHttpClient) {
  return {
    /** `GET {base}/banquette/{room}/manifest/list` */
    async listManifests(roomId: string): Promise<ManifestRecord[]> {
      const parsed = await client.getToml(
        `/banquette/${encodeURIComponent(roomId)}/manifest/list`,
      );
      const manifests = Array.isArray(parsed.manifests) ? parsed.manifests : [];
      return manifests.map((entry) => {
        const m = entry as TomlRecord;
        return {
          manifest_id: String(m.manifest_id ?? ''),
          timestamp: toNumber(m.timestamp),
          body: String(m.body ?? ''),
        };
      });
    },

    /** `POST {base}/banquette/{room}/manifest/new` */
    async newManifest(roomId: string, tomlBody: string): Promise<{ manifest_id: string }> {
      const parsed = await client.sendToml(
        'POST',
        `/banquette/${encodeURIComponent(roomId)}/manifest/new`,
        tomlBody,
      );
      return { manifest_id: String(parsed.manifest_id ?? '') };
    },

    /** `PUT {base}/banquette/{room}/manifest/{hex}/set` */
    async setManifest(roomId: string, manifestId: string, tomlBody: string): Promise<void> {
      await client.sendToml(
        'PUT',
        `/banquette/${encodeURIComponent(roomId)}/manifest/${encodeURIComponent(manifestId)}/set`,
        tomlBody,
      );
    },

    /** `POST {base}/banquette/{room}/channel/{hex}/append` */
    async appendChannel(
      roomId: string,
      addrHex: string,
      payloadUtf8: string | Uint8Array,
    ): Promise<ChannelAppendResult> {
      const bodyBytes =
        typeof payloadUtf8 === 'string'
          ? new TextEncoder().encode(payloadUtf8)
          : new Uint8Array(payloadUtf8);
      const res = await client.request(
        'POST',
        `/banquette/${encodeURIComponent(roomId)}/channel/${encodeURIComponent(addrHex)}/append`,
        {
          headers: {
            'Content-Type': 'application/octet-stream',
          },
          body: bodyBytes,
        },
      );
      const parsed = await client.parseTomlResponse(res);
      return {
        head: String(parsed.head ?? ''),
        seq: toNumber(parsed.seq),
        timestamp: toNumber(parsed.timestamp),
        entropy: String(parsed.entropy ?? ''),
      };
    },

    /** `GET {base}/banquette/{room}/channel/{hex}/catchup?after={seq}` */
    async catchupChannel(
      roomId: string,
      addrHex: string,
      afterSeq = 0,
    ): Promise<CatchupMessageItem[]> {
      const parsed = await client.getToml(
        `/banquette/${encodeURIComponent(roomId)}/channel/${encodeURIComponent(addrHex)}/catchup?after=${Math.max(0, Math.trunc(afterSeq))}`,
      );
      const messages = Array.isArray(parsed.messages) ? parsed.messages : [];
      return messages.map((entry) => {
        const m = entry as TomlRecord;
        const item: CatchupMessageItem = {
          head: String(m.head ?? ''),
          seq: toNumber(m.seq),
          timestamp: toNumber(m.timestamp),
          entropy: String(m.entropy ?? ''),
          payload: typeof m.payload === 'string' ? m.payload : '',
        };
        const accountId = toOptionalString(m.account_id);
        if (accountId !== undefined) item.account_id = accountId;
        return item;
      });
    },

    /** `GET {base}/banquette/{room}/state/{hex}/read` */
    async readState(roomId: string, addrHex: string): Promise<StateReadResponse> {
      const parsed = await client.getToml(
        `/banquette/${encodeURIComponent(roomId)}/state/${encodeURIComponent(addrHex)}/read`,
      );
      return {
        incrn: normalizeIncrnHex(parsed.incrn),
        seq: toNumber(parsed.seq),
        entries: toStringRecord(parsed.entries),
      };
    },

    /** `POST {base}/banquette/{room}/state/{hex}/mutate` */
    async mutateState(
      roomId: string,
      addrHex: string,
      setMap: Record<string, unknown>,
      deleteKeys: string[] = [],
    ): Promise<StateMutateResponse> {
      const parsed = await client.sendToml(
        'POST',
        `/banquette/${encodeURIComponent(roomId)}/state/${encodeURIComponent(addrHex)}/mutate`,
        {
          set: sanitizeTomlTable(setMap),
          delete: deleteKeys,
        },
      );
      return {
        incrn: normalizeIncrnHex(parsed.incrn),
        seq: toNumber(parsed.seq),
      };
    },

    /** `POST {base}/banquette/{room}/state/{hex}/snapshot/take` */
    async takeSnapshot(
      roomId: string,
      addrHex: string,
      keys: string[],
    ): Promise<{ snap: number }> {
      const parsed = await client.sendToml(
        'POST',
        `/banquette/${encodeURIComponent(roomId)}/state/${encodeURIComponent(addrHex)}/snapshot/take`,
        { keys },
      );
      return { snap: toNumber(parsed.snap) };
    },

    /** `POST {base}/banquette/{room}/state/{hex}/snapshot/get` */
    async getSnapshots(
      roomId: string,
      addrHex: string,
      snaps: number[],
    ): Promise<SnapshotItem[]> {
      if (snaps.length === 0) return [];
      const parsed = await client.sendToml(
        'POST',
        `/banquette/${encodeURIComponent(roomId)}/state/${encodeURIComponent(addrHex)}/snapshot/get`,
        { snaps },
      );
      const list = Array.isArray(parsed.snapshots) ? parsed.snapshots : [];
      return list.map((entry) => {
        const s = entry as TomlRecord;
        return {
          snap: toNumber(s.snap),
          entries: toStringRecord(s.entries),
        };
      });
    },

    /** `POST {base}/banquette/{room}/ephemeral/{hex}/send` */
    async sendEphemeral(
      roomId: string,
      addrHex: string,
      payload: string | TomlRecord,
    ): Promise<EphemeralSendResponse> {
      const parsed = await client.sendToml(
        'POST',
        `/banquette/${encodeURIComponent(roomId)}/ephemeral/${encodeURIComponent(addrHex)}/send`,
        typeof payload === 'string' ? payload : sanitizeTomlTable(payload),
      );
      return {
        timestamp: toNumber(parsed.timestamp),
      };
    },

    /** `GET {base}/banquette/{room}/members` */
    async listRoomMembers(roomId: string): Promise<RoomMember[]> {
      const parsed = await client.getToml(`/banquette/${encodeURIComponent(roomId)}/members`);
      const list = Array.isArray(parsed.members) ? (parsed.members as TomlRecord[]) : [];
      return list
        .map((item) => ({
          user_id: String(item.user_id ?? '').trim().toLowerCase(),
          active: Boolean(item.active),
        }))
        .filter((m) => m.user_id.length > 0);
    },

    /** Synchronous URL builder for `GET {base}/banquette/{room}/backup`. */
    backupUrl(roomId: string): string {
      return client.url(`/banquette/${encodeURIComponent(roomId)}/backup`);
    },

    /** Downloads the room backup ZIP archive (`GET {base}/banquette/{room}/backup`). */
    async downloadBackup(roomId: string): Promise<Blob> {
      const res = await client.request('GET', `/banquette/${encodeURIComponent(roomId)}/backup`);
      return res.blob();
    },

    /**
     * Subscribes to `GET {base}/banquette/{room}/notify` via `EventSource`
     * with `withCredentials: true`. Returns an unsubscribe function.
     */
    subscribeNotify(
      roomId: string,
      onEvent: (event: BanquetteNotifyEvent) => void,
      onError?: (err: Event) => void,
      onReconnect?: () => void,
    ): () => void {
      const es = new EventSource(
        client.url(`/banquette/${encodeURIComponent(roomId)}/notify`),
        { withCredentials: true },
      );
      let hasOpened = false;

      const handleOpen = () => {
        if (hasOpened) {
          onReconnect?.();
        } else {
          hasOpened = true;
        }
      };

      const bindJson = (
        eventName: string,
        parse: (data: Record<string, unknown>) => BanquetteNotifyEvent,
      ): [string, EventListener] => {
        const listener = ((evt: MessageEvent<string>) => {
          try {
            onEvent(parse(JSON.parse(evt.data) as Record<string, unknown>));
          } catch {
            // Ignore malformed SSE payload
          }
        }) as EventListener;
        es.addEventListener(eventName, listener);
        return [eventName, listener];
      };

      const listeners: Array<[string, EventListener]> = [
        bindJson('channel_head', (d) => ({
          type: 'channel_head',
          channel: String(d.channel ?? ''),
          head: String(d.head ?? ''),
        })),
        bindJson('state_delta', (d) => ({
          type: 'state_delta',
          state: String(d.state ?? ''),
          incrn: normalizeIncrnHex(d.incrn),
          seq: toNumber(d.seq),
          set: decodeStateDeltaSet(d.set),
          delete: Array.isArray(d.delete) ? d.delete.map(String) : [],
        })),
        bindJson('ephemeral', (d) => {
          const accountId = toOptionalString(d.account_id)?.trim().toLowerCase();
          return {
            type: 'ephemeral',
            ephemeral: String(d.ephemeral ?? '').toLowerCase(),
            ...(accountId ? { account_id: accountId } : {}),
            timestamp: toNumber(d.timestamp),
            payload: typeof d.payload === 'string' ? d.payload : '',
          };
        }),
        bindJson('manifest_new', (d) => ({
          type: 'manifest_new',
          manifest_id: String(d.manifest_id ?? ''),
          timestamp: toNumber(d.timestamp),
        })),
        bindJson('manifest_set', (d) => ({
          type: 'manifest_set',
          manifest_id: String(d.manifest_id ?? ''),
          timestamp: toNumber(d.timestamp),
        })),
        bindJson('member_presence', (d) => ({
          type: 'member_presence',
          user_id: String(d.user_id ?? '').trim().toLowerCase(),
          active: Boolean(d.active),
        })),
      ];

      es.addEventListener('open', handleOpen);
      if (onError) {
        es.addEventListener('error', onError);
      }

      return () => {
        es.removeEventListener('open', handleOpen);
        for (const [name, fn] of listeners) {
          es.removeEventListener(name, fn);
        }
        if (onError) {
          es.removeEventListener('error', onError);
        }
        es.close();
      };
    },
  };
}
