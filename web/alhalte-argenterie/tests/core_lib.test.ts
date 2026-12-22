import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { parse as parseToml, stringify as stringifyToml } from 'smol-toml';
import { AlhalteApi, AlhalteApiError } from '../src/lib/api';
import {
  DEFAULT_SEED_ARGB,
  applyMaterialYouFromArgb,
  applyMaterialYouFromImageUrl,
  extractSeedArgbFromPixels,
  loadCachedThemeSeedArgb,
  restoreCachedMaterialYouTheme,
  saveCachedThemeSeedArgb,
  setColorThemeMode,
} from '../src/lib/materialYou';
import {
  computeMaxRecentRoomsForTwoRows,
  loadRecentRooms,
  recordRecentRoom,
  removeRecentRoom,
} from '../src/lib/localCache';
import {
  buildMetroGraph,
  convertCcfoliaCharacter,
  initOrfevreWasm,
  renderGenerastNodesSync,
} from '../src/lib/orfevre';
import {
  DEFAULT_BGI_LONG_EDGE,
  DEFAULT_FIELD_ITEM_LONG_EDGE,
  DEFAULT_PIECE_LONG_EDGE,
  MIN_FIELD_SCALE,
  computeInitialFitScale,
  fitSizeToLongEdge,
} from '../src/utils/image';
import {
  OFFICIAL_JARGON_IDS,
  declareJargon,
  ensureOfficialJargonTin,
  executeJargon,
  inspectJargon,
  loadCellarJargon,
  svgToDataUrl,
} from '../src/lib/jargon';
import {
  encodeUtf8Base64,
  formatBytes,
  parseRoomMeta,
  parseTinMeta,
  resolveAssetUrl,
  resolveCharacterIconUrl,
  resolveCharacterPictureUrl,
  resolveInitial,
  resolveUserDisplayName,
  serializeRoomMeta,
  serializeTinMeta,
} from '../src/lib/resolvers';
import {
  resolveChannelTimeline,
  resolveCharacterStatusSnapshotKeys,
  type ChannelCacheEntry,
} from '../src/lib/jargonTimeline';
import { serializeMessageToml } from '../src/lib/roomExport';
import {
  PERM_ALL,
  PERM_NONE,
  PERM_OWNERSHIP,
  PERM_READ,
  PERM_READ_WRITE,
  POSTMASK_ALLOW_ALL,
  POSTMASK_DENY_ALL,
  POSTMASK_OMNISCIENT_SPECTATOR,
  POSTMASK_PASSTHROUGH,
  POSTMASK_SPECTATOR,
  SCHEME_TEMPLATE,
  SCHEME_TOMBSTONE,
  detectRolePreset,
  evalCAuth,
  evalRAuth,
  parseManifestRecord,
  rolePresetToAuth,
} from '../src/lib/roomAuth';
import {
  buildTabletopReplaceDiff,
  encodeStateLeaf,
  extractTabletopDataEntries,
  getScenePieceCharacterIds,
  sortCharactersByInitiative,
} from '../src/lib/roomParsers';
import { createRoomStore } from '../src/lib/roomStore.svelte';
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

  // spec: cellar TOML metadata (store X-Alhalte-Meta, setTinMeta PUT, listTins meta preservation)
  it('supports cellar TOML metadata in store, setTinMeta, and listTins', async () => {
    const calls: Array<{ url: string; init: RequestInit }> = [];
    const tinHex = 'f'.repeat(64);
    const metaToml = serializeTinMeta({
      filename: '戦闘BGM.opus',
      mimetype: 'audio/opus',
    });

    const mockFetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      calls.push({ url, init: init ?? {} });

      if (url.endsWith('/cellar/store')) {
        return new Response(
          stringifyToml({ tin_id: tinHex, size: 1234 }),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.endsWith(`/cellar/${tinHex}/meta`)) {
        return new Response(null, { status: 204 });
      }
      if (url.endsWith('/cellar/list')) {
        return new Response(
          stringifyToml({
            tins: [
              {
                tin_id: tinHex,
                timestamp: 1700000000,
                size: 1234,
                meta: metaToml,
              },
              {
                tin_id: '0'.repeat(64),
                timestamp: 1699999999,
                size: 42,
              },
            ],
          }),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      return new Response('', { status: 404 });
    });

    const api = new AlhalteApi({ baseUrl: 'https://vtt.example', fetchImpl: mockFetch as typeof fetch });

    // store without metadata does not attach X-Alhalte-Meta
    const resNoMeta = await api.store(new Uint8Array([1, 2, 3]));
    expect(resNoMeta).toEqual({ tin_id: tinHex, size: 1234 });
    expect((calls[0].init.headers as Record<string, string>)['Content-Type']).toBe(
      'application/octet-stream',
    );
    expect((calls[0].init.headers as Record<string, string>)['X-Alhalte-Meta']).toBeUndefined();

    // store with metadata attaches UTF-8 Base64 X-Alhalte-Meta
    await api.store(new Uint8Array([1, 2, 3]), metaToml);
    const storeHeaders = calls[1].init.headers as Record<string, string>;
    expect(storeHeaders['Content-Type']).toBe('application/octet-stream');
    expect(storeHeaders['X-Alhalte-Meta']).toBe(encodeUtf8Base64(metaToml));
    expect(storeHeaders['X-Alhalte-CSRF']).toBe('1');

    // setTinMeta sends PUT /cellar/{hex}/meta with application/toml
    const renamedMeta = serializeTinMeta({
      filename: 'ボス戦.opus',
      mimetype: 'audio/opus',
    });
    await api.setTinMeta(tinHex, renamedMeta);
    expect(calls[2].url).toBe(`https://vtt.example/cellar/${tinHex}/meta`);
    expect(calls[2].init.method).toBe('PUT');
    expect((calls[2].init.headers as Record<string, string>)['Content-Type']).toBe(
      'application/toml; charset=utf-8',
    );
    expect((calls[2].init.headers as Record<string, string>)['X-Alhalte-CSRF']).toBe('1');
    expect(calls[2].init.body).toBe(renamedMeta);

    // listTins preserves meta string (defaulting to '' when absent)
    const listed = await api.listTins();
    expect(listed).toEqual([
      {
        tin_id: tinHex,
        timestamp: 1700000000,
        size: 1234,
        meta: metaToml,
      },
      {
        tin_id: '0'.repeat(64),
        timestamp: 1699999999,
        size: 42,
        meta: '',
      },
    ]);
  });

  // spec: ARCHITECTURE.md#maitre-d / import-room X-Alhalte-Room-Meta & deleteRoom
  it('supports X-Alhalte-Room-Meta on importRoom and DELETE /maitre-d/room/{id}/delete on deleteRoom', async () => {
    const calls: Array<{ url: string; init: RequestInit }> = [];
    const roomId = '0123456789abcdef0123456789abcdef';

    const mockFetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      calls.push({ url, init: init ?? {} });

      if (url.endsWith('/maitre-d/import-room')) {
        return new Response(stringifyToml({ room_id: roomId }), {
          status: 201,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.endsWith(`/maitre-d/room/${roomId}/delete`)) {
        return new Response(null, { status: 204 });
      }
      return new Response('', { status: 404 });
    });

    const api = new AlhalteApi({ baseUrl: 'https://vtt.example', fetchImpl: mockFetch as typeof fetch });
    const bytes = new Uint8Array([0x50, 0x4b, 0x03, 0x04]);

    const resWithMeta = await api.importRoom(bytes, '狂気山脈');
    expect(resWithMeta).toEqual({ room_id: roomId });
    expect(calls[0].url).toBe('https://vtt.example/maitre-d/import-room');
    expect(calls[0].init.method).toBe('POST');
    const metaHeaders = calls[0].init.headers as Record<string, string>;
    expect(metaHeaders['Content-Type']).toBe('application/zip');
    expect(metaHeaders['X-Alhalte-CSRF']).toBe('1');
    expect(metaHeaders['X-Alhalte-Room-Meta']).toBe(encodeUtf8Base64('狂気山脈'));

    await api.importRoom(bytes, '   ');
    const blankHeaders = calls[1].init.headers as Record<string, string>;
    expect(blankHeaders['Content-Type']).toBe('application/zip');
    expect(blankHeaders['X-Alhalte-CSRF']).toBe('1');
    expect(blankHeaders['X-Alhalte-Room-Meta']).toBeUndefined();

    await api.deleteRoom(roomId);
    expect(calls[2].url).toBe(`https://vtt.example/maitre-d/room/${roomId}/delete`);
    expect(calls[2].init.method).toBe('DELETE');
    expect(calls[2].init.credentials).toBe('include');
    expect((calls[2].init.headers as Record<string, string>)['X-Alhalte-CSRF']).toBe('1');
  });

  // spec: PUT /maitre-d/account (updateAccount dispname & icon)
  it('sends PUT /maitre-d/account with application/toml and parses SessionInfo', async () => {
    const calls: Array<{ url: string; init: RequestInit }> = [];
    const newIconTin = 'a'.repeat(64);
    let callIndex = 0;

    const mockFetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      calls.push({ url, init: init ?? {} });
      callIndex += 1;

      if (url.endsWith('/maitre-d/account')) {
        if (callIndex === 1) {
          return new Response(
            stringifyToml({
              user_id: '11111111111111111111111111111111',
              username: 'alice',
              dispname: 'Alice Updated',
              icon: newIconTin,
              expired_at: 1900001000,
            }),
            { status: 200, headers: { 'Content-Type': 'application/toml' } },
          );
        }
        return new Response(
          stringifyToml({
            user_id: '11111111111111111111111111111111',
            username: 'alice',
            dispname: 'Alice NoIcon',
            expired_at: 1900002000,
          }),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      return new Response('', { status: 404 });
    });

    const api = new AlhalteApi({ baseUrl: 'https://vtt.example', fetchImpl: mockFetch as typeof fetch });

    const updatedWithIcon = await api.updateAccount({
      dispname: 'Alice Updated',
      icon: 'UklGRg==',
    });
    expect(updatedWithIcon).toEqual({
      user_id: '11111111111111111111111111111111',
      username: 'alice',
      dispname: 'Alice Updated',
      icon: newIconTin,
      expired_at: 1900001000,
    });
    expect(calls[0].url).toBe('https://vtt.example/maitre-d/account');
    expect(calls[0].init.method).toBe('PUT');
    expect(calls[0].init.credentials).toBe('include');
    const firstHeaders = calls[0].init.headers as Record<string, string>;
    expect(firstHeaders['Content-Type']).toBe('application/toml; charset=utf-8');
    expect(firstHeaders['X-Alhalte-CSRF']).toBe('1');
    expect(parseToml(String(calls[0].init.body))).toEqual({
      dispname: 'Alice Updated',
      icon: 'UklGRg==',
    });

    const clearedIcon = await api.updateAccount({
      dispname: 'Alice NoIcon',
      icon: '',
    });
    expect(clearedIcon).toEqual({
      user_id: '11111111111111111111111111111111',
      username: 'alice',
      dispname: 'Alice NoIcon',
      expired_at: 1900002000,
    });
    expect(parseToml(String(calls[1].init.body))).toEqual({
      dispname: 'Alice NoIcon',
      icon: '',
    });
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
    await initOrfevreWasm();
    const html = renderGenerastNodesSync([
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

  it('converts CCFOLIA character JSON into canonical Alhalte TOML payloads', async () => {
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

    const parsed = parseToml(converted.status_toml) as {
      argenterie: { status: { initiative: number; HP: { value: number } } };
    };
    expect(parsed.argenterie.status.initiative).toBe(12);
    expect(parsed.argenterie.status.HP.value).toBe(11);
  });
});

describe('Jargon preset registry & WASM VM (jargon.ts)', () => {
  // spec: ARCHITECTURE.md#Jargon
  it('registers all 6 official Jargon presets, stores them as cellar tins, and runs declare/execute on WASM VM', async () => {
    expect([...OFFICIAL_JARGON_IDS]).toEqual([
      'frozen_roll',
      'coc6',
      'coc7',
      'emoklore',
      'cccl',
      'aozora',
    ]);

    const luauCode = `return {
            name = "mini",
            declare = function(_input) return { "me.status.HP.value" } end,
            run = function(ast, ctx)
              local generast = require("generast")
              ctx.attribute("staging.diceroll", "diceroll")
              return { generast.Text("rolled") }
            end
          }`;
    const fakeTin = 'c'.repeat(64);
    const mockFetch = vi.fn(async () => new Response(luauCode, { status: 200 }));
    const mockStore = vi.fn(async (bytes: Uint8Array) => ({ tin_id: fakeTin, size: bytes.length }));
    const mockDownload = vi.fn(async () => new TextEncoder().encode(luauCode));

    const storedTin = await ensureOfficialJargonTin(
      'coc6',
      { store: mockStore },
      mockFetch as typeof fetch,
    );
    expect(storedTin).toBe(fakeTin);
    expect(mockStore).toHaveBeenCalledTimes(1);

    const loaded = await loadCellarJargon(storedTin, { download: mockDownload });
    expect(loaded.code).toBe(luauCode);

    const keys = await declareJargon([loaded.code], 'CCB<=50');
    expect(keys).toEqual(['me.status.HP.value']);

    const execOut = await executeJargon([loaded.code], {
      input: 'CCB<=50',
      entropy: '0123456789abcdef0123456789abcdef',
    });
    expect(execOut.ok).toBe(true);
    expect(execOut.ast).toEqual([{ type: 'Text', text: 'rolled' }]);
    expect(execOut.attributes['staging.diceroll']).toBe('diceroll');
  });

  it('converts SVG strings to data URLs and inspects self-introduced Jargon metadata via WASM', async () => {
    expect(svgToDataUrl(undefined)).toBeUndefined();
    expect(svgToDataUrl('not an svg')).toBeUndefined();

    const dataUrl = svgToDataUrl('<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="5"/></svg>');
    expect(dataUrl).toBeDefined();
    expect(dataUrl?.startsWith('data:image/svg+xml;charset=utf-8,')).toBe(true);
    expect(decodeURIComponent(dataUrl!.slice('data:image/svg+xml;charset=utf-8,'.length))).toContain(
      'xmlns="http://www.w3.org/2000/svg"',
    );

    const fs = await import('node:fs');
    const path = await import('node:path');
    const officialIds = ['frozen_roll', 'coc6', 'coc7', 'emoklore', 'cccl', 'aozora'] as const;
    const scripts = officialIds.map((id) => ({
      name: id,
      code: fs.readFileSync(
        path.resolve(process.cwd(), `public/jargon/official/${id}.luau`),
        'utf-8',
      ),
    }));

    const metas = await inspectJargon([
      ...scripts,
      { name: 'tin_anonymous', code: 'return { run = function(i) return i end }' },
    ]);
    expect(metas).toHaveLength(officialIds.length + 1);
    for (let i = 0; i < officialIds.length; i++) {
      expect(metas[i].name).toBeTruthy();
      expect(metas[i].description).toBeTruthy();
      expect(metas[i].iconUrl?.startsWith('data:image/svg+xml;charset=utf-8,')).toBe(true);
    }
    // Missing self-declared metadata must stay undefined (never fall back to tin_... key)
    expect(metas[officialIds.length].name).toBeUndefined();
    expect(metas[officialIds.length].description).toBeUndefined();
  });
});

describe('Room permissions, character sorting & roomStore (roomStore.svelte.ts)', () => {
  // spec: ARCHITECTURE.md#権限モデル（r-auth / c-auth / postmask）
  it('evaluates GM / PL / Spectator / Omniscient Spectator permissions matching alhalte-core', () => {
    const gmUid = '00000000000000000000000000000001';
    const plUid = '00000000000000000000000000000002';
    const specUid = '00000000000000000000000000000003';
    const omniUid = '00000000000000000000000000000004';

    const gmPreset = rolePresetToAuth('gm');
    const plPreset = rolePresetToAuth('pl');
    const specPreset = rolePresetToAuth('spectator');
    const omniPreset = rolePresetToAuth('omniscient');
    const deniedPreset = rolePresetToAuth('denied');

    expect(gmPreset).toEqual({ rAuth: PERM_ALL, postmask: POSTMASK_ALLOW_ALL });
    expect(plPreset).toEqual({ rAuth: PERM_READ_WRITE, postmask: POSTMASK_PASSTHROUGH });
    expect(specPreset).toEqual({ rAuth: PERM_READ, postmask: POSTMASK_SPECTATOR });
    expect(omniPreset).toEqual({ rAuth: PERM_READ, postmask: POSTMASK_OMNISCIENT_SPECTATOR });
    expect(deniedPreset).toEqual({ rAuth: PERM_NONE, postmask: POSTMASK_DENY_ALL });

    expect(detectRolePreset(gmPreset.rAuth, gmPreset.postmask)).toBe('gm');
    expect(detectRolePreset(plPreset.rAuth, plPreset.postmask)).toBe('pl');
    expect(detectRolePreset(specPreset.rAuth, specPreset.postmask)).toBe('spectator');
    expect(detectRolePreset(omniPreset.rAuth, omniPreset.postmask)).toBe('omniscient');
    expect(detectRolePreset(deniedPreset.rAuth, deniedPreset.postmask)).toBe('denied');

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
      ownerUserIds: [],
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
      constructor(_url: string, _init?: EventSourceInit) { }
      addEventListener(type: string, cb: EventListener) {
        sseListeners.set(type, cb as (evt: MessageEvent) => void);
      }
      removeEventListener(type: string) {
        sseListeners.delete(type);
      }
      close() { }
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
"${plUid}" = 0b0111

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
              name: '"テスト卓"',
              extensions: '[]',
            },
          };
        }
        if (addrHex === '0000000100000001') {
          return {
            incrn: '00000000000000bb',
            seq: 1,
            entries: {
              name: '"導入シーン"',
              [`argenterie.meta.users.${plUid}`]: 'true',
              'pieces.abcd1234.linkedTo': '"00000002"',
              'pieces.abcd1234.locked': 'false',
              'pieces.abcd1234.size.x': '256',
              'pieces.abcd1234.size.y': '256',
              'pieces.abcd1234.pos.x': '120',
              'pieces.abcd1234.pos.y': '120',
              'pieces.abcd1234.pos.z': '1',
            },
          };
        }
        if (addrHex === '0000000200000001') {
          return {
            incrn: '00000000000000cc',
            seq: 1,
            entries: { name: '"Alice"' },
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
          },
          {
            head: '000000010000000100000002',
            seq: 2,
            timestamp: 1005,
            entropy: '22222222222222222222222222222222',
            account_id: plUid,
            payload: '[message]\nop = "edit"\ntarget = "000000010000000100000001"\ncontent = "Edited!"\n',
          },
          {
            head: '000000010000000100000003',
            seq: 3,
            timestamp: 1010,
            entropy: '33333333333333333333333333333333',
            account_id: plUid,
            payload: '[message]\ncontent = "Secret"\n',
          },
          {
            head: '000000010000000100000004',
            seq: 4,
            timestamp: 1015,
            entropy: '44444444444444444444444444444444',
            account_id: plUid,
            payload: '[message]\nop = "delete"\ntarget = "000000010000000100000003"\n',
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
        return () => { };
      },
    } as unknown as AlhalteApi;

    const store = createRoomStore('00000000000000000000000000000009', fakeApi);
    await store.initialize();

    expect(store.roomName).toBe('テスト卓');
    expect(store.effectiveRole).toBe('gm');
    // Lazy State Load: inactive scene 00000001 is not eagerly fetched on lobby load
    expect(store.scenes.map((s) => s.name)).toEqual(['', '']);

    // Switching to scene 00000001 lazily loads its tabletop + placed character's profile & status
    await store.setActiveScene('00000001');
    expect(store.scenes.map((s) => s.name)).toEqual(['', '導入シーン']);
    expect(store.scenes[1].userIds).toEqual([plUid]);
    expect(store.roomMemberUserIds).toEqual(expect.arrayContaining([gmUid, plUid]));
    expect(store.characters).toHaveLength(1);
    expect(store.characters[0].name).toBe('Alice');
    expect(store.characters[0].ownerUserIds).toEqual([plUid]);
    expect(store.characters[0].initiative).toBe(14);
    expect(store.characters[0].statuses[0]).toEqual({ label: 'HP', value: 10, max: 12 });
    expect(getScenePieceCharacterIds(store.activeScene)).toEqual(['00000002']);
    expect(store.activeTabMessages).toHaveLength(2);
    expect(store.activeTabMessages[0].edited).toBe(true);
    expect(store.activeTabMessages[0].content).toBe('Edited!');
    expect(store.activeTabMessages[1].deleted).toBe(true);

    // SSE member_presence updates activeRoomMemberUserIds in real time
    const dispatch = sseListeners.get('__dispatch')!;
    dispatch(
      new MessageEvent('member_presence', {
        data: JSON.stringify({
          type: 'member_presence',
          user_id: plUid,
          active: true,
        }),
      }),
    );
    expect(store.activeRoomMemberUserIds).toContain(plUid);
    dispatch(
      new MessageEvent('member_presence', {
        data: JSON.stringify({
          type: 'member_presence',
          user_id: plUid,
          active: false,
        }),
      }),
    );
    expect(store.activeRoomMemberUserIds).not.toContain(plUid);

    // SSE state_delta with matching incrn & seq + 1 updates character HP cleanly
    dispatch(
      new MessageEvent('state_delta', {
        data: JSON.stringify({
          type: 'state_delta',
          state: '0000000200000002',
          incrn: '00000000000000dd',
          seq: 2,
          set: { 'argenterie.status.HP.value': '7' },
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

  // spec: user-based scene split + piece-driven presence + automatic owned piece placement/copying
  it('places pieces on createCharacter and splits secret scenes with user-scoped c-auth and owned piece copying', async () => {
    const gmUid = '00000000000000000000000000000001';
    const pl1Uid = '00000000000000000000000000000002';
    const pl2Uid = '00000000000000000000000000000003';

    let nextManifestNum = 4;
    const manifestsList: Array<{ manifest_id: string; timestamp: number; body: string }> = [
      {
        manifest_id: '00000000',
        timestamp: 100,
        body: `
[room.auth]
default = 0b0110
"${gmUid}" = 0b0111
"${pl1Uid}" = 0b0110
"${pl2Uid}" = 0b0110

[room.postmask]
default = 0b00001111
"${gmUid}" = 0b11111111

[[state]]
binding = "argenterie.lobby.roomdata"
ptr = 1
[state.auth]
default = 0b0110
`,
      },
      {
        manifest_id: '00000001',
        timestamp: 110,
        body: `
[meta]
scheme = "argenterie.scene"
name = "合流シーン"
[meta.auth]
default = 0b0110
"${gmUid}" = 0b0111

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 1
[state.auth]
default = 0b0110

[[channel]]
binding = "argenterie.scene.log.シーン"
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
name = "探索者A"
[meta.auth]
default = 0b0100
"${pl1Uid}" = 0b0111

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
"${pl1Uid}" = 0b0111
`,
      },
      {
        manifest_id: '00000003',
        timestamp: 130,
        body: `
[meta]
scheme = "argenterie.character"
name = "探索者B"
[meta.auth]
default = 0b0100
"${pl2Uid}" = 0b0111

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
"${pl2Uid}" = 0b0111
`,
      },
    ];

    const stateStore: Record<string, Record<string, string>> = {
      '0000000000000001': { name: '"秘匿分割テスト卓"', extensions: '[]' },
      '0000000100000001': {
        name: '"合流シーン"',
        [`argenterie.meta.users.${gmUid}`]: 'true',
        [`argenterie.meta.users.${pl1Uid}`]: 'true',
        [`argenterie.meta.users.${pl2Uid}`]: 'true',
        'panels.bg1.mimetype': '"image/png"',
        'panels.bg1.tin': '"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"',
        'panels.bg1.locked': 'true',
        'panels.bg1.size.x': '800',
        'panels.bg1.size.y': '600',
        'panels.bg1.pos.x': '0',
        'panels.bg1.pos.y': '0',
        'panels.bg1.pos.z': '0',
        'pieces.11111111.linkedTo': '"00000002"',
        'pieces.11111111.locked': 'false',
        'pieces.11111111.size.x': '256',
        'pieces.11111111.size.y': '256',
        'pieces.11111111.pos.x': '100',
        'pieces.11111111.pos.y': '200',
        'pieces.11111111.pos.z': '1',
        'pieces.22222222.linkedTo': '"00000003"',
        'pieces.22222222.locked': 'false',
        'pieces.22222222.size.x': '256',
        'pieces.22222222.size.y': '256',
        'pieces.22222222.pos.x': '300',
        'pieces.22222222.pos.y': '400',
        'pieces.22222222.pos.z': '1',
      },
      '0000000200000001': { name: '"探索者A"' },
      '0000000300000001': { name: '"探索者B"' },
    };

    const newManifestCalls: Array<{ id: string; body: string }> = [];
    const mutateCalls: Array<{ addr: string; set: Record<string, unknown>; del: string[] }> = [];

    const fakeApi = {
      downloadUrl: (tin: string) => `/cellar/${tin}/download`,
      current: async () => ({
        user_id: gmUid,
        username: 'gm',
        dispname: 'GameMaster',
        expired_at: 2000000000,
      }),
      listManifests: async () => [...manifestsList],
      readState: async (_roomId: string, addrHex: string) => ({
        incrn: '00000000000000aa',
        seq: 1,
        entries: { ...(stateStore[addrHex] ?? {}) },
      }),
      catchupChannel: async () => [],
      resolveUsers: async () => [],
      getSnapshots: async () => [],
      newManifest: async (_roomId: string, body: string) => {
        const id = nextManifestNum.toString(16).padStart(8, '0');
        nextManifestNum += 1;
        manifestsList.push({ manifest_id: id, timestamp: 200, body });
        newManifestCalls.push({ id, body });
        return { manifest_id: id };
      },
      mutateState: async (
        _roomId: string,
        addr: string,
        setMap: Record<string, unknown>,
        delKeys: string[] = [],
      ) => {
        mutateCalls.push({ addr, set: setMap, del: delKeys });
        const cur = { ...(stateStore[addr] ?? {}) };
        for (const [k, v] of Object.entries(setMap)) {
          cur[k] = encodeStateLeaf(v);
        }
        for (const dk of delKeys) {
          delete cur[dk];
        }
        stateStore[addr] = cur;
        return { incrn: '00000000000000aa', seq: 2 };
      },
      subscribeNotify: () => () => { },
    } as unknown as AlhalteApi;

    const store = createRoomStore('0000000000000000000000000000000a', fakeApi);
    await store.initialize();
    await store.setActiveScene('00000001');

    // 1. createCharacter places 1 piece on activeScene's tabletop (no argenterie.meta.characters.*)
    const createdCharId = await store.createCharacter({ name: '探索者C' });
    const charPieceMutate = mutateCalls.find(
      (c) =>
        c.addr === '0000000100000001' &&
        Object.keys(c.set).some((k) => /^pieces\.[0-9a-f]{8}\.linkedTo$/.test(k)),
    );
    expect(charPieceMutate).toBeDefined();
    expect(
      Object.keys(charPieceMutate!.set).some((k) => k.startsWith('argenterie.meta.characters.')),
    ).toBe(false);
    const placedPrefix = Object.keys(charPieceMutate!.set)
      .find((k) => k.endsWith('.linkedTo'))!
      .replace(/\.linkedTo$/, '');
    expect(charPieceMutate!.set[`${placedPrefix}.linkedTo`]).toBe(createdCharId);
    expect(charPieceMutate!.set[`${placedPrefix}.locked`]).toBe(false);
    expect(charPieceMutate!.set[`${placedPrefix}.size.x`]).toBe(128);
    expect(charPieceMutate!.set[`${placedPrefix}.size.y`]).toBe(128);
    expect(charPieceMutate!.set[`${placedPrefix}.pos.x`]).toBe(120);
    expect(charPieceMutate!.set[`${placedPrefix}.pos.y`]).toBe(120);
    expect(charPieceMutate!.set[`${placedPrefix}.pos.z`]).toBe(1);
    expect(getScenePieceCharacterIds(store.activeScene)).toContain(createdCharId);

    // 2. splitScenes creates a secret scene with user-scoped c-auth and copies pieces owned by assigned users
    const splitIds = await store.splitScenes(
      '00000001',
      [
        {
          name: '密談A',
          isSecret: true,
          templateSceneId: '00000001',
          userIds: [pl1Uid],
        },
      ],
      {
        remainingUsersByExistingScene: {
          '00000001': [gmUid, pl2Uid],
        },
      },
    );

    expect(splitIds).toHaveLength(1);
    const secretSceneId = splitIds[0];
    const secretManifestCall = newManifestCalls.find((c) => c.id === secretSceneId);
    expect(secretManifestCall).toBeDefined();

    const parsedSecret = parseManifestRecord({
      manifest_id: secretSceneId,
      timestamp: 200,
      body: secretManifestCall!.body,
    });
    expect(parsedSecret.parents).toEqual(['00000001']);
    expect(parsedSecret.metaAuth?.default).toBe(0);
    expect(parsedSecret.metaAuth?.users[gmUid]).toBe(0b111);
    expect(parsedSecret.metaAuth?.users[pl1Uid]).toBe(0b100);
    expect(parsedSecret.metaAuth?.users[pl2Uid]).toBeUndefined();

    const secretState = parsedSecret.states.find((s) => s.binding === 'argenterie.scene.tabletop');
    expect(secretState?.auth.default).toBe(0);
    expect(secretState?.auth.users[gmUid]).toBe(0b111);
    expect(secretState?.auth.users[pl1Uid]).toBe(0b110);
    expect(secretState?.auth.users[pl2Uid]).toBeUndefined();

    const secretChannel = parsedSecret.channels.find((c) => c.binding === 'argenterie.scene.log.シーン');
    expect(secretChannel?.auth.default).toBe(0);
    expect(secretChannel?.auth.users[gmUid]).toBe(0b111);
    expect(secretChannel?.auth.users[pl1Uid]).toBe(0b110);
    expect(secretChannel?.auth.users[pl2Uid]).toBeUndefined();

    const secretScene = store.scenes.find((s) => s.manifestId === secretSceneId);
    expect(secretScene).toBeDefined();
    expect(secretScene!.userIds).toEqual([pl1Uid]);
    expect(secretScene!.panels.map((p) => p.id)).toEqual(['bg1']);
    // Only pl1Uid's owned character piece (00000002) is copied, NOT pl2Uid's (00000003)
    expect(getScenePieceCharacterIds(secretScene)).toEqual(['00000002']);

    // Existing head scene membership updated to remove pl1Uid
    const sourceSceneAfter = store.scenes.find((s) => s.manifestId === '00000001');
    expect(sourceSceneAfter?.userIds).toEqual(expect.arrayContaining([gmUid, pl2Uid]));
    expect(sourceSceneAfter?.userIds).not.toContain(pl1Uid);

    store.dispose();
  });

  // spec: argenterie/resolvers unified URL & label resolution
  it('resolves character icons/pictures, asset URLs, initials, display names, and byte labels', () => {
    const mockApi = { downloadUrl: (tin: string) => `https://cdn.example/cellar/${tin}/download` };
    const tinIcon = 'a'.repeat(64);
    const tinPic = 'b'.repeat(64);
    const tinEmo = 'c'.repeat(64);

    expect(resolveAssetUrl(tinIcon, mockApi)).toBe(
      `https://cdn.example/cellar/${tinIcon}/download`,
    );
    expect(resolveAssetUrl('https://img.example/a.png', mockApi)).toBe('https://img.example/a.png');
    expect(resolveAssetUrl(null, mockApi)).toBe('');

    // resolveCharacterIconUrl prefers icon and falls back to picture
    expect(
      resolveCharacterIconUrl({ icon: tinIcon, picture: tinPic }, mockApi),
    ).toBe(`https://cdn.example/cellar/${tinIcon}/download`);
    expect(
      resolveCharacterIconUrl({ icon: undefined, picture: tinPic }, mockApi),
    ).toBe(`https://cdn.example/cellar/${tinPic}/download`);
    expect(resolveCharacterIconUrl(undefined, mockApi)).toBe('');

    // resolveCharacterPictureUrl honors emotion label, then falls back to picture -> icon
    const char = {
      picture: tinPic,
      icon: tinIcon,
      emotions: [{ label: '笑顔', icon: tinEmo }],
    };
    expect(resolveCharacterPictureUrl(char, '笑顔', mockApi)).toBe(
      `https://cdn.example/cellar/${tinEmo}/download`,
    );
    expect(resolveCharacterPictureUrl(char, '存在しない表情', mockApi)).toBe(
      `https://cdn.example/cellar/${tinPic}/download`,
    );
    expect(
      resolveCharacterPictureUrl({ picture: undefined, icon: tinIcon, emotions: [] }, null, mockApi),
    ).toBe(`https://cdn.example/cellar/${tinIcon}/download`);

    expect(resolveInitial('alice')).toBe('A');
    expect(resolveInitial('')).toBe('?');
    expect(resolveUserDisplayName({ dispname: '表示名', username: 'user', user_id: '12345678' })).toBe(
      '表示名',
    );
    expect(resolveUserDisplayName({ dispname: '', username: 'user', user_id: '12345678' })).toBe(
      'user',
    );

    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(2048)).toBe('2.0 KB');
    expect(formatBytes(1024 * 1024 * 1.5)).toBe('1.50 MB');
    expect(formatBytes(-1)).toBe('0 B');
  });

  // spec: cellar TOML metadata parsing, serialization, and UTF-8 Base64 encoding
  it('parses/serializes TinMeta TOML and encodes UTF-8 Base64 safely for Japanese filenames', () => {
    expect(parseTinMeta('')).toEqual({});
    expect(parseTinMeta(null)).toEqual({});
    expect(parseTinMeta('invalid = [toml')).toEqual({});

    const serialized = serializeTinMeta({
      filename: '戦闘BGM.opus',
      mimetype: 'audio/opus',
      emptyField: '',
      missingField: undefined,
      loop: true,
    });
    expect(serialized).toContain('戦闘BGM.opus');
    expect(serialized).toContain('audio/opus');
    expect(serialized).not.toContain('emptyField');
    expect(serialized).not.toContain('missingField');

    const parsed = parseTinMeta(serialized);
    expect(parsed).toEqual({
      filename: '戦闘BGM.opus',
      mimetype: 'audio/opus',
      loop: true,
    });

    expect(serializeTinMeta({ filename: '', mimetype: undefined })).toBe('');

    const b64 = encodeUtf8Base64(serialized);
    const decoded = new TextDecoder().decode(
      Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)),
    );
    expect(decoded).toBe(serialized);
    expect(parseTinMeta(decoded).filename).toBe('戦闘BGM.opus');
  });

  // spec: character tombstone deletion + linked piece cleanup + HTML export icon resolution
  it('replaces character manifest with tombstone, removes linked pieces, and exports picture fallback icon', async () => {
    const gmUid = '00000000000000000000000000000001';
    const plUid = '00000000000000000000000000000002';
    const picTin = 'd'.repeat(64);

    const manifestsList: Array<{ manifest_id: string; timestamp: number; body: string }> = [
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
`,
      },
      {
        manifest_id: '00000001',
        timestamp: 110,
        body: `
[meta]
scheme = "argenterie.scene"
name = "導入"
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
name = "削除対象"
[meta.auth]
default = 0b0100
"${plUid}" = 0b0111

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
"${plUid}" = 0b0111
`,
      },
    ];

    const stateStore: Record<string, Record<string, string>> = {
      '0000000000000001': { name: '"削除テスト卓"', extensions: '[]' },
      '0000000100000001': {
        name: '"導入"',
        'pieces.abcd1234.linkedTo': '"00000002"',
        'pieces.abcd1234.locked': 'false',
        'pieces.abcd1234.size.x': '256',
        'pieces.abcd1234.size.y': '256',
        'pieces.abcd1234.pos.x': '100',
        'pieces.abcd1234.pos.y': '100',
        'pieces.abcd1234.pos.z': '1',
      },
      '0000000200000001': {
        name: '"削除対象"',
        picture: encodeStateLeaf(picTin),
      },
      '0000000200000002': {},
    };

    const setManifestCalls: Array<{ manifestId: string; body: string }> = [];
    const mutateCalls: Array<{ addr: string; set: Record<string, unknown>; del: string[] }> = [];

    const fakeApi = {
      downloadUrl: (tin: string) => `/cellar/${tin}/download`,
      current: async () => ({
        user_id: gmUid,
        username: 'gm',
        dispname: 'GameMaster',
        expired_at: 2000000000,
      }),
      listManifests: async () => manifestsList.map((m) => ({ ...m })),
      setManifest: async (_roomId: string, manifestId: string, body: string) => {
        setManifestCalls.push({ manifestId, body });
        const idx = manifestsList.findIndex((m) => m.manifest_id === manifestId);
        if (idx !== -1) {
          manifestsList[idx] = { ...manifestsList[idx], body };
        }
      },
      readState: async (_roomId: string, addrHex: string) => ({
        incrn: '00000000000000aa',
        seq: 1,
        entries: { ...(stateStore[addrHex] ?? {}) },
      }),
      catchupChannel: async (_roomId: string, addrHex: string) => {
        if (addrHex !== '0000000100000001') return [];
        return [
          {
            head: '000000010000000100000001',
            seq: 1,
            timestamp: 1000,
            entropy: '1'.repeat(32),
            account_id: plUid,
            payload: `[message]\ncontent = "Hi"\nspeaker = "削除対象"\nicon = "${picTin}"\npicture = "${picTin}"\n`,
          },
        ];
      },
      download: async (tin: string) => {
        if (tin === picTin) {
          return new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
        }
        return new Uint8Array();
      },
      resolveUsers: async () => [],
      getSnapshots: async () => [],
      mutateState: async (
        _roomId: string,
        addr: string,
        setMap: Record<string, unknown>,
        delKeys: string[] = [],
      ) => {
        mutateCalls.push({ addr, set: setMap, del: delKeys });
        const cur = { ...(stateStore[addr] ?? {}) };
        for (const [k, v] of Object.entries(setMap)) {
          cur[k] = encodeStateLeaf(v);
        }
        for (const dk of delKeys) {
          delete cur[dk];
        }
        stateStore[addr] = cur;
        return { incrn: '00000000000000aa', seq: 2 };
      },
      subscribeNotify: () => () => { },
    } as unknown as AlhalteApi;

    const store = createRoomStore('0000000000000000000000000000000b', fakeApi);
    await store.initialize();
    await store.setActiveScene('00000001');

    expect(store.characters).toHaveLength(1);
    expect(store.scenes[1].pieces).toHaveLength(1);

    // HTML export bakes canonical locked icon tin as Base64 data URI
    // and embeds shared Argenterie styles + Material You color tokens
    const exportedHtml = await store.exportLog({ scope: 'scene', format: 'html' });
    expect(exportedHtml.content).toContain('data:image/png;base64,iVBORw0KGgo=');
    expect(exportedHtml.content).toContain('--np-color-primary:');
    expect(exportedHtml.content).toContain('class="message-card"');

    const exportedRoomHtml = await store.exportLog({ scope: 'room', format: 'html' });
    expect(exportedRoomHtml.content).toContain('<svg class="alht-metro-svg"');
    expect(exportedRoomHtml.content).toContain('data-scene-target="scene-00000001"');

    const exportedToml = await store.exportLog({ scope: 'scene', format: 'toml' });
    expect(exportedToml.content).toContain('entropy = "11111111111111111111111111111111"');
    expect(exportedToml.content).toContain('content = "Hi"');

    await store.deleteCharacter('00000002');

    expect(setManifestCalls).toHaveLength(1);
    expect(setManifestCalls[0].manifestId).toBe('00000002');
    const tombstoneToml = parseToml(setManifestCalls[0].body) as {
      meta?: { scheme?: string; auth?: Record<string, number> };
      state?: unknown;
      channel?: unknown;
    };
    expect(tombstoneToml.meta?.scheme).toBe(SCHEME_TOMBSTONE);
    expect(tombstoneToml.meta?.auth?.default).toBe(PERM_READ);
    expect(tombstoneToml.meta?.auth?.[plUid]).toBe(PERM_ALL);
    expect(tombstoneToml.meta?.auth?.[gmUid]).toBe(PERM_ALL);
    expect(tombstoneToml.state).toBeUndefined();
    expect(tombstoneToml.channel).toBeUndefined();

    const parsedTombstone = parseManifestRecord({
      manifest_id: '00000002',
      timestamp: 200,
      body: setManifestCalls[0].body,
    });
    expect(parsedTombstone.scheme).toBe(SCHEME_TOMBSTONE);
    expect(parsedTombstone.metaAuth?.default).toBe(PERM_READ);
    expect(parsedTombstone.metaAuth?.users[plUid]).toBe(PERM_ALL);
    expect(parsedTombstone.metaAuth?.users[gmUid]).toBe(PERM_ALL);
    expect(parsedTombstone.states).toEqual([]);
    expect(parsedTombstone.channels).toEqual([]);

    // Linked pieces removed from tabletop state
    const pieceDeleteCall = mutateCalls.find((c) => c.addr === '0000000100000001');
    expect(pieceDeleteCall).toBeDefined();
    expect(pieceDeleteCall!.del).toEqual(
      expect.arrayContaining(['pieces.abcd1234.linkedTo']),
    );
    expect(store.scenes[1].pieces).toHaveLength(0);
    expect(store.characters).toHaveLength(0);

    store.dispose();
  });

  it('parses and serializes canonical room_meta TOML strictly', () => {
    const thumb = 'a'.repeat(64);
    const serialized = serializeRoomMeta({ name: 'CoC 第6版', thumbnail: thumb });
    expect(parseRoomMeta(serialized)).toEqual({ name: 'CoC 第6版', thumbnail: thumb });
    expect(() => parseRoomMeta('旧形式の部屋名')).toThrow();
    expect(parseRoomMeta('')).toEqual({ name: '' });
  });

  it('maps Jargon status declarations to canonical state keys and evaluates :HP-1 and CCB<={SAN} via jargon.wasm', async () => {
    const allKeys = [
      'argenterie.status.HP.value',
      'argenterie.status.HP.max',
      'argenterie.status.SAN.value',
      'argenterie.parameter.DEX',
    ];
    expect(
      resolveCharacterStatusSnapshotKeys(
        ['00000002.status.HP.value', '00000002.status.HP.max', '00000002.parameter.DEX'],
        '00000002',
        allKeys,
      ),
    ).toEqual(
      expect.arrayContaining([
        'argenterie.status.HP.value',
        'argenterie.status.HP.max',
        'argenterie.parameter.DEX',
      ]),
    );
    expect(
      resolveCharacterStatusSnapshotKeys(['00000002.status.*'], '00000002', allKeys),
    ).toEqual(
      expect.arrayContaining([
        'argenterie.status.HP.value',
        'argenterie.status.HP.max',
        'argenterie.status.SAN.value',
      ]),
    );

    const fs = await import('node:fs');
    const path = await import('node:path');
    const ccclCode = fs.readFileSync(
      path.resolve(process.cwd(), 'public/jargon/official/cccl.luau'),
      'utf8',
    );
    const coc6Code = fs.readFileSync(
      path.resolve(process.cwd(), 'public/jargon/official/coc6.luau'),
      'utf8',
    );

    const outHp = await executeJargon([{ name: 'cccl', code: ccclCode }], {
      input: ':HP-1\n:HP.max-2',
      entropy: 'test-entropy',
      speaker_state_prefix: '00000002',
      world: {
        '00000002.status.HP.value': 12,
        '00000002.status.HP.max': 15,
      },
    });
    expect(outHp.ok).toBe(true);
    expect(outHp.deltas['00000002.status.HP.value']).toBe(11);
    expect(outHp.deltas['00000002.status.HP.max']).toBe(13);
    await initOrfevreWasm();
    const hpHtml = renderGenerastNodesSync(outHp.ast);
    expect(hpHtml).toContain('HP: 12 → 11');
    expect(hpHtml).toContain('HP.max: 15 → 13');

    const declSan = await declareJargon([{ name: 'coc6', code: coc6Code }], 'CCB<={SAN} 【SAN】', {
      speaker_state_prefix: '00000002',
    });
    expect(declSan.length).toBeGreaterThan(0);

    const outSan = await executeJargon([{ name: 'coc6', code: coc6Code }], {
      input: 'CCB<={SAN} 【SAN】',
      entropy: 'test-entropy',
      speaker_state_prefix: '00000002',
      world: {
        '00000002.status.SAN.value': 65,
      },
    });
    expect(outSan.ok).toBe(true);
    const sanHtml = renderGenerastNodesSync(outSan.ast);
    expect(sanHtml).toMatch(/^CCB&lt;=\{SAN\} 【SAN】 <span style="color:rgba\([^"]+\)">\(1D100&lt;=65\) ＞ /);

    const coc7Code = fs.readFileSync(
      path.resolve(process.cwd(), 'public/jargon/official/coc7.luau'),
      'utf8',
    );
    const outCoc7 = await executeJargon([{ name: 'coc7', code: coc7Code }], {
      input: 'CCB1<=50 【回避】',
      entropy: 'test-entropy',
    });
    expect(outCoc7.ok).toBe(true);
    const coc7Html = renderGenerastNodesSync(outCoc7.ast);
    expect(coc7Html).toMatch(
      /^CCB1&lt;=50 【回避】 <span style="color:rgba\([^"]+\)">\(1D100&lt;=50\) ボーナス・ペナルティダイス\[1\] ＞ /,
    );

    const emokloreCode = fs.readFileSync(
      path.resolve(process.cwd(), 'public/jargon/official/emoklore.luau'),
      'utf8',
    );
    const outEmo = await executeJargon([{ name: 'emoklore', code: emokloreCode }], {
      input: '2DM<=5 〈観察眼〉',
      entropy: 'test-entropy',
    });
    expect(outEmo.ok).toBe(true);
    const emoHtml = renderGenerastNodesSync(outEmo.ast);
    expect(emoHtml).toMatch(/^2DM&lt;=5 〈観察眼〉 <span style="color:rgba\([^"]+\)">\(2DM&lt;=5\) ＞ /);

    const outGeneric = await executeJargon([{ name: 'cccl', code: ccclCode }], {
      input: '1d6+{DB} ダメージ',
      entropy: 'test-entropy',
      speaker_state_prefix: '00000002',
      world: {
        '00000002.parameter.DB': '1d4',
      },
    });
    expect(outGeneric.ok).toBe(true);
    const genericHtml = renderGenerastNodesSync(outGeneric.ast);
    expect(genericHtml).toContain('1d6+{DB} ダメージ (1D6+1D4) ＞ ');
  });

  it('bakes Jargon-evaluated AST into exported HTML and resolved locks/entropy into TOML', async () => {
    const { exportRoomOrSceneLog } = await import('../src/lib/roomExport');
    const ast: import('../src/lib/types').GenerastNode[] = [
      { type: 'Ruby', ruby: 'かんじ', children: [{ type: 'Text', text: '漢字' }] },
      { type: 'Boten', children: [{ type: 'Text', text: '強調' }] },
    ];
    const scene = {
      manifestId: '00000001',
      name: '評価シーン',
      isLobby: false,
      tabletopStateAddr: '0000000100000001',
      parents: ['00000000'],
      userIds: [],
      localTabs: [
        {
          name: 'シーン',
          addrHex: '0000000100000001',
          binding: 'argenterie.scene.log.シーン',
          isGlobal: false,
          manifestId: '00000001',
          channelPtr: 1,
          canRead: true,
          canWrite: true,
          isOwner: true,
        },
      ],
      panels: [],
      pieces: [],
      bgms: [],
    };
    const msg: import('../src/lib/types').ChatMessage = {
      head: '000000010000000100000001',
      seq: 1,
      timestamp: 1700000000,
      entropy: 'abcdef0123456789abcdef0123456789',
      userId: '00000000000000000000000000000001',
      speaker: '探索者',
      content: '漢字《かんじ》《《強調》》',
      ast,
      renderedHtml: '<ruby>漢字<rt>かんじ</rt></ruby><span class="alht-boten">強調</span>',
      locks: { '0000000200000002': { 'argenterie.status.HP.value': '10' } },
      attachments: [],
      deleted: false,
      edited: false,
    };
    const fakeApi = { downloadUrl: (tin: string) => `/cellar/${tin}/download` } as AlhalteApi;
    const ctx = {
      roomId: 'AbCdEf12_',
      roomName: 'テスト卓',
      api: fakeApi,
      scenes: [scene],
      activeScene: scene,
      globalTabs: [],
      characters: [],
      catchupChannel: async () => [msg],
    };

    const htmlOut = await exportRoomOrSceneLog(ctx, { scope: 'scene', format: 'html' });
    expect(htmlOut.content).toContain('<ruby>漢字<rt>かんじ</rt></ruby>');
    expect(htmlOut.content).toContain('<span class="alht-boten">強調</span>');

    const tomlOut = await exportRoomOrSceneLog(ctx, { scope: 'scene', format: 'toml' });
    expect(tomlOut.content).toContain('entropy = "abcdef0123456789abcdef0123456789"');
    expect(tomlOut.content).toContain('0000000200000002');
    expect(tomlOut.content).toContain('"argenterie.status.HP.value" = "10"');
  });

  it('freezes imported {{roll|...}} outcomes before coc6/aozora run in jargon.wasm', async () => {
    const fs = await import('node:fs');
    const path = await import('node:path');
    const frozenCode = fs.readFileSync(
      path.resolve(process.cwd(), 'public/jargon/official/frozen_roll.luau'),
      'utf8',
    );
    const coc6Code = fs.readFileSync(
      path.resolve(process.cwd(), 'public/jargon/official/coc6.luau'),
      'utf8',
    );
    const aozoraCode = fs.readFileSync(
      path.resolve(process.cwd(), 'public/jargon/official/aozora.luau'),
      'utf8',
    );

    const input = '{{roll|1d100<=50 【正気度ロール】|(1D100<=50) ＞ 46 ＞ 成功|success}}';
    const out = await executeJargon(
      [
        { name: 'frozen_roll', code: frozenCode },
        { name: 'coc6', code: coc6Code },
        { name: 'aozora', code: aozoraCode },
      ],
      {
        input,
        entropy: 'deadbeefdeadbeefdeadbeefdeadbeef',
      },
    );
    expect(out.ok).toBe(true);
    expect(out.ast[0]?.type).toBe('Freeze');
    await initOrfevreWasm();
    const html = renderGenerastNodesSync(out.ast);
    expect(html).toContain('1d100&lt;=50 【正気度ロール】');
    expect(html).toContain('(1D100&lt;=50) ＞ 46 ＞ 成功');
  });

  it('fits image dimensions to long edge 256px (panels), 128px (pieces), and 1920px (background)', () => {
    expect(fitSizeToLongEdge(1000, 500, DEFAULT_FIELD_ITEM_LONG_EDGE)).toEqual({ x: 256, y: 128 });
    expect(fitSizeToLongEdge(600, 1200, DEFAULT_FIELD_ITEM_LONG_EDGE)).toEqual({ x: 128, y: 256 });
    expect(fitSizeToLongEdge(1000, 500, DEFAULT_PIECE_LONG_EDGE)).toEqual({ x: 128, y: 64 });
    expect(fitSizeToLongEdge(600, 1200, DEFAULT_PIECE_LONG_EDGE)).toEqual({ x: 64, y: 128 });
    expect(fitSizeToLongEdge(3840, 2160, DEFAULT_BGI_LONG_EDGE)).toEqual({ x: 1920, y: 1080 });
    expect(fitSizeToLongEdge(0, 0, DEFAULT_BGI_LONG_EDGE, { x: 1920, y: 1080 })).toEqual({
      x: 1920,
      y: 1080,
    });
  });

  it('computes minimal tabletop replace diff while preserving scene metadata', () => {
    const current = {
      name: '現在のシーン',
      'argenterie.meta.users.00000000000000000000000000000001': 'true',
      'bgi.tin': 'old_bgi_tin',
      'bgi.mimetype': 'image/png',
      'bgi.size.x': '1920',
      'bgi.size.y': '1080',
      'panels.p1.tin': 'same_panel_tin',
      'panels.p2.tin': 'removed_panel_tin',
    };
    const source = {
      name: 'テンプレート元シーン',
      'argenterie.meta.users.00000000000000000000000000000002': 'true',
      'bgi.tin': 'new_bgi_tin',
      'bgi.mimetype': 'image/png',
      'bgi.size.x': '1920',
      'bgi.size.y': '1080',
      'panels.p1.tin': 'same_panel_tin',
      'pieces.pc1.linkedTo': '00000002',
    };

    expect(extractTabletopDataEntries(source)).not.toHaveProperty('name');
    expect(extractTabletopDataEntries(source)).not.toHaveProperty(
      'argenterie.meta.users.00000000000000000000000000000002',
    );

    const diff = buildTabletopReplaceDiff(current, source);
    expect(diff.set).toEqual({
      'bgi.tin': 'new_bgi_tin',
      'pieces.pc1.linkedTo': '00000002',
    });
    expect(diff.deleteKeys).toEqual(['panels.p2.tin']);
  });

  it('saves, applies, overwrites, and deletes tabletop templates via roomStore', async () => {
    const gmUid = '00000000000000000000000000000001';
    const plUid = '00000000000000000000000000000002';

    const manifestStore = new Map<string, { manifest_id: string; timestamp: number; body: string }>([
      [
        '00000000',
        {
          manifest_id: '00000000',
          timestamp: 1,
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
default = 0b0100
"${gmUid}" = 0b0111

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 2
[state.auth]
default = 0b0110
`,
        },
      ],
      [
        '00000001',
        {
          manifest_id: '00000001',
          timestamp: 2,
          body: `
[meta]
scheme = "argenterie.scene"
name = "捜査会議"
[meta.auth]
default = 0b0110

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 1
[state.auth]
default = 0b0110
`,
        },
      ],
    ]);

    const stateStore = new Map<string, { seq: number; entries: Record<string, string> }>([
      ['0000000000000001', { seq: 1, entries: { name: '"テスト卓"', extensions: '[]' } }],
      [
        '0000000000000002',
        {
          seq: 1,
          entries: {
            name: '"ロビー"',
            [`argenterie.meta.users.${gmUid}`]: 'true',
            'bgi.tin': '"lobby_bgi"',
            'bgi.mimetype': '"image/png"',
            'bgi.size.x': '1920',
            'bgi.size.y': '1080',
            'panels.p1.tin': '"panel_tin_1"',
            'panels.p1.mimetype': '"image/png"',
            'panels.p1.locked': 'false',
            'panels.p1.size.x': '256',
            'panels.p1.size.y': '128',
            'panels.p1.pos.x': '10',
            'panels.p1.pos.y': '20',
            'panels.p1.pos.z': '1',
          },
        },
      ],
      [
        '0000000100000001',
        {
          seq: 1,
          entries: {
            name: '"捜査会議"',
            [`argenterie.meta.users.${plUid}`]: 'true',
            'bgi.tin': '"meeting_bgi"',
            'bgi.mimetype': '"image/webp"',
            'bgi.size.x': '1600',
            'bgi.size.y': '900',
          },
        },
      ],
    ]);

    let nextManifestNum = 2;

    const fakeApi = {
      downloadUrl: (tin: string) => `/cellar/${tin}/download`,
      current: async () => ({
        user_id: gmUid,
        username: 'gm',
        dispname: 'GameMaster',
        expired_at: 2000000000,
      }),
      listManifests: async () => [...manifestStore.values()],
      listRoomMembers: async () => [{ user_id: gmUid, active: true }],
      resolveUsers: async () => [],
      newManifest: async (_roomId: string, body: string) => {
        const id = (nextManifestNum++).toString(16).padStart(8, '0');
        manifestStore.set(id, { manifest_id: id, timestamp: 100 + nextManifestNum, body });
        return { manifest_id: id };
      },
      setManifest: async (_roomId: string, manifestId: string, body: string) => {
        manifestStore.set(manifestId, { manifest_id: manifestId, timestamp: 200, body });
      },
      readState: async (_roomId: string, addrHex: string) => {
        const st = stateStore.get(addrHex) ?? { seq: 0, entries: {} };
        return { incrn: '0000000000000001', seq: st.seq, entries: { ...st.entries } };
      },
      mutateState: async (
        _roomId: string,
        addrHex: string,
        setMap: Record<string, unknown>,
        deleteKeys: string[] = [],
      ) => {
        const cur = stateStore.get(addrHex) ?? { seq: 0, entries: {} };
        const nextEntries = { ...cur.entries };
        for (const [k, v] of Object.entries(setMap)) {
          nextEntries[k] = encodeStateLeaf(v);
        }
        for (const k of deleteKeys) {
          delete nextEntries[k];
        }
        const nextSeq = cur.seq + 1;
        stateStore.set(addrHex, { seq: nextSeq, entries: nextEntries });
        return { incrn: '0000000000000001', seq: nextSeq };
      },
      catchupChannel: async () => [],
      subscribeNotify: () => () => { },
    } as unknown as AlhalteApi;

    const store = createRoomStore('AbCdEf12_', fakeApi);
    await store.initialize();
    await store.setActiveScene('00000000');

    // 1. Save active scene (lobby) as a new template (defaults to '新しいテンプレート')
    const tplId = await store.saveTabletopTemplate();
    expect(store.scenes.map((s) => s.manifestId)).toEqual(['00000000', '00000001']);
    expect(store.templates).toHaveLength(1);
    expect(store.templates[0]).toMatchObject({
      manifestId: tplId,
      name: '新しいテンプレート',
      bgi: { tin: 'lobby_bgi', mimetype: 'image/png', size: { x: 1920, y: 1080 } },
      canWrite: true,
      canDelete: true,
    });
    expect(store.templates[0].panels).toHaveLength(1);
    expect(manifestStore.get(tplId)?.body).toContain(`scheme = "${SCHEME_TEMPLATE}"`);

    // 1b. Rename template inline
    await store.renameTabletopTemplate(tplId, 'ロビー盤面');
    expect(store.templates[0].name).toBe('ロビー盤面');

    // 2. Switch to 捜査会議 and apply template — board updates, scene name & assigned users preserved
    await store.setActiveScene('00000001');
    await store.applyTabletopTemplate(tplId);
    const updatedScene = store.scenes.find((s) => s.manifestId === '00000001');
    expect(updatedScene?.name).toBe('捜査会議');
    expect(updatedScene?.userIds).toEqual([plUid]);
    expect(updatedScene?.bgi?.tin).toBe('lobby_bgi');
    expect(updatedScene?.panels.map((p) => p.tin)).toEqual(['panel_tin_1']);

    // 3. Modify active scene BGI and overwrite the template
    await store.setBgi('00000001', {
      tin: 'updated_bgi',
      mimetype: 'image/webp',
      size: { x: 1920, y: 1200 },
    });
    await store.overwriteTabletopTemplate(tplId);
    expect(store.templates[0].bgi).toEqual({
      tin: 'updated_bgi',
      mimetype: 'image/webp',
      size: { x: 1920, y: 1200 },
    });

    // 4. Delete template -> tombstoned and removed from store.templates
    await store.deleteTabletopTemplate(tplId);
    expect(store.templates).toHaveLength(0);
    expect(manifestStore.get(tplId)?.body).toContain(`scheme = "${SCHEME_TOMBSTONE}"`);

    store.dispose();
  });

  it('tracks sceneLoading while switching scenes and catching up an uncached channel', async () => {
    const gmUid = '00000000000000000000000000000001';
    let releaseCatchup: (() => void) | null = null;
    const catchupPromise = new Promise<void>((resolve) => {
      releaseCatchup = resolve;
    });

    const fakeApi = {
      downloadUrl: (tin: string) => `/cellar/${tin}/download`,
      current: async () => ({
        user_id: gmUid,
        username: 'gm',
        dispname: 'GM',
        expired_at: 2000000000,
      }),
      listManifests: async () => [
        {
          manifest_id: '00000000',
          timestamp: 1,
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
[[state]]
binding = "argenterie.scene.tabletop"
ptr = 2
[state.auth]
default = 0b0110
[[channel]]
binding = "argenterie.scene.log.シーン"
ptr = 1
[channel.auth]
default = 0b0110
`,
        },
        {
          manifest_id: '00000001',
          timestamp: 2,
          body: `
[meta]
scheme = "argenterie.scene"
name = "重いシーン"
[meta.auth]
default = 0b0110
[[state]]
binding = "argenterie.scene.tabletop"
ptr = 1
[state.auth]
default = 0b0110
[[channel]]
binding = "argenterie.scene.log.メイン"
ptr = 1
[channel.auth]
default = 0b0110
`,
        },
      ],
      listRoomMembers: async () => [],
      resolveUsers: async () => [],
      readState: async () => ({ incrn: '0000000000000001', seq: 1, entries: {} }),
      catchupChannel: async (_roomId: string, addrHex: string) => {
        if (addrHex === '0000000100000001') {
          await catchupPromise;
        }
        return [];
      },
      subscribeNotify: () => () => { },
    } as unknown as AlhalteApi;

    const store = createRoomStore('AbCdEf12_', fakeApi);
    await store.initialize();
    expect(store.sceneLoading).toBe(false);

    const switchTask = store.setActiveScene('00000001');
    expect(store.sceneLoading).toBe(true);

    releaseCatchup!();
    await switchTask;
    expect(store.sceneLoading).toBe(false);
    store.dispose();
  });

  it('renames imported scenes that have [meta].name as well as the lobby scene', async () => {
    const gmUid = '00000000000000000000000000000001';
    const plUid = '00000000000000000000000000000002';

    const manifestStore = new Map<string, { manifest_id: string; timestamp: number; body: string }>([
      [
        '00000000',
        {
          manifest_id: '00000000',
          timestamp: 1,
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
[[state]]
binding = "argenterie.scene.tabletop"
ptr = 2
[state.auth]
default = 0b0110
`,
        },
      ],
      [
        '00000001',
        {
          manifest_id: '00000001',
          timestamp: 2,
          body: `
[meta]
scheme = "argenterie.scene"
name = "インポート元シーン名"
parents = ["00000000"]
[meta.auth]
default = 0b0110
"${gmUid}" = 0b0111
[[state]]
binding = "argenterie.scene.tabletop"
ptr = 1
[state.auth]
default = 0b0110
`,
        },
      ],
    ]);

    const stateStore = new Map<string, { seq: number; entries: Record<string, string> }>([
      ['0000000000000001', { seq: 1, entries: { name: 'VOID', extensions: '[]' } }],
      ['0000000000000002', { seq: 1, entries: { name: 'オープニング' } }],
      ['0000000100000001', { seq: 1, entries: { name: 'インポート元シーン名' } }],
    ]);

    let activeUid = plUid;

    const fakeApi = {
      downloadUrl: (tin: string) => `/cellar/${tin}/download`,
      current: async () => ({
        user_id: activeUid,
        username: activeUid === gmUid ? 'gm' : 'pl',
        dispname: activeUid === gmUid ? 'GM' : 'PL',
        expired_at: 2000000000,
      }),
      listManifests: async () => [...manifestStore.values()],
      listRoomMembers: async () => [],
      resolveUsers: async () => [],
      setManifest: async (_roomId: string, manifestId: string, body: string) => {
        manifestStore.set(manifestId, { manifest_id: manifestId, timestamp: 10, body });
      },
      readState: async (_roomId: string, addrHex: string) => {
        const st = stateStore.get(addrHex) ?? { seq: 0, entries: {} };
        return { incrn: '0000000000000001', seq: st.seq, entries: { ...st.entries } };
      },
      mutateState: async (
        _roomId: string,
        addrHex: string,
        setMap: Record<string, unknown>,
        deleteKeys: string[] = [],
      ) => {
        const cur = stateStore.get(addrHex) ?? { seq: 0, entries: {} };
        const nextEntries = { ...cur.entries };
        for (const [k, v] of Object.entries(setMap)) {
          nextEntries[k] = encodeStateLeaf(v);
        }
        for (const k of deleteKeys) {
          delete nextEntries[k];
        }
        const nextSeq = cur.seq + 1;
        stateStore.set(addrHex, { seq: nextSeq, entries: nextEntries });
        return { incrn: '0000000000000001', seq: nextSeq };
      },
      catchupChannel: async () => [],
      subscribeNotify: () => () => { },
    } as unknown as AlhalteApi;

    // Non-owner PL with tabletop write permission can rename imported scene & clear its name
    const plStore = createRoomStore('AbCdEf12_', fakeApi);
    await plStore.initialize();
    await plStore.renameScene('00000001', '改名後のシーン');
    expect(plStore.scenes.find((s) => s.manifestId === '00000001')?.name).toBe('改名後のシーン');
    await plStore.renameScene('00000001', '');
    expect(plStore.scenes.find((s) => s.manifestId === '00000001')?.name).toBe('');
    await plStore.renameScene('00000000', '導入オープニング');
    expect(plStore.scenes.find((s) => s.manifestId === '00000000')?.name).toBe('導入オープニング');
    plStore.dispose();

    // Owner GM also renames via tabletop state (single SSoT)
    activeUid = gmUid;
    const gmStore = createRoomStore('AbCdEf12_', fakeApi);
    await gmStore.initialize();
    await gmStore.renameScene('00000001', 'GM確定名');
    expect(gmStore.scenes.find((s) => s.manifestId === '00000001')?.name).toBe('GM確定名');
    expect(stateStore.get('0000000100000001')?.entries.name).toBe('"GM確定名"');
    gmStore.dispose();
  });

  // spec: ARCHITECTURE.md#権限モデル（シーン権限の事後変更: meta.auth / tabletop / local tabs）
  it('updates scene permissions via updateSceneAuth for non-lobby scenes and lobby without breaking secret tabs or room auth', async () => {
    const gmUid = '00000000000000000000000000000001';
    const pl1Uid = '00000000000000000000000000000002';
    const pl2Uid = '00000000000000000000000000000003';

    const manifestStore = new Map<string, { manifest_id: string; timestamp: number; body: string }>([
      [
        '00000000',
        {
          manifest_id: '00000000',
          timestamp: 1,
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
default = 0b0100
"${gmUid}" = 0b0111

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 2
[state.auth]
default = 0b0110

[[channel]]
binding = "argenterie.lobby.log.雑談"
ptr = 1
[channel.auth]
default = 0b0110

[[channel]]
binding = "argenterie.scene.log.シーン"
ptr = 2
[channel.auth]
default = 0b0110
`,
        },
      ],
      [
        '00000001',
        {
          manifest_id: '00000001',
          timestamp: 2,
          body: `
[meta]
scheme = "argenterie.scene"
name = "密談シーン"
parents = ["00000000"]
[meta.auth]
default = 0b0110
"${gmUid}" = 0b0111

[[state]]
binding = "argenterie.scene.tabletop"
ptr = 1
[state.auth]
default = 0b0110
"${gmUid}" = 0b0111

[[channel]]
binding = "argenterie.scene.log.シーン"
ptr = 1
[channel.auth]
default = 0b0110
"${gmUid}" = 0b0111

[[channel]]
binding = "argenterie.scene.log.秘匿メモ"
ptr = 2
[channel.auth]
default = 0b0000
"${gmUid}" = 0b0111
"${pl1Uid}" = 0b0110
"${pl2Uid}" = 0b0110
`,
        },
      ],
    ]);

    const fakeApi = {
      downloadUrl: (tin: string) => `/cellar/${tin}/download`,
      current: async () => ({
        user_id: gmUid,
        username: 'gm',
        dispname: 'GM',
        expired_at: 2000000000,
      }),
      listManifests: async () => [...manifestStore.values()],
      listRoomMembers: async () => [],
      resolveUsers: async () => [],
      setManifest: async (_roomId: string, manifestId: string, body: string) => {
        manifestStore.set(manifestId, { manifest_id: manifestId, timestamp: 10, body });
      },
      readState: async () => ({ incrn: '0000000000000001', seq: 1, entries: {} }),
      catchupChannel: async () => [],
      subscribeNotify: () => () => { },
    } as unknown as AlhalteApi;

    const store = createRoomStore('AbCdEf12_', fakeApi);
    await store.initialize();

    // 1. Restrict non-lobby scene 00000001: default -> PERM_NONE, pl1 -> read/write, pl2 -> PERM_NONE
    await store.updateSceneAuth('00000001', {
      default: 0b0000,
      users: {
        [gmUid]: 0b0111,
        [pl1Uid]: 0b0110,
        [pl2Uid]: 0b0000,
      },
    });

    const updatedSceneManifest = parseManifestRecord(manifestStore.get('00000001')!);
    expect(updatedSceneManifest.metaAuth).toEqual({
      default: 0b0000,
      users: {
        [gmUid]: 0b0111,
        [pl1Uid]: 0b0110,
        [pl2Uid]: 0b0000,
      },
    });
    const sceneTabletop = updatedSceneManifest.states.find(
      (s) => s.binding === 'argenterie.scene.tabletop',
    );
    expect(sceneTabletop?.auth).toEqual(updatedSceneManifest.metaAuth);

    const regularTab = updatedSceneManifest.channels.find(
      (c) => c.binding === 'argenterie.scene.log.シーン',
    );
    expect(regularTab?.auth).toEqual(updatedSceneManifest.metaAuth);

    // Separately restricted secret tab stays default=0, keeps pl1, but propagates pl2 PERM_NONE revocation
    const secretTab = updatedSceneManifest.channels.find(
      (c) => c.binding === 'argenterie.scene.log.秘匿メモ',
    );
    expect(secretTab?.auth.default).toBe(0b0000);
    expect(secretTab?.auth.users[pl1Uid]).toBe(0b0110);
    expect(secretTab?.auth.users[pl2Uid]).toBe(0b0000);

    // 2. Update Lobby (00000000) scene permissions -> updates tabletop + local scene tab only
    await store.updateSceneAuth('00000000', {
      default: 0b0100,
      users: {
        [gmUid]: 0b0111,
        [pl1Uid]: 0b0110,
      },
    });

    const updatedLobby = parseManifestRecord(manifestStore.get('00000000')!);
    // Room-wide auth, postmask, roomdata, and global chat tab are untouched
    expect(updatedLobby.roomAuth).toEqual({ default: 0b0110, users: { [gmUid]: 0b0111 } });
    expect(updatedLobby.postmask).toEqual({ default: 0b00001111, users: { [gmUid]: 0b11111111 } });
    expect(
      updatedLobby.states.find((s) => s.binding === 'argenterie.lobby.roomdata')?.auth,
    ).toEqual({ default: 0b0100, users: { [gmUid]: 0b0111 } });
    expect(
      updatedLobby.channels.find((c) => c.binding === 'argenterie.lobby.log.雑談')?.auth,
    ).toEqual({ default: 0b0110, users: {} });

    // Lobby tabletop & local scene tab are updated
    expect(
      updatedLobby.states.find((s) => s.binding === 'argenterie.scene.tabletop')?.auth,
    ).toEqual({ default: 0b0100, users: { [gmUid]: 0b0111, [pl1Uid]: 0b0110 } });
    expect(
      updatedLobby.channels.find((c) => c.binding === 'argenterie.scene.log.シーン')?.auth,
    ).toEqual({ default: 0b0100, users: { [gmUid]: 0b0111, [pl1Uid]: 0b0110 } });

    store.dispose();
  });

  it('locks character profile default to PERM_READ, transfers ownership, and freezes message icons at send time', async () => {
    const gmUid = '00000000000000000000000000000001';
    const plUid = '00000000000000000000000000000002';
    const appendedPayloads: string[] = [];

    const manifestStore = new Map<string, { manifest_id: string; timestamp: number; body: string }>([
      [
        '00000000',
        {
          manifest_id: '00000000',
          timestamp: 1,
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
default = 0b0100
"${gmUid}" = 0b0111
[[state]]
binding = "argenterie.scene.tabletop"
ptr = 2
[state.auth]
default = 0b0110
[[channel]]
binding = "argenterie.scene.log.シーン"
ptr = 1
[channel.auth]
default = 0b0110
`,
        },
      ],
    ]);
    const stateStore = new Map<string, { seq: number; entries: Record<string, string> }>([
      ['0000000000000001', { seq: 1, entries: { name: '卓', extensions: '[]' } }],
    ]);
    const channelItems: Array<{
      head: string;
      seq: number;
      timestamp: number;
      entropy: string;
      account_id?: string;
      payload: string;
    }> = [];
    let nextManifestNum = 1;

    const fakeApi = {
      downloadUrl: (tin: string, opts?: { filename?: string; download?: boolean }) => {
        const api = new AlhalteApi({ baseUrl: 'https://vtt.example' });
        return api.downloadUrl(tin, opts);
      },
      current: async () => ({
        user_id: gmUid,
        username: 'gm',
        dispname: 'GM',
        expired_at: 2000000000,
      }),
      listManifests: async () => [...manifestStore.values()],
      listRoomMembers: async () => [],
      resolveUsers: async () => [],
      newManifest: async (_roomId: string, body: string) => {
        const id = (nextManifestNum++).toString(16).padStart(8, '0');
        manifestStore.set(id, { manifest_id: id, timestamp: 10, body });
        return { manifest_id: id };
      },
      setManifest: async (_roomId: string, manifestId: string, body: string) => {
        manifestStore.set(manifestId, { manifest_id: manifestId, timestamp: 20, body });
      },
      readState: async (_roomId: string, addrHex: string) => {
        const st = stateStore.get(addrHex) ?? { seq: 0, entries: {} };
        return { incrn: '0000000000000001', seq: st.seq, entries: { ...st.entries } };
      },
      mutateState: async (
        _roomId: string,
        addrHex: string,
        setMap: Record<string, unknown>,
        deleteKeys: string[] = [],
      ) => {
        const cur = stateStore.get(addrHex) ?? { seq: 0, entries: {} };
        const nextEntries = { ...cur.entries };
        for (const [k, v] of Object.entries(setMap)) {
          nextEntries[k] = encodeStateLeaf(v);
        }
        for (const k of deleteKeys) {
          delete nextEntries[k];
        }
        const nextSeq = cur.seq + 1;
        stateStore.set(addrHex, { seq: nextSeq, entries: nextEntries });
        return { incrn: '0000000000000001', seq: nextSeq };
      },
      appendChannel: async (_roomId: string, addrHex: string, payload: string) => {
        appendedPayloads.push(payload);
        const seq = channelItems.length + 1;
        const head = `${addrHex}${seq.toString(16).padStart(8, '0')}`;
        channelItems.push({
          head,
          seq,
          timestamp: 1700000000 + seq,
          entropy: '1'.repeat(32),
          account_id: gmUid,
          payload,
        });
        return { head, seq, timestamp: 1700000000 + seq, entropy: '1'.repeat(32) };
      },
      catchupChannel: async () => [...channelItems],
      subscribeNotify: () => () => { },
    } as unknown as AlhalteApi;

    // downloadUrl builds query params cleanly
    const realApi = new AlhalteApi({ baseUrl: 'https://vtt.example' });
    expect(realApi.downloadUrl('abcd', { filename: '地図.png', download: true })).toBe(
      'https://vtt.example/cellar/abcd/download?filename=%E5%9C%B0%E5%9B%B3.png&download=1',
    );

    const store = createRoomStore('AbCdEf12_', fakeApi);
    await store.initialize();

    const charId = await store.createCharacter({
      name: '探索者',
      icon: 'icon_v1',
      hideStatus: true,
    });

    // Newly created character profile has default = PERM_READ (0b100), not PERM_READ_WRITE
    const createdManifest = parseManifestRecord(manifestStore.get(charId)!);
    expect(
      createdManifest.states.find((s) => s.binding === 'argenterie.character.profile')?.auth,
    ).toEqual({ default: PERM_READ, users: { [gmUid]: PERM_ALL } });

    // Send a message -> icon is locked into message TOML
    await store.sendMessage('0000000000000001', 'こんにちは', { characterId: charId });
    expect(appendedPayloads[0]).toContain('icon = "icon_v1"');

    // Update character icon to icon_v2 -> existing message keeps locked icon_v1
    const ch = store.characters.find((c) => c.manifestId === charId)!;
    await store.updateCharacter(ch, { name: '探索者', icon: 'icon_v2', hideStatus: true });
    expect(store.activeTabMessages[0]?.icon).toBe('icon_v1');

    // Transfer ownership to plUid
    await store.transferCharacterOwnership(charId, plUid);
    const transferredManifest = parseManifestRecord(manifestStore.get(charId)!);
    expect(transferredManifest.metaAuth).toEqual({
      default: PERM_READ,
      users: { [plUid]: PERM_ALL },
    });
    expect(
      transferredManifest.states.find((s) => s.binding === 'argenterie.character.profile')?.auth,
    ).toEqual({ default: PERM_READ, users: { [plUid]: PERM_ALL } });
    expect(
      transferredManifest.states.find((s) => s.binding === 'argenterie.character.status')?.auth,
    ).toEqual({ default: 0, users: { [plUid]: PERM_ALL } });
    expect(
      transferredManifest.states.find((s) => s.binding === 'argenterie.character.secret')?.auth,
    ).toEqual({ default: 0, users: { [plUid]: PERM_ALL } });
    expect(store.characters.find((c) => c.manifestId === charId)?.ownerUserIds).toEqual([plUid]);

    store.dispose();
  });

  it('keeps Lobby connected in metroRender, colors merge edges with branch lane, and bakes icons into standalone HTML without roster', async () => {
    const { buildSceneMetroGraph, computeMetroGeometry, metroLaneColor } = await import(
      '../src/lib/metroRender'
    );
    const { exportRoomOrSceneLog } = await import('../src/lib/roomExport');

    const scenes: import('../src/lib/types').SceneView[] = [
      {
        manifestId: '00000000',
        name: '導入',
        isLobby: true,
        tabletopStateAddr: '0000000000000002',
        parents: [],
        userIds: [],
        localTabs: [
          {
            name: 'シーン',
            addrHex: '0000000000000002',
            binding: 'argenterie.scene.log.シーン',
            isGlobal: false,
            manifestId: '00000000',
            channelPtr: 2,
            canRead: true,
            canWrite: true,
            isOwner: true,
          },
        ],
        panels: [],
        pieces: [],
        bgms: [],
      },
      {
        manifestId: '00000001',
        name: '本流',
        isLobby: false,
        tabletopStateAddr: '0000000100000001',
        parents: ['00000000'],
        userIds: [],
        localTabs: [
          {
            name: 'シーン',
            addrHex: '0000000100000001',
            binding: 'argenterie.scene.log.シーン',
            isGlobal: false,
            manifestId: '00000001',
            channelPtr: 1,
            canRead: true,
            canWrite: true,
            isOwner: true,
          },
        ],
        panels: [],
        pieces: [],
        bgms: [],
      },
      {
        manifestId: '00000002',
        name: '別行動',
        isLobby: false,
        tabletopStateAddr: '0000000200000001',
        parents: ['00000000'],
        userIds: [],
        localTabs: [
          {
            name: 'シーン',
            addrHex: '0000000200000001',
            binding: 'argenterie.scene.log.シーン',
            isGlobal: false,
            manifestId: '00000002',
            channelPtr: 1,
            canRead: true,
            canWrite: true,
            isOwner: true,
          },
        ],
        panels: [],
        pieces: [],
        bgms: [],
      },
      {
        manifestId: '00000003',
        name: '合流',
        isLobby: false,
        tabletopStateAddr: '0000000300000001',
        parents: ['00000001', '00000002'],
        userIds: [],
        localTabs: [
          {
            name: 'シーン',
            addrHex: '0000000300000001',
            binding: 'argenterie.scene.log.シーン',
            isGlobal: false,
            manifestId: '00000003',
            channelPtr: 1,
            canRead: true,
            canWrite: true,
            isOwner: true,
          },
        ],
        panels: [],
        pieces: [],
        bgms: [],
      },
    ];

    // 1. Metro graph keeps Lobby at row 0 and connects children + colors branch & merge edges with lane 1
    const graph = await buildSceneMetroGraph(scenes);
    const geom = computeMetroGeometry(graph);
    expect(geom.nodes.map((n) => [n.node.manifest_id, n.node.row, n.node.lane])).toEqual([
      ['00000000', 0, 0],
      ['00000001', 1, 0],
      ['00000002', 2, 1],
      ['00000003', 3, 0],
    ]);
    const branchEdge = geom.edges.find((e) => e.from === '00000000' && e.to === '00000002');
    const mergeEdge = geom.edges.find((e) => e.from === '00000002' && e.to === '00000003');
    expect(branchEdge?.color).toBe(metroLaneColor(1));
    expect(mergeEdge?.color).toBe(metroLaneColor(1));

    // 2. Standalone HTML export: no roster, header + metro popover button + tab strip + Base64-baked icon
    const iconTin = 'a'.repeat(64);
    const pngBytes = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x01, 0x02]);
    const downloadSpy = vi.fn(async () => pngBytes);
    const fakeApi = {
      downloadUrl: (tin: string) => `/cellar/${tin}/download`,
      download: downloadSpy,
    } as unknown as AlhalteApi;

    const globalTab: import('../src/lib/types').LogTabRef = {
      name: '雑談',
      addrHex: '0000000000000001',
      binding: 'argenterie.lobby.log.雑談',
      isGlobal: true,
      manifestId: '00000000',
      channelPtr: 1,
      canRead: true,
      canWrite: true,
      isOwner: true,
    };

    const htmlOut = await exportRoomOrSceneLog(
      {
        roomId: 'AbCdEf12_',
        roomName: 'テスト卓',
        api: fakeApi,
        scenes,
        activeScene: scenes[0],
        globalTabs: [globalTab],
        characters: [],
        catchupChannel: async (addrHex) => {
          if (addrHex === '0000000000000002') {
            return [
              {
                head: '000000000000000200000001',
                seq: 1,
                timestamp: 1700000100,
                entropy: '1'.repeat(32),
                userId: '1'.repeat(32),
                speaker: '探索者',
                icon: iconTin,
                content: 'ロビー発言',
                ast: [{ type: 'Text', text: 'ロビー発言' }],
                renderedHtml: 'ロビー発言',
                attachments: [],
                deleted: false,
                edited: false,
              },
              {
                head: '000000000000000200000002',
                seq: 2,
                timestamp: 1700000105,
                entropy: '2'.repeat(32),
                userId: '1'.repeat(32),
                speaker: '探索者',
                icon: iconTin,
                content: '2件目',
                ast: [{ type: 'Text', text: '2件目' }],
                renderedHtml: '2件目',
                attachments: [],
                deleted: false,
                edited: false,
              },
            ];
          }
          return [];
        },
      },
      { scope: 'room', format: 'html' },
    );

    // No character roster at top
    expect(htmlOut.content).not.toContain('alht-export-roster');
    // Header with scene title + metro toggle button + metro popover
    expect(htmlOut.content).toContain('id="alht-scene-title"');
    expect(htmlOut.content).toContain('>導入</h1>');
    expect(htmlOut.content).toContain('id="alht-metro-toggle"');
    expect(htmlOut.content).toContain('id="alht-metro-popover"');
    expect(htmlOut.content).toContain('data-scene-target="scene-00000000"');
    expect(htmlOut.content).toContain('data-scene-target="scene-00000003"');
    // Tab strip with local | global tabs (and global tab keeps theme class without "false" suffix)
    expect(htmlOut.content).toContain('class="alht-export-tab-bar"');
    expect(htmlOut.content).toContain('class="alht-export-tab-divider"');
    expect(htmlOut.content).not.toContain('alht-export-tab-btnfalse');
    expect(htmlOut.content).toContain(
      '<button type="button" class="alht-export-tab-btn" aria-pressed="false" data-tab-target="tab-0000000000000001">雑談</button>',
    );
    // Icon statically baked as Base64 data URI, fetched only once, and deduplicated once in <style>
    expect(downloadSpy).toHaveBeenCalledTimes(1);
    const dataUri = 'data:image/png;base64,iVBORw0KGgoBAg==';
    expect(htmlOut.content.split(dataUri).length - 1).toBe(1);
    expect(htmlOut.content).toContain(`.alht-ico-0 { background-image: url("${dataUri}"); }`);
    expect(htmlOut.content.split('alht-avatar-img alht-ico-0').length - 1).toBe(2);
    expect(htmlOut.content).not.toContain(`/cellar/${iconTin}/download`);
  });
});

