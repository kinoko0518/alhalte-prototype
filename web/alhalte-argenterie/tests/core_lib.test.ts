import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { parse as parseToml, stringify as stringifyToml } from 'smol-toml';
import { AlhalteApi, AlhalteApiError } from '../src/lib/api';
import {
  DEFAULT_SEED_ARGB,
  applyMaterialYouFromArgb,
  applyMaterialYouFromImageUrl,
  extractSeedArgbFromPixels,
  setColorThemeMode,
} from '../src/lib/materialYou';
import {
  buildMetroGraph,
  convertCcfoliaCharacter,
  exportRoomHtml,
  exportSceneHtml,
  flattenToml,
  renderGenerastHtml,
  unflattenToml,
} from '../src/lib/orfevre';
import {
  OFFICIAL_JARGON_PRESETS,
  declareJargon,
  executeJargon,
  loadOfficialJargon,
} from '../src/lib/jargon';
import {
  PERM_ALL,
  PERM_OWNERSHIP,
  PERM_READ,
  PERM_READ_WRITE,
  POSTMASK_ALLOW_ALL,
  POSTMASK_OMNISCIENT_SPECTATOR,
  POSTMASK_PASSTHROUGH,
  POSTMASK_SPECTATOR,
  createRoomStore,
  detectRolePreset,
  evalCAuth,
  evalRAuth,
  parseManifestRecord,
  rolePresetValues,
  sortCharactersByInitiative,
} from '../src/lib/roomStore.svelte';
import type { CharacterView } from '../src/lib/types';

describe('AlhalteApi (api.ts)', () => {
  // spec: ARCHITECTURE.md#セッション・Cookie・CSRF / maitre-d / cellar / banquette
  it('sends credentials: include and X-Alhalte-CSRF: 1 on mutating requests and parses TOML', async () => {
    const calls: Array<{ url: string; init: RequestInit }> = [];
    const mockFetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      calls.push({ url, init: init ?? {} });

      if (url.endsWith('/maitre-d/auth')) {
        return new Response(
          stringifyToml({
            session_id: 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',
            user_id: '11111111111111111111111111111111',
            username: 'alice',
            dispname: 'Alice',
            expired_at: 1900000000,
          }),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.endsWith('/maitre-d/user/bob')) {
        return new Response(
          stringifyToml({
            user_id: '22222222222222222222222222222222',
            username: 'bob',
            dispname: 'Bob',
          }),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.endsWith('/maitre-d/users')) {
        return new Response(
          stringifyToml({
            users: [
              {
                user_id: '11111111111111111111111111111111',
                username: 'alice',
                dispname: 'Alice',
              },
              {
                user_id: '22222222222222222222222222222222',
                username: 'bob',
                dispname: 'Bob',
              },
            ],
          }),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.endsWith('/banquette/room1/state/0000000100000001/mutate')) {
        return new Response(
          stringifyToml({ incrn: '0123456789abcdef', seq: 4 }),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.endsWith('/cellar/deadbeef/abandon')) {
        return new Response(null, { status: 204 });
      }
      return new Response('', { status: 404 });
    });

    const api = new AlhalteApi({ baseUrl: 'https://vtt.example', fetchImpl: mockFetch as typeof fetch });

    const authRes = await api.auth('alice', 'secret-pw');
    expect(authRes.username).toBe('alice');
    expect(authRes.session_id).toBe('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa');

    const authCall = calls[0];
    expect(authCall.init.credentials).toBe('include');
    expect((authCall.init.headers as Record<string, string>)['X-Alhalte-CSRF']).toBe('1');
    expect(parseToml(String(authCall.init.body))).toEqual({
      username: 'alice',
      password: 'secret-pw',
    });

    const bob = await api.lookupUser('bob');
    expect(bob.dispname).toBe('Bob');
    const lookupCall = calls[1];
    expect(lookupCall.init.method).toBe('GET');
    expect(lookupCall.init.credentials).toBe('include');
    expect((lookupCall.init.headers as Record<string, string>)['X-Alhalte-CSRF']).toBeUndefined();

    const batch = await api.resolveUsers([
      '11111111111111111111111111111111',
      '22222222222222222222222222222222',
    ]);
    expect(batch).toHaveLength(2);
    expect(parseToml(String(calls[2].init.body))).toEqual({
      user_ids: [
        '11111111111111111111111111111111',
        '22222222222222222222222222222222',
      ],
    });

    // Empty resolveUsers skips HTTP roundtrip
    expect(await api.resolveUsers([])).toEqual([]);
    expect(calls).toHaveLength(3);

    const mutateRes = await api.mutateState(
      'room1',
      '0000000100000001',
      { hp: 12, name: 'Hero' },
      ['old_key'],
    );
    expect(mutateRes).toEqual({ incrn: '0123456789abcdef', seq: 4 });
    expect((calls[3].init.headers as Record<string, string>)['X-Alhalte-CSRF']).toBe('1');
    expect(parseToml(String(calls[3].init.body))).toEqual({
      set: { hp: 12, name: 'Hero' },
      delete: ['old_key'],
    });

    await api.abandon('deadbeef');
    expect(calls[4].init.method).toBe('DELETE');
    expect((calls[4].init.headers as Record<string, string>)['X-Alhalte-CSRF']).toBe('1');

    expect(api.downloadUrl('abcd1234')).toBe('https://vtt.example/cellar/abcd1234/download');
    expect(api.backupUrl('room1')).toBe('https://vtt.example/banquette/room1/backup');
  });

  it('handles cellar claim 404 as false and throws AlhalteApiError on server errors', async () => {
    const mockFetch = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith('/cellar/missing/claim')) {
        return new Response('not found', { status: 404 });
      }
      if (url.endsWith('/cellar/present/claim')) {
        return new Response('', { status: 200 });
      }
      return new Response('forbidden', { status: 403 });
    });

    const api = new AlhalteApi({ fetchImpl: mockFetch as typeof fetch });
    expect(await api.claim('missing')).toBe(false);
    expect(await api.claim('present')).toBe(true);
    await expect(api.listRooms()).rejects.toBeInstanceOf(AlhalteApiError);
  });
});

