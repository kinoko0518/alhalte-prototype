import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { AlhalteApi } from '../src/lib/api';

function createMockApi(): AlhalteApi {
  const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url.endsWith('/maitre-d/current')) {
      return new Response('unauthorized', { status: 401 });
    }
    if (url.endsWith('/maitre-d/requirement')) {
      return new Response(
        '[register]\nusername = "lower+snake"\npassword = "password"\ndispname = "string"\nicon = "image/webp;base64"\n\n[login]\nusername = "lower+snake"\npassword = "password"\n',
        { status: 200, headers: { 'Content-Type': 'application/toml' } },
      );
    }
    if (url.includes('/manifest/list')) {
      return new Response(
        '[[manifests]]\nmanifest_id = "00000000"\ntimestamp = 1700000000\nbody = """\n[room.auth]\ndefault = 0b0110\n[room.postmask]\ndefault = 0b00001111\n"""\n',
        { status: 200, headers: { 'Content-Type': 'application/toml' } },
      );
    }
    return new Response('', { status: 200, headers: { 'Content-Type': 'application/toml' } });
  });
  return new AlhalteApi('', fetchMock as unknown as typeof fetch);
}

describe('Argenterie App routing & UI smoke tests', () => {
  it('mounts HomeScreen on route /', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const instance = mount(App, {
      target,
      props: { initialPath: '/', api: createMockApi() },
    });
    expect(target.innerHTML.length).toBeGreaterThan(0);
    unmount(instance);
    target.remove();
  });

  // spec: 9-char Base64URL RoomId routing (/banquette/{9char})
  it('mounts RoomView on route /banquette/AbCdEf12_', () => {
    const target = document.createElement('div');
    document.body.appendChild(target);
    const instance = mount(App, {
      target,
      props: {
        initialPath: '/banquette/AbCdEf12_',
        api: createMockApi(),
      },
    });
    expect(target.querySelector('.room-shell')).not.toBeNull();
    expect(target.querySelector('.island-layer')).not.toBeNull();
    unmount(instance);
    target.remove();
  });

  it('renders CharacterIsland, roster dialog, and LogComposer cleanly when characters exist', async () => {
    const uid = '11111111111111111111111111111111';
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith('/maitre-d/current')) {
        return new Response(
          `user_id = "${uid}"\nusername = "gm"\ndispname = "GM"\nexpired_at = 2000000000\n`,
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/manifest/list')) {
        return new Response(
          [
            '[[manifests]]',
            'manifest_id = "00000000"',
            'timestamp = 100',
            'body = """',
            '[room.auth]',
            'default = 0b0111',
            '[room.postmask]',
            'default = 0b11111111',
            '[[state]]',
            'binding = "argenterie.lobby.roomdata"',
            'ptr = 1',
            '[state.auth]',
            'default = 0b0111',
            '[[state]]',
            'binding = "argenterie.scene.tabletop"',
            'ptr = 2',
            '[state.auth]',
            'default = 0b0111',
            '[[channel]]',
            'binding = "argenterie.scene.log.シーン"',
            'ptr = 1',
            '[channel.auth]',
            'default = 0b0111',
            '"""',
            '',
            '[[manifests]]',
            'manifest_id = "00000001"',
            'timestamp = 110',
            'body = """',
            '[meta]',
            'scheme = "argenterie.character"',
            'name = "探索者テスト"',
            '[meta.auth]',
            'default = 0b0100',
            '[[state]]',
            'binding = "argenterie.character.profile"',
            'ptr = 1',
            '[state.auth]',
            'default = 0b0111',
            '[[state]]',
            'binding = "argenterie.character.status"',
            'ptr = 2',
            '[state.auth]',
            'default = 0b0111',
            '"""',
          ].join('\n'),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/state/0000000000000002/read')) {
        return new Response(
          'incrn = "0000000000000001"\nseq = 1\n[entries]\n"pieces.abcd1234.linkedTo" = "00000001"\n',
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/state/0000000100000001/read')) {
        return new Response(
          'incrn = "0000000000000002"\nseq = 1\n[entries]\nname = "探索者テスト"\nchatPalette = "[\\"1d100<=50 目星\\"]"\n',
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/state/0000000100000002/read')) {
        return new Response(
          'incrn = "0000000000000003"\nseq = 1\n[entries]\n"argenterie.status.initiative" = "12"\n"argenterie.status.HP.value" = "10"\n"argenterie.status.HP.max" = "10"\n',
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/state/') && url.endsWith('/read')) {
        return new Response('incrn = "0000000000000001"\nseq = 1\n[entries]\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/channel/') && url.includes('/catchup')) {
        return new Response('', { status: 200, headers: { 'Content-Type': 'application/toml' } });
      }
      return new Response('', { status: 200, headers: { 'Content-Type': 'application/toml' } });
    });

    const target = document.createElement('div');
    document.body.appendChild(target);
    const api = new AlhalteApi({
      baseUrl: 'https://vtt.example',
      fetchImpl: fetchMock as unknown as typeof fetch,
    });
    api.subscribeNotify = () => () => {};
    const instance = mount(App, {
      target,
      props: {
        initialPath: '/banquette/AbCdEf12_',
        api,
      },
    });
    flushSync();

    await new Promise((r) => setTimeout(r, 80));
    flushSync();

    expect(
      target.querySelector('.character-slot'),
      `calls=${JSON.stringify(fetchMock.mock.calls.map((c) => c[0]))} html=${target.innerHTML.slice(0, 400)}`,
    ).not.toBeNull();
    expect(target.textContent).toContain('探索者テスト');

    const rosterBtn = target.querySelector<HTMLButtonElement>(
      'button[aria-label="全キャラクター一覧"]',
    );
    expect(rosterBtn).not.toBeNull();
    rosterBtn?.click();
    await new Promise((r) => setTimeout(r, 20));
    expect(target.textContent).toContain('現在の盤面に駒を配置済み');

    unmount(instance);
    target.remove();
  });
});
