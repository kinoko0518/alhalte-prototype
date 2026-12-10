import { mount, unmount } from 'svelte';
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
});
