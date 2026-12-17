import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import LogComposer from '../src/components/Room/LogComposer.svelte';
import { AlhalteApi } from '../src/lib/api';
import type { CharacterView } from '../src/lib/types';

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

  // Regression test for iOS Safari chat palette tap-to-apply (focusout fires with relatedTarget=null before touchend/click)
  it('applies chat palette suggestions on iOS Safari touch sequence and remains usable after sending', async () => {
    const sent: string[] = [];
    const char: CharacterView = {
      manifestId: '00000001',
      profileStateAddr: '0000000100000001',
      statusStateAddr: '0000000100000002',
      secretStateAddr: '0000000100000003',
      ownerUserIds: [],
      name: '光天使',
      canReadStatus: true,
      canWriteStatus: true,
      initiative: 12,
      statuses: [],
      parameters: [],
      emotions: [],
      memo: '',
      refUrl: '',
      chatPalette: [
        'CCB<=50 【こぶし】',
        'CCB<=65 【キック】',
        'CCB<=70 【ライフル】',
      ],
    };

    const target = document.createElement('div');
    document.body.appendChild(target);
    const instance = mount(LogComposer, {
      target,
      props: {
        activeTabAddr: '0000000000000001',
        canWriteActiveTab: true,
        characters: [char],
        selectedCharacterId: '00000001',
        onSendMessage: (payload) => {
          sent.push(payload.content);
        },
      },
    });
    flushSync();

    const textarea = target.querySelector<HTMLTextAreaElement>('textarea.composer-textarea');
    expect(textarea).not.toBeNull();

    const typeText = (val: string) => {
      textarea!.focus();
      textarea!.dispatchEvent(new FocusEvent('focusin', { bubbles: true }));
      textarea!.value = val;
      textarea!.selectionStart = val.length;
      textarea!.selectionEnd = val.length;
      textarea!.dispatchEvent(new Event('input', { bubbles: true }));
      flushSync();
    };

    const dispatchTouch = (el: HTMLElement, type: string, clientX: number, clientY: number) => {
      const evt = new Event(type, { bubbles: true, cancelable: true }) as Event & {
        touches?: Array<{ clientX: number; clientY: number }>;
      };
      if (type !== 'touchend') {
        Object.defineProperty(evt, 'touches', {
          value: [{ clientX, clientY }],
        });
      }
      el.dispatchEvent(evt);
      flushSync();
    };

    // 1. Type "CCB" -> 3 suggestions appear
    typeText('CCB');
    let items = target.querySelectorAll<HTMLElement>('.mention-suggestions li button');
    expect(items.length).toBe(3);

    // 2. Simulate scrolling the suggestion list (touchmove > 8px) -> should NOT apply
    dispatchTouch(items[1], 'touchstart', 50, 100);
    dispatchTouch(items[1], 'touchmove', 50, 130);
    dispatchTouch(items[1], 'touchend', 50, 130);
    expect(textarea!.value).toBe('CCB');

    // 3. Simulate iOS Safari tap on "CCB<=65 【キック】":
    //    touchstart -> focusout(relatedTarget: null) -> touchend -> delayed synthetic click
    dispatchTouch(items[1], 'touchstart', 50, 100);
    textarea!.dispatchEvent(
      new FocusEvent('focusout', { bubbles: true, relatedTarget: null }),
    );
    flushSync();
    // Suggestion list must still be mounted during the touch gesture!
    expect(target.querySelector('.mention-suggestions')).not.toBeNull();
    dispatchTouch(items[1], 'touchend', 50, 100);
    expect(textarea!.value).toBe('CCB<=65 【キック】');

    // 4. Send the message and type "CCB" again -> suggestions must reappear and apply cleanly
    const sendBtn = target.querySelector<HTMLButtonElement>('button[aria-label="送信"]');
    expect(sendBtn).not.toBeNull();
    sendBtn!.click();
    await new Promise((r) => setTimeout(r, 10));
    flushSync();
    expect(sent).toEqual(['CCB<=65 【キック】']);
    expect(textarea!.value).toBe('');

    typeText('CCB');
    items = target.querySelectorAll<HTMLElement>('.mention-suggestions li button');
    expect(items.length).toBe(3);

    dispatchTouch(items[2], 'touchstart', 50, 100);
    textarea!.dispatchEvent(
      new FocusEvent('focusout', { bubbles: true, relatedTarget: null }),
    );
    flushSync();
    dispatchTouch(items[2], 'touchend', 50, 100);
    expect(textarea!.value).toBe('CCB<=70 【ライフル】');

    unmount(instance);
    target.remove();
  });

  // Regression test: switching to a non-lobby scene must not throw (canOwnManifest exported),
  // must show the active scene's permissions (not Lobby), and must batch-flush on 確定.
  it('opens ScenePermissionsModal for the active non-lobby scene and batch-flushes on confirm', async () => {
    const gmUid = '11111111111111111111111111111111';
    const plUid = '22222222222222222222222222222222';
    const manifestSetCalls: Array<{ manifestId: string; body: string }> = [];

    const manifestsMap = new Map<string, { manifest_id: string; timestamp: number; body: string }>([
      [
        '00000000',
        {
          manifest_id: '00000000',
          timestamp: 100,
          body: [
            '[room.auth]',
            'default = 0b0110',
            `"${gmUid}" = 0b0111`,
            '[room.postmask]',
            'default = 0b00001111',
            `"${gmUid}" = 0b11111111`,
            '[[state]]',
            'binding = "argenterie.lobby.roomdata"',
            'ptr = 1',
            '[state.auth]',
            'default = 0b0110',
            '[[state]]',
            'binding = "argenterie.scene.tabletop"',
            'ptr = 2',
            '[state.auth]',
            'default = 0b0110',
            '[[channel]]',
            'binding = "argenterie.scene.log.シーン"',
            'ptr = 1',
            '[channel.auth]',
            'default = 0b0110',
          ].join('\n'),
        },
      ],
      [
        '00000001',
        {
          manifest_id: '00000001',
          timestamp: 110,
          body: [
            '[meta]',
            'scheme = "argenterie.scene"',
            'parents = ["00000000"]',
            '[meta.auth]',
            'default = 0b0000',
            `"${gmUid}" = 0b0111`,
            `"${plUid}" = 0b0100`,
            '[[state]]',
            'binding = "argenterie.scene.tabletop"',
            'ptr = 1',
            '[state.auth]',
            'default = 0b0000',
            `"${gmUid}" = 0b0111`,
            `"${plUid}" = 0b0110`,
            '[[channel]]',
            'binding = "argenterie.scene.log.シーン"',
            'ptr = 1',
            '[channel.auth]',
            'default = 0b0000',
            `"${gmUid}" = 0b0111`,
            `"${plUid}" = 0b0110`,
          ].join('\n'),
        },
      ],
    ]);

    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith('/maitre-d/current')) {
        return new Response(
          `user_id = "${gmUid}"\nusername = "gm"\ndispname = "GM"\nexpired_at = 2000000000\n`,
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.endsWith('/maitre-d/users')) {
        return new Response(
          `[[users]]\nuser_id = "${gmUid}"\nusername = "gm"\ndispname = "GM"\n[[users]]\nuser_id = "${plUid}"\nusername = "pl"\ndispname = "PL太郎"\n`,
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/members')) {
        return new Response(
          `[[members]]\nuser_id = "${gmUid}"\nactive = true\n[[members]]\nuser_id = "${plUid}"\nactive = true\n`,
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/manifest/list')) {
        const blocks = [...manifestsMap.values()].map(
          (m) =>
            `[[manifests]]\nmanifest_id = "${m.manifest_id}"\ntimestamp = ${m.timestamp}\nbody = """\n${m.body}\n"""`,
        );
        return new Response(blocks.join('\n\n'), {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      const setMatch = /\/manifest\/([0-9a-f]{8})\/set$/.exec(url);
      if (setMatch) {
        const body = String(init?.body ?? '');
        manifestSetCalls.push({ manifestId: setMatch[1], body });
        manifestsMap.set(setMatch[1], { manifest_id: setMatch[1], timestamp: 200, body });
        return new Response('', { status: 200 });
      }
      if (url.includes('/state/0000000000000002/read')) {
        return new Response('incrn = "0000000000000001"\nseq = 1\n[entries]\nname = "ロビー"\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/state/0000000100000001/read')) {
        return new Response('incrn = "0000000000000002"\nseq = 1\n[entries]\nname = "密談シーン"\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/state/') && url.endsWith('/read')) {
        return new Response('incrn = "0000000000000001"\nseq = 1\n[entries]\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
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

    // Switch to non-lobby scene "密談シーン" via SceneMetroPopover
    const metroBtn = target.querySelector<HTMLButtonElement>('button[aria-label="シーンメトロ"]');
    expect(metroBtn).not.toBeNull();
    metroBtn!.click();
    await new Promise((r) => setTimeout(r, 40));
    flushSync();

    const secretSceneRow = target.querySelector<HTMLButtonElement>(
      'button[aria-label="密談シーン"]',
    );
    expect(secretSceneRow).not.toBeNull();
    secretSceneRow!.click();
    await new Promise((r) => setTimeout(r, 40));
    flushSync();

    // Open LogPanel 3-dot menu and click "権限設定"
    const menuBtn = target.querySelector<HTMLButtonElement>('button[aria-label="ログ出力メニュー"]');
    expect(menuBtn).not.toBeNull();
    menuBtn!.click();
    await new Promise((r) => setTimeout(r, 20));
    flushSync();

    const permItem = [...target.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((el) =>
      el.textContent?.includes('権限設定'),
    );
    expect(permItem).not.toBeNull();
    permItem!.click();
    await new Promise((r) => setTimeout(r, 40));
    flushSync();

    const dialog = target.querySelector<HTMLDialogElement>('dialog.scene-permissions-dialog');
    expect(dialog).not.toBeNull();
    // Must display active non-lobby scene's title, NOT Lobby!
    expect(dialog!.textContent).toContain('密談シーン の権限設定');
    expect(dialog!.textContent).not.toContain('ロビーの盤面・シーンタブの権限を設定します');
    // Invited secret-scene PL with tabletop=rw & meta=r must display as "参加"
    expect(dialog!.textContent).toContain('PL太郎');
    expect(dialog!.textContent).toContain('参加');

    // Change default permission from "非公開" -> "閲覧のみ" in draft
    const defaultBtn = [...dialog!.querySelectorAll<HTMLButtonElement>('button')].find((b) =>
      b.textContent?.includes('非公開'),
    );
    expect(defaultBtn).not.toBeNull();
    defaultBtn!.click();
    flushSync();

    const readOnlyItem = [...dialog!.querySelectorAll<HTMLElement>('[role="menuitemradio"]')].find(
      (el) => el.textContent?.includes('閲覧のみ'),
    );
    expect(readOnlyItem).not.toBeNull();
    readOnlyItem!.click();
    flushSync();

    // Must NOT have flushed to server yet (batch mode)
    expect(manifestSetCalls).toHaveLength(0);

    // Click "確定" -> flushes ONCE for manifest 00000001
    const confirmBtn = [...dialog!.querySelectorAll<HTMLButtonElement>('button')].find(
      (b) => b.textContent?.trim() === '確定',
    );
    expect(confirmBtn).not.toBeNull();
    expect(confirmBtn!.disabled).toBe(false);
    confirmBtn!.click();
    await new Promise((r) => setTimeout(r, 40));
    flushSync();

    expect(manifestSetCalls).toHaveLength(1);
    expect(manifestSetCalls[0].manifestId).toBe('00000001');
    expect(manifestSetCalls[0].body).toContain('default = 4');

    unmount(instance);
    target.remove();
  });

  it('batch-flushes RoomSettingsModal auth and Jargon edits on confirm and discards on cancel', async () => {
    const gmUid = '11111111111111111111111111111111';
    const manifestSetCalls: Array<{ manifestId: string; body: string }> = [];
    const stateMutateCalls: Array<{ addr: string; body: string }> = [];

    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith('/maitre-d/current')) {
        return new Response(
          `user_id = "${gmUid}"\nusername = "gm"\ndispname = "GM"\nexpired_at = 2000000000\n`,
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/members')) {
        return new Response(`[[members]]\nuser_id = "${gmUid}"\nactive = true\n`, {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.endsWith('/maitre-d/users')) {
        return new Response(
          `[[users]]\nuser_id = "${gmUid}"\nusername = "gm"\ndispname = "GM"\n`,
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
            'default = 0b0110',
            `"${gmUid}" = 0b0111`,
            '[room.postmask]',
            'default = 0b00001111',
            `"${gmUid}" = 0b11111111`,
            '[[state]]',
            'binding = "argenterie.lobby.roomdata"',
            'ptr = 1',
            '[state.auth]',
            'default = 0b0100',
            `"${gmUid}" = 0b0111`,
            '[[state]]',
            'binding = "argenterie.scene.tabletop"',
            'ptr = 2',
            '[state.auth]',
            'default = 0b0110',
            '[[channel]]',
            'binding = "argenterie.scene.log.シーン"',
            'ptr = 1',
            '[channel.auth]',
            'default = 0b0110',
            '"""',
          ].join('\n'),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      const setMatch = /\/manifest\/([0-9a-f]{8})\/set$/.exec(url);
      if (setMatch) {
        manifestSetCalls.push({ manifestId: setMatch[1], body: String(init?.body ?? '') });
        return new Response('', { status: 200 });
      }
      const mutMatch = /\/state\/([0-9a-f]{16})\/mutate$/.exec(url);
      if (mutMatch) {
        stateMutateCalls.push({ addr: mutMatch[1], body: String(init?.body ?? '') });
        return new Response('incrn = "0000000000000001"\nseq = 2\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/state/') && url.endsWith('/read')) {
        return new Response(
          'incrn = "0000000000000001"\nseq = 1\n[entries]\nname = "テスト卓"\nextensions = "[\\"coc6\\",\\"aozora\\"]"\n',
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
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

    // Open room menu -> 部屋設定
    const pillBtn = target.querySelector<HTMLButtonElement>('.room-menu-pill button');
    expect(pillBtn).not.toBeNull();
    pillBtn!.click();
    await new Promise((r) => setTimeout(r, 20));
    flushSync();

    const settingsItem = [...target.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((el) =>
      el.textContent?.includes('部屋設定'),
    );
    expect(settingsItem).not.toBeNull();
    settingsItem!.click();
    await new Promise((r) => setTimeout(r, 40));
    flushSync();

    const dialog = target.querySelector<HTMLDialogElement>('dialog.room-settings-dialog');
    expect(dialog).not.toBeNull();

    // Change default role from PL -> 観戦 and delete one Jargon item in draft
    const plBtn = [...dialog!.querySelectorAll<HTMLButtonElement>('button')].find(
      (b) => b.textContent?.includes('PL') && !b.textContent?.includes('GM'),
    );
    expect(plBtn).not.toBeNull();
    plBtn!.click();
    flushSync();

    const specItem = [...dialog!.querySelectorAll<HTMLElement>('[role="menuitemradio"]')].find(
      (el) => el.textContent?.trim() === '観戦',
    );
    expect(specItem).not.toBeNull();
    specItem!.click();
    flushSync();

    const deleteJargonBtn = dialog!.querySelector<HTMLButtonElement>('button[aria-label="削除"]');
    expect(deleteJargonBtn).not.toBeNull();
    deleteJargonBtn!.click();
    flushSync();

    // Still zero server mutations while editing draft
    expect(manifestSetCalls).toHaveLength(0);
    expect(stateMutateCalls).toHaveLength(0);

    // Confirm -> flushes root manifest auth once and roomdata extensions once
    const confirmBtn = [...dialog!.querySelectorAll<HTMLButtonElement>('button')].find(
      (b) => b.textContent?.trim() === '確定',
    );
    expect(confirmBtn).not.toBeNull();
    expect(confirmBtn!.disabled).toBe(false);
    confirmBtn!.click();
    await new Promise((r) => setTimeout(r, 40));
    flushSync();

    expect(manifestSetCalls).toHaveLength(1);
    expect(manifestSetCalls[0].manifestId).toBe('00000000');
    expect(stateMutateCalls).toHaveLength(1);
    expect(stateMutateCalls[0].addr).toBe('0000000000000001');

    unmount(instance);
    target.remove();
  });
});