describe('Material You theme extraction (materialYou.ts)', () => {
  beforeEach(() => {
    document.documentElement.removeAttribute('style');
    delete document.documentElement.dataset.theme;
  });

  // spec: ARCHITECTURE.md#Argenterie / SKILL.md#Theme
  it('applies light-dark() --np-color-* tokens from ARGB seed onto documentElement', () => {
    const tokens = applyMaterialYouFromArgb(0xff3b6ea5);

    expect(tokens['--np-color-primary']).toMatch(/^light-dark\(#[0-9a-f]{6}, #[0-9a-f]{6}\)$/);
    expect(document.documentElement.style.getPropertyValue('--np-color-primary')).toBe(
      tokens['--np-color-primary'],
    );
    expect(document.documentElement.style.getPropertyValue('--np-color-surface')).toMatch(
      /^light-dark\(/,
    );
    expect(
      document.documentElement.style.getPropertyValue('--np-color-surface-container-high'),
    ).toMatch(/^light-dark\(/);
    expect(document.documentElement.style.getPropertyValue('--np-color-outline-variant')).toMatch(
      /^light-dark\(/,
    );
  });

  it('extracts seed ARGB from pixels and falls back to #4f6d8c when URL is null', async () => {
    const redPixels = new Uint8ClampedArray([
      210, 40, 60, 255,
      215, 45, 65, 255,
      205, 35, 55, 255,
      220, 50, 70, 255,
    ]);
    const extracted = extractSeedArgbFromPixels(redPixels);
    expect(extracted).not.toBe(0);

    const transparentPixels = new Uint8ClampedArray([0, 0, 0, 0]);
    expect(extractSeedArgbFromPixels(transparentPixels)).toBe(DEFAULT_SEED_ARGB);

    const applied = await applyMaterialYouFromImageUrl(null);
    expect(applied).toBe(DEFAULT_SEED_ARGB);
    expect(document.documentElement.style.getPropertyValue('--np-color-primary')).toContain(
      'light-dark(',
    );

    setColorThemeMode('dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
    setColorThemeMode('auto');
    expect(document.documentElement.dataset.theme).toBeUndefined();
  });
});

describe('orfevre wrapper & fallback (orfevre.ts)', () => {
  // spec: ARCHITECTURE.md#orfevre cuisinier / hotesse / exotique / carte
  it('renders Generast AST nodes to XSS-safe HTML', async () => {
    const html = await renderGenerastHtml([
      { type: 'Text', text: '<script>alert(1)</script>' },
      { type: 'Bold', children: [{ type: 'Text', text: 'Critical' }] },
      { type: 'Ruby', ruby: 'かんじ', children: [{ type: 'Text', text: '漢字' }] },
      { type: 'Boten', children: [{ type: 'Text', text: '強調' }] },
      { type: 'Pill', rgba: 0x00ff0080, children: [{ type: 'Text', text: 'OK' }] },
    ]);

    expect(html).toContain('&lt;script&gt;alert(1)&lt;/script&gt;');
    expect(html).not.toContain('<script>');
    expect(html).toContain('<strong>Critical</strong>');
    expect(html).toContain('<ruby>漢字<rt>かんじ</rt></ruby>');
    expect(html).toContain('<span class="alht-boten">強調</span>');
    expect(html).toContain('background-color:rgba(0, 255, 0, 0.502)');
  });

  it('builds chronological metro DAG with branching and merge lane reuse', async () => {
    const graph = await buildMetroGraph([
      { manifest_id: '00000001', name: 'Prologue', parents: [], first_message_timestamp: 100 },
      {
        manifest_id: '00000002',
        name: 'Route A',
        parents: ['00000001'],
        first_message_timestamp: 200,
      },
      {
        manifest_id: '00000003',
        name: 'Route B',
        parents: ['00000001'],
        first_message_timestamp: 300,
      },
      {
        manifest_id: '00000004',
        name: 'Merge',
        parents: ['00000002', '00000003'],
        first_message_timestamp: 400,
      },
    ]);

    expect(graph.lane_count).toBe(2);
    expect(graph.nodes.map((n) => [n.manifest_id, n.row, n.lane])).toEqual([
      ['00000001', 0, 0],
      ['00000002', 1, 0],
      ['00000003', 2, 1],
      ['00000004', 3, 0],
    ]);
    expect(graph.edges).toHaveLength(4);
  });

  it('converts CCFOLIA character JSON and flattens/unflattens TOML', async () => {
    const converted = await convertCcfoliaCharacter({
      kind: 'character',
      data: {
        name: '探索者太郎',
        memo: '探偵',
        initiative: 12,
        hideStatus: true,
        commands: 'CCB<=70 【目星】',
        status: [{ label: 'HP', value: 11, max: 12 }],
        params: [{ label: 'STR', value: '13' }],
      },
    });

    expect(converted.name).toBe('探索者太郎');
    expect(converted.hide_status).toBe(true);
    expect(converted.profile_toml).toContain('[argenterie.character]');
    expect(converted.status_toml).toContain('[argenterie.status');

    const flat = await flattenToml(converted.status_toml);
    expect(flat['argenterie.status.initiative']).toBe('12');
    expect(flat['argenterie.status.HP.value']).toBe('11');

    const roundTrip = await unflattenToml(flat);
    const parsed = parseToml(roundTrip) as {
      argenterie: { status: { initiative: number; HP: { value: number } } };
    };
    expect(parsed.argenterie.status.initiative).toBe(12);
    expect(parsed.argenterie.status.HP.value).toBe(11);

    const sceneHtml = await exportSceneHtml(
      { manifest_id: '00000001', name: '導入', first_message_timestamp: 100, tabs: [] },
      [],
    );
    expect(sceneHtml).toContain('導入');

    const roomHtml = await exportRoomHtml({
      room_id: '00000000000000000000000000000001',
      name: '館',
      scenes: [{ manifest_id: '00000001', name: '導入', first_message_timestamp: 100, tabs: [] }],
    });
    expect(roomHtml).toContain('<svg');
  });
});

describe('Jargon preset registry & WASM VM (jargon.ts)', () => {
  // spec: ARCHITECTURE.md#Jargon
  it('registers all 5 official Jargon presets and runs declare/execute on WASM VM', async () => {
    expect(Object.keys(OFFICIAL_JARGON_PRESETS)).toEqual([
      'coc6',
      'coc7',
      'emoklore',
      'cccl',
      'aozora',
    ]);

    const mockFetch = vi.fn(
      async () =>
        new Response(
          `return {
            name = "mini",
            declare = function(_input) return { "me.status.HP-current" } end,
            run = function(ast, ctx)
              local generast = require("generast")
              ctx.attribute("staging.diceroll", "diceroll")
              return { generast.Text("rolled") }
            end
          }`,
          { status: 200 },
        ),
    );
    const loaded = await loadOfficialJargon('coc6', mockFetch as typeof fetch);
    expect(loaded.name).toBe('coc6');

    const keys = await declareJargon([loaded.code], 'CCB<=50');
    expect(keys).toEqual(['me.status.HP-current']);

    const execOut = await executeJargon([loaded.code], {
      input: 'CCB<=50',
      entropy: '0123456789abcdef0123456789abcdef',
    });
    expect(execOut.ok).toBe(true);
    expect(execOut.ast).toEqual([{ type: 'Text', text: 'rolled' }]);
    expect(execOut.attributes['staging.diceroll']).toBe('diceroll');
  });
});

describe('Room permissions, character sorting & roomStore (roomStore.svelte.ts)', () => {
  // spec: ARCHITECTURE.md#権限モデル（r-auth / c-auth / postmask）
  it('evaluates GM / PL / Spectator / Omniscient Spectator permissions matching alhalte-core', () => {
    const gmUid = '00000000000000000000000000000001';
    const plUid = '00000000000000000000000000000002';
    const specUid = '00000000000000000000000000000003';
    const omniUid = '00000000000000000000000000000004';

    const gmPreset = rolePresetValues('gm');
    const plPreset = rolePresetValues('pl');
    const specPreset = rolePresetValues('spectator');
    const omniPreset = rolePresetValues('omniscient');

    expect(gmPreset).toEqual({ rAuth: PERM_ALL, postmask: POSTMASK_ALLOW_ALL });
    expect(plPreset).toEqual({ rAuth: PERM_READ_WRITE, postmask: POSTMASK_PASSTHROUGH });
    expect(specPreset).toEqual({ rAuth: PERM_READ, postmask: POSTMASK_SPECTATOR });
    expect(omniPreset).toEqual({ rAuth: PERM_READ, postmask: POSTMASK_OMNISCIENT_SPECTATOR });

    expect(detectRolePreset(gmPreset.rAuth, gmPreset.postmask)).toBe('gm');
    expect(detectRolePreset(plPreset.rAuth, plPreset.postmask)).toBe('pl');
    expect(detectRolePreset(specPreset.rAuth, specPreset.postmask)).toBe('spectator');
    expect(detectRolePreset(omniPreset.rAuth, omniPreset.postmask)).toBe('omniscient');

    const root = parseManifestRecord({
      manifest_id: '00000000',
      timestamp: 1,
      body: `
[room.auth]
default = 0b0110
"${gmUid}" = 0b0111
"${plUid}" = 0b0110
"${specUid}" = 0b0100
"${omniUid}" = 0b0100

[room.postmask]
default = 0b00001111
"${gmUid}" = 0b11111111
"${plUid}" = 0b00001111
"${specUid}" = 0b00000100
"${omniUid}" = 0b01000100
`,
    });

    // Secret state where c-auth default = 0 (only owner can read)
    const secretAuth = { default: 0b0000, users: { [plUid]: 0b0111 } };
    // Public channel where c-auth default = 0b0110
    const publicAuth = { default: 0b0110, users: {} };

    // GM: postmask ALLOW_ALL grants rwo even on secret state
    expect(evalRAuth(root.roomAuth, gmUid)).toBe(PERM_ALL);
    expect(evalCAuth(secretAuth, root.postmask, gmUid)).toBe(PERM_ALL);

    // PL: PASSTHROUGH sees own secret state, cannot read someone else's secret state
    expect(evalRAuth(root.roomAuth, plUid)).toBe(PERM_READ_WRITE);
    expect(evalCAuth(secretAuth, root.postmask, plUid)).toBe(PERM_ALL);
    expect(evalCAuth(publicAuth, root.postmask, plUid)).toBe(PERM_READ_WRITE);

    // Spectator: read-only on public, denied on secret
    expect(evalRAuth(root.roomAuth, specUid)).toBe(PERM_READ);
    expect(evalCAuth(publicAuth, root.postmask, specUid)).toBe(PERM_READ);
    expect(evalCAuth(secretAuth, root.postmask, specUid)).toBe(0);

    // Omniscient Spectator: OR 0b100 + AND 0b100 grants read on ALL states including secret, never write
    expect(evalRAuth(root.roomAuth, omniUid)).toBe(PERM_READ);
    expect(evalCAuth(publicAuth, root.postmask, omniUid)).toBe(PERM_READ);
    expect(evalCAuth(secretAuth, root.postmask, omniUid)).toBe(PERM_READ);
  });

  // spec: ARCHITECTURE.md#Argenterie Character Island イニシアチブ降順
  it('sorts characters by initiative descending with null/unreadable at bottom', () => {
    const makeChar = (
      id: string,
      name: string,
      initiative: number | null,
      canReadStatus = true,
    ): CharacterView => ({
      manifestId: id,
      profileStateAddr: `${id}00000001`,
      statusStateAddr: `${id}00000002`,
      secretStateAddr: `${id}00000003`,
      name,
      canReadStatus,
      canWriteStatus: canReadStatus,
      initiative,
      statuses: [],
      parameters: [],
      emotions: [],
      memo: '',
      refUrl: '',
      chatPalette: [],
    });

    const sorted = sortCharactersByInitiative([
      makeChar('00000003', 'NoInit', null, true),
      makeChar('00000002', 'Slow', 8, true),
      makeChar('00000004', 'Hidden', 99, false),
      makeChar('00000001', 'Fast', 15, true),
      makeChar('00000005', 'TieFast', 15, true),
    ]);

    expect(sorted.map((c) => c.name)).toEqual(['Fast', 'TieFast', 'Slow', 'NoInit', 'Hidden']);
  });

  it('initializes roomStore, handles OverwrapMap edit/delete, state_delta, and 200ms throttling', async () => {
    vi.useFakeTimers();

    const gmUid = '00000000000000000000000000000001';
    const plUid = '00000000000000000000000000000002';
    const sseListeners = new Map<string, (evt: MessageEvent) => void>();

    class FakeEventSource {
      constructor(_url: string, _init?: EventSourceInit) {}
      addEventListener(type: string, cb: EventListener) {
        sseListeners.set(type, cb as (evt: MessageEvent) => void);
      }
      removeEventListener(type: string) {
        sseListeners.delete(type);
      }
      close() {}
    }
    vi.stubGlobal('EventSource', FakeEventSource);

    const mutateCalls: Array<{ addr: string; set: Record<string, unknown> }> = [];

    const fakeApi = {
      downloadUrl: (tin: string) => `/cellar/${tin}/download`,
      current: async () => ({
        user_id: gmUid,
        username: 'gm',
        dispname: 'GameMaster',
        expired_at: 2000000000,
      }),
      listManifests: async () => [
        {
          manifest_id: '00000000',
          timestamp: 100,
          body: `
[room.auth]
default = 0b0110
"${gmUid}" = 0b0111

[room.postmask]
default = 0b00001111
"${gmUid}" = 0b11111111

[[state]]
binding = "argenterie.lobby.roomdata"
ptr = 1
[state.auth]
default = 0b0110

[[channel]]
binding = "argenterie.scene.log.ooc"
ptr = 1
[channel.auth]
default = 0b0110
`,
        },
        {
          manifest_id: '00000001',
          timestamp: 110,
          body: `
[meta]
scheme = "argenterie.scene"
name = "導入シーン"
[meta.auth]
default = 0b0110

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 1
[state.auth]
default = 0b0110

[[channel]]
binding = "argenterie.scene.log.main"
ptr = 1
[channel.auth]
default = 0b0110
`,
        },
        {
          manifest_id: '00000002',
          timestamp: 120,
          body: `
[meta]
scheme = "argenterie.character"
[meta.auth]
default = 0b0110

[[state]]
binding = "argenterie.character.profile"
ptr = 1
[state.auth]
default = 0b0110

[[state]]
binding = "argenterie.character.status"
ptr = 2
[state.auth]
default = 0b0110

[[state]]
binding = "argenterie.character.secret"
ptr = 3
[state.auth]
default = 0b0000
"${gmUid}" = 0b0111
`,
        },
      ],
      readState: async (_roomId: string, addrHex: string) => {
        if (addrHex === '0000000000000001') {
          return {
            incrn: '00000000000000aa',
            seq: 1,
            entries: {
              name: 'テスト卓',
              'jargon.presets': '[]',
            },
          };
        }
        if (addrHex === '0000000100000001') {
          return {
            incrn: '00000000000000bb',
            seq: 1,
            entries: {
              name: '導入シーン',
            },
          };
        }
        if (addrHex === '0000000200000001') {
          return {
            incrn: '00000000000000cc',
            seq: 1,
            entries: { 'argenterie.character.name': 'Alice' },
          };
        }
        if (addrHex === '0000000200000002') {
          return {
            incrn: '00000000000000dd',
            seq: 1,
            entries: {
              'argenterie.status.initiative': '14',
              'argenterie.status.HP.value': '10',
              'argenterie.status.HP.max': '12',
            },
          };
        }
        return { incrn: '00000000000000ee', seq: 1, entries: {} };
      },
      catchupChannel: async (_roomId: string, addrHex: string) => {
        if (addrHex !== '0000000100000001') return [];
        return [
          {
            head: '000000010000000100000001',
            seq: 1,
            timestamp: 1000,
            entropy: '11111111111111111111111111111111',
            account_id: plUid,
            payload: '[message]\ncontent = "Hello"\nspeaker = "Alice"\n',
            payload_b64: '',
          },
          {
            head: '000000010000000100000002',
            seq: 2,
            timestamp: 1005,
            entropy: '22222222222222222222222222222222',
            account_id: plUid,
            payload: '[message]\nop = "edit"\ntarget = "000000010000000100000001"\ncontent = "Edited!"\n',
            payload_b64: '',
          },
          {
            head: '000000010000000100000003',
            seq: 3,
            timestamp: 1010,
            entropy: '33333333333333333333333333333333',
            account_id: plUid,
            payload: '[message]\ncontent = "Secret"\n',
            payload_b64: '',
          },
          {
            head: '000000010000000100000004',
            seq: 4,
            timestamp: 1015,
            entropy: '44444444444444444444444444444444',
            account_id: plUid,
            payload: '[message]\nop = "delete"\ntarget = "000000010000000100000003"\n',
            payload_b64: '',
          },
        ];
      },
      resolveUsers: async () => [
        { user_id: plUid, username: 'pl1', dispname: 'Player 1' },
      ],
      getSnapshots: async () => [],
      mutateState: async (_roomId: string, addr: string, setMap: Record<string, unknown>) => {
        mutateCalls.push({ addr, set: setMap });
        return { incrn: '00000000000000bb', seq: 2 };
      },
      subscribeNotify: (
        _roomId: string,
        onEvent: (evt: any) => void,
      ) => {
        sseListeners.set('__dispatch', (evt: MessageEvent) => onEvent(JSON.parse(evt.data)));
        return () => {};
      },
    } as unknown as AlhalteApi;

    const store = createRoomStore('00000000000000000000000000000009', fakeApi);
    await store.initialize();

    expect(store.roomName).toBe('テスト卓');
    expect(store.effectiveRole).toBe('gm');
    expect(store.scenes.map((s) => s.name)).toEqual(['', '導入シーン']);
    expect(store.characters).toHaveLength(1);
    expect(store.characters[0].name).toBe('Alice');
    expect(store.characters[0].initiative).toBe(14);
    expect(store.characters[0].statuses[0]).toEqual({ label: 'HP', value: 10, max: 12 });

    await store.setActiveScene('00000001');
    expect(store.activeTabMessages).toHaveLength(2);
    expect(store.activeTabMessages[0].edited).toBe(true);
    expect(store.activeTabMessages[0].content).toBe('Edited!');
    expect(store.activeTabMessages[1].deleted).toBe(true);

    // SSE state_delta with matching incrn & seq + 1 updates character HP cleanly
    const dispatch = sseListeners.get('__dispatch')!;
    dispatch(
      new MessageEvent('state_delta', {
        data: JSON.stringify({
          type: 'state_delta',
          state: '0000000200000002',
          incrn: '00000000000000dd',
          seq: 2,
          set: { 'argenterie.status.HP.value': [...new TextEncoder().encode('7')] },
          delete: [],
        }),
      }),
    );
    expect(store.characters[0].statuses[0].value).toBe(7);

    // 200ms throttling on panel/piece dragging
    store.updatePanelOrPiece('00000001', 'panel', 'p1', { pos: { x: 10, y: 20, z: 1 } });
    store.updatePanelOrPiece('00000001', 'panel', 'p1', { pos: { x: 30, y: 40, z: 1 } });
    store.updatePanelOrPiece('00000001', 'panel', 'p1', { pos: { x: 50, y: 60, z: 1 } });
    expect(mutateCalls).toHaveLength(1); // leading edge
    expect(mutateCalls[0].set['panels.p1.pos.x']).toBe(10);

    await vi.advanceTimersByTimeAsync(250);
    expect(mutateCalls).toHaveLength(2); // trailing edge with latest coords
    expect(mutateCalls[1].set['panels.p1.pos.x']).toBe(50);

    store.dispose();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });
});