describe('Local cache for recent rooms & Material You theme persistence', () => {
  function createMemoryStorage(): Pick<Storage, 'getItem' | 'setItem'> {
    const map = new Map<string, string>();
    return {
      getItem: (key: string) => map.get(key) ?? null,
      setItem: (key: string, value: string) => {
        map.set(key, value);
      },
    };
  }

  it('records, deduplicates, updates, removes recent rooms and calculates 2-row cap', () => {
    const mem = createMemoryStorage();
    expect(loadRecentRooms(mem)).toEqual([]);

    recordRecentRoom({ roomId: 'Room00001', name: '第一卓', visitedAt: 100 }, mem);
    recordRecentRoom({ roomId: 'Room00002', name: '第二卓', thumbnail: 'a'.repeat(64), visitedAt: 200 }, mem);
    recordRecentRoom({ roomId: 'Room00001', name: '第一卓(改)', visitedAt: 300 }, mem);

    const list = loadRecentRooms(mem);
    expect(list.map((r) => [r.roomId, r.name])).toEqual([
      ['Room00001', '第一卓(改)'],
      ['Room00002', '第二卓'],
    ]);
    expect(list[1].thumbnail).toBe('a'.repeat(64));

    removeRecentRoom('Room00001', mem);
    expect(loadRecentRooms(mem).map((r) => r.roomId)).toEqual(['Room00002']);

    // Responsive 2-row capacity calculation (min 220px + 16px gap)
    expect(computeMaxRecentRoomsForTwoRows(1072)).toBe(8); // 4 cols * 2 rows
    expect(computeMaxRecentRoomsForTwoRows(760)).toBe(6); // 3 cols * 2 rows
    expect(computeMaxRecentRoomsForTwoRows(480)).toBe(4); // 2 cols * 2 rows
    expect(computeMaxRecentRoomsForTwoRows(320)).toBe(2); // 1 col * 2 rows
    expect(computeMaxRecentRoomsForTwoRows(0)).toBe(8); // fallback 4 cols * 2 rows
  });

  it('persists and restores the last Material You seed ARGB across reloads', () => {
    const mem = createMemoryStorage();
    expect(loadCachedThemeSeedArgb(mem)).toBeNull();

    const crimson = 0xffc62828;
    saveCachedThemeSeedArgb(crimson, mem);
    expect(loadCachedThemeSeedArgb(mem)).toBe(crimson);

    const dummy = document.createElement('div');
    const restored = restoreCachedMaterialYouTheme(dummy, mem);
    expect(restored).toBe(crimson);
    const expectedTokens = applyMaterialYouFromArgb(crimson, null);
    expect(dummy.style.getPropertyValue('--np-color-primary')).toBe(
      expectedTokens['--np-color-primary'],
    );
  });

  it('computes initial tabletop fit scale with margin and respects 10% minimum scale', () => {
    expect(MIN_FIELD_SCALE).toBe(0.1);
    // Desktop landscape viewport (1056x900) with 1920x1080 BGI -> fits width with 88% fill ratio
    expect(computeInitialFitScale(1056, 900, 1920, 1080)).toBeCloseTo((1056 * 0.88) / 1920, 3);
    // Portrait phone viewport (390x844) with 1920x1080 BGI -> fits below old 25% floor cleanly
    const phoneScale = computeInitialFitScale(390, 844, 1920, 1080);
    expect(phoneScale).toBeLessThan(0.25);
    expect(phoneScale).toBeGreaterThanOrEqual(0.1);
    // Very tiny viewport clamps at 10% minimum
    expect(computeInitialFitScale(120, 200, 1920, 1080)).toBe(0.1);
    // Large viewport does not zoom past 100% initially
    expect(computeInitialFitScale(3840, 2160, 1920, 1080)).toBe(1);
  });

  // spec: ARCHITECTURE.md / jargon_execute_batch + incremental timeline cache + structured attachments
  it('caches unchanged timeline heads across incremental catchups and roundtrips structured [[message.attachments]]', async () => {
    const script = {
      name: 'echo_upper',
      code: `
        local generast = require("generast")
        return {
          name = "echo_upper",
          run = function(ast)
            local txt = ast[1] and ast[1].text or ""
            return { generast.Text(string.upper(txt)) }
          end,
        }
      `,
    };
    const scriptTin = 'e'.repeat(64);
    const altScriptTin = 'f'.repeat(64);
    const altScriptCode = [
      'local g = require("generast")',
      'return {',
      '  name = "exclaim",',
      '  run = function(ast)',
      '    return g.walk(ast, function(t) return g.Text(t .. "!") end)',
      '  end,',
      '}',
    ].join('\n');

    const entry: ChannelCacheEntry = {
      localHeadSeq: 1,
      rawItems: new Map([
        [
          1,
          {
            head: '000000000000000100000001',
            seq: 1,
            timestamp: 1700000001,
            entropy: 'a'.repeat(32),
            account_id: '00000000000000000000000000000001',
            payload: [
              '[message]',
              'content = "hello"',
              'speaker = "Alice"',
              'picture = "2222222222222222222222222222222222222222222222222222222222222222"',
              '[[message.attachments]]',
              'tin = "1111111111111111111111111111111111111111111111111111111111111111"',
              'name = "map.png"',
              'mime = "image/png"',
              '[message.lock]',
              `extensions = ["${scriptTin}"]`,
            ].join('\n'),
          },
        ],
      ]),
      messages: [],
    };
    const ctx = {
      roomId: 'room1',
      api: {
        getSnapshots: async () => [],
        download: async (tin: string) =>
          new TextEncoder().encode(tin === altScriptTin ? altScriptCode : script.code),
      },
      manifests: [],
      postmaskTable: undefined,
      isRoomOwner: true,
      characters: [],
      scenes: [],
      activeScene: undefined,
      snapshotCache: new Map<string, Record<string, string>>(),
      activeJargonExtensions: [scriptTin],
    };

    const first = await resolveChannelTimeline(ctx, '0000000000000001', entry);
    expect(first).toHaveLength(1);
    expect(first[0].renderedHtml).toBe('HELLO');
    expect(first[0].picture).toBe('2'.repeat(64));
    expect(first[0].extensions).toEqual([scriptTin]);
    expect(first[0].attachments).toEqual([
      {
        tin: '1111111111111111111111111111111111111111111111111111111111111111',
        name: 'map.png',
        mime: 'image/png',
      },
    ]);
    const serializedToml = serializeMessageToml(first[0]);
    expect(serializedToml).toContain('[[message.attachments]]');
    expect(serializedToml).toContain('name = "map.png"');

    // Change room's active Jargon pipeline: message 1 MUST retain its locked extensions (`scriptTin`)
    // while message 2 (with no speaker) falls back to 'Anonymous' and uses the new pipeline (`altScriptTin`)
    ctx.activeJargonExtensions = [altScriptTin];
    const cachedAstRef = first[0].ast;
    entry.rawItems.set(2, {
      head: '000000000000000100000002',
      seq: 2,
      timestamp: 1700000002,
      entropy: 'b'.repeat(32),
      account_id: '00000000000000000000000000000001',
      payload: `[message]\ncontent = "world"\n[message.lock]\nextensions = ["${altScriptTin}"]\n`,
    });
    entry.localHeadSeq = 2;

    const second = await resolveChannelTimeline(ctx, '0000000000000001', entry);
    expect(second).toHaveLength(2);
    expect(second[0].ast).toBe(cachedAstRef);
    expect(second[0].renderedHtml).toBe('HELLO');
    expect(second[1].speaker).toBe('Anonymous');
    expect(second[1].renderedHtml).toBe('world!');

    // Edit head 1: keeps original entropy & locked extensions (`scriptTin`), re-evaluates only head 1
    const cachedAst2Ref = second[1].ast;
    entry.rawItems.set(3, {
      head: '000000000000000100000003',
      seq: 3,
      timestamp: 1700000003,
      entropy: 'c'.repeat(32),
      account_id: '00000000000000000000000000000001',
      payload: '[message]\nop = "edit"\ntarget = "000000000000000100000001"\ncontent = "edited"\n',
    });
    entry.localHeadSeq = 3;

    const third = await resolveChannelTimeline(ctx, '0000000000000001', entry);
    expect(third[0].renderedHtml).toBe('EDITED');
    expect(third[0].entropy).toBe('a'.repeat(32));
    expect(third[0].extensions).toEqual([scriptTin]);
    expect(third[0].ast).not.toBe(cachedAstRef);
    expect(third[1].ast).toBe(cachedAst2Ref);
  });
});
