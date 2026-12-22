import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { flushSync, mount, unmount } from 'svelte';
import { describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import LogComposer from '../src/components/Room/log/Composer.svelte';
import LogMessageItem from '../src/components/Room/log/MessageItem.svelte';
import LogPanel from '../src/components/Room/log/Panel.svelte';
import NovelLayer from '../src/components/Room/NovelLayer.svelte';
import { AlhalteApi } from '../src/lib/api';
import { RECENT_ROOMS_STORAGE_KEY, recordRecentRoom } from '../src/lib/localCache';
import type { RoomStore } from '../src/lib/roomStore.svelte';
import type { CharacterView, ChatMessage } from '../src/lib/types';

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
          'incrn = "0000000000000001"\nseq = 1\n[entries]\n"pieces.abcd1234.linkedTo" = \'"00000001"\'\n',
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/state/0000000100000001/read')) {
        return new Response(
          'incrn = "0000000000000002"\nseq = 1\n[entries]\nname = \'"探索者テスト"\'\nchatPalette = \'["1d100<=50 目星"]\'\n',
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
    api.subscribeNotify = () => () => { };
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
      'button[aria-label="キャラクター一覧"]',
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
        return new Response('incrn = "0000000000000001"\nseq = 1\n[entries]\nname = \'"ロビー"\'\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/state/0000000100000001/read')) {
        return new Response('incrn = "0000000000000002"\nseq = 1\n[entries]\nname = \'"密談シーン"\'\n', {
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
    api.subscribeNotify = () => () => { };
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

    // Open LogPanel 3-dot menu and verify reorganized items (共有 / シーン設定 / タブ設定 / 出力)
    const menuBtn = target.querySelector<HTMLButtonElement>('button[aria-label="ログ出力メニュー"]');
    expect(menuBtn).not.toBeNull();
    menuBtn!.click();
    await new Promise((r) => setTimeout(r, 20));
    flushSync();

    const menuItems = [...target.querySelectorAll<HTMLElement>('[role="menuitem"]')];
    expect(menuItems.some((el) => el.textContent?.includes('タブ設定'))).toBe(true);
    const sceneSettingsItem = menuItems.find((el) => el.textContent?.includes('シーン設定'));
    expect(sceneSettingsItem).not.toBeNull();
    sceneSettingsItem!.click();
    await new Promise((r) => setTimeout(r, 40));
    flushSync();

    const dialog = target.querySelector<HTMLDialogElement>('dialog.resource-settings-dialog');
    expect(dialog).not.toBeNull();
    // Must display active non-lobby scene's name in input, NOT Lobby!
    expect(dialog!.textContent).toContain('シーン設定');
    const nameInput = dialog!.querySelector<HTMLInputElement>('input');
    expect(nameInput?.value).toBe('密談シーン');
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
    api.subscribeNotify = () => () => { };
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

  it('filters roster by explicit ownership via SegmentedButton, restricts speaker selector to explicitly owned characters, uses tonal delete button, and caps metro/speaker menus to 12 rows', async () => {
    const gmUid = '11111111111111111111111111111111';
    const plUid = '22222222222222222222222222222222';

    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith('/maitre-d/current')) {
        return new Response(
          `user_id = "${gmUid}"\nusername = "gm"\ndispname = "GM"\nexpired_at = 2000000000\n`,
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
            '"""',
            '',
            '[[manifests]]',
            'manifest_id = "00000001"',
            'timestamp = 110',
            'body = """',
            '[meta]',
            'scheme = "argenterie.character"',
            '[meta.auth]',
            'default = 0b0100',
            `"${gmUid}" = 0b0111`,
            '[[state]]',
            'binding = "argenterie.character.profile"',
            'ptr = 1',
            '[state.auth]',
            'default = 0b0100',
            `"${gmUid}" = 0b0111`,
            '[[state]]',
            'binding = "argenterie.character.status"',
            'ptr = 2',
            '[state.auth]',
            'default = 0b0110',
            `"${gmUid}" = 0b0111`,
            '"""',
            '',
            '[[manifests]]',
            'manifest_id = "00000002"',
            'timestamp = 120',
            'body = """',
            '[meta]',
            'scheme = "argenterie.character"',
            '[meta.auth]',
            'default = 0b0100',
            `"${plUid}" = 0b0111`,
            '[[state]]',
            'binding = "argenterie.character.profile"',
            'ptr = 1',
            '[state.auth]',
            'default = 0b0100',
            `"${plUid}" = 0b0111`,
            '[[state]]',
            'binding = "argenterie.character.status"',
            'ptr = 2',
            '[state.auth]',
            'default = 0b0110',
            `"${plUid}" = 0b0111`,
            '"""',
          ].join('\n'),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/state/0000000000000002/read')) {
        return new Response('incrn = "0000000000000001"\nseq = 1\n[entries]\nname = \'"ロビー"\'\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/state/0000000100000001/read')) {
        return new Response('incrn = "0000000000000002"\nseq = 1\n[entries]\nname = \'"GMのNPC"\'\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/state/0000000200000001/read')) {
        return new Response('incrn = "0000000000000003"\nseq = 1\n[entries]\nname = \'"PLの探索者"\'\n', {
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
    api.subscribeNotify = () => () => { };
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

    // 1. Speaker selector only lists explicitly owned characters ("GMのNPC"), not "PLの探索者"
    const speakerBtn = target.querySelector<HTMLButtonElement>(
      'button[aria-label="キャラクターを選択"]',
    );
    expect(speakerBtn).not.toBeNull();
    speakerBtn!.click();
    flushSync();
    const speakerMenu = target.querySelector<HTMLElement>('.composer-char-menu');
    expect(speakerMenu).not.toBeNull();
    expect(speakerMenu!.textContent).toContain('GMのNPC');
    expect(speakerMenu!.textContent).not.toContain('PLの探索者');

    // 2. Scene metro wraps canvas in 12-row max-height (480px) scroll container
    const metroBtn = target.querySelector<HTMLButtonElement>('button[aria-label="シーンメトロ"]');
    expect(metroBtn).not.toBeNull();
    metroBtn!.click();
    await new Promise((r) => setTimeout(r, 40));
    flushSync();
    const metroScroll = target.querySelector<HTMLElement>('.metro-scroll');
    expect(metroScroll).not.toBeNull();
    expect(metroScroll!.style.maxHeight).toBe('480px');

    // 3. Roster modal renamed to "キャラクター一覧" with SegmentedButton ("自分のキャラ" / "すべてのキャラ")
    const rosterBtn = target.querySelector<HTMLButtonElement>(
      'button[aria-label="キャラクター一覧"]',
    );
    expect(rosterBtn).not.toBeNull();
    rosterBtn!.click();
    await new Promise((r) => setTimeout(r, 20));
    flushSync();

    const rosterDialog = [...target.querySelectorAll<HTMLDialogElement>('dialog')].find((d) =>
      d.textContent?.includes('キャラクター一覧'),
    );
    expect(rosterDialog).not.toBeNull();
    expect(rosterDialog!.textContent).not.toContain('全キャラクター一覧');

    const rosterSegmented = rosterDialog!.querySelector<HTMLElement>('.roster-filter-segmented');
    expect(rosterSegmented).not.toBeNull();

    const mineRadio = rosterDialog!.querySelector<HTMLInputElement>(
      'input[name="character-roster-filter"][value="mine"]',
    );
    const allRadio = rosterDialog!.querySelector<HTMLInputElement>(
      'input[name="character-roster-filter"][value="all"]',
    );
    expect(mineRadio?.checked).toBe(true);
    expect(rosterDialog!.textContent).toContain('GMのNPC');
    expect(rosterDialog!.textContent).not.toContain('PLの探索者');

    allRadio!.click();
    flushSync();
    expect(allRadio?.checked).toBe(true);
    expect(rosterDialog!.textContent).toContain('GMのNPC');
    expect(rosterDialog!.textContent).toContain('PLの探索者');

    // 4. CharacterEditModal delete button uses tonal variant instead of outlined
    const editCharBtn = rosterDialog!.querySelector<HTMLButtonElement>(
      'button[aria-label="キャラクターを編集"]',
    );
    expect(editCharBtn).not.toBeNull();
    editCharBtn!.click();
    await new Promise((r) => setTimeout(r, 20));
    flushSync();

    const deleteBtn = target.querySelector<HTMLButtonElement>('button.char-delete-pill-btn');
    expect(deleteBtn).not.toBeNull();
    expect(deleteBtn!.classList.contains('tonal')).toBe(true);
    expect(deleteBtn!.classList.contains('outlined')).toBe(false);

    unmount(instance);
    target.remove();
  });

  it('displays up to two rows of recently visited rooms on HomeScreen from local cache', async () => {
    window.localStorage.removeItem(RECENT_ROOMS_STORAGE_KEY);
    for (let i = 1; i <= 10; i += 1) {
      recordRecentRoom({
        roomId: `Room000${String(i).padStart(2, '0')}`,
        name: `最近の卓 ${i}`,
        visitedAt: 1000 + i,
      });
    }

    const uid = '11111111111111111111111111111111';
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith('/maitre-d/current')) {
        return new Response(
          `user_id = "${uid}"\nusername = "gm"\ndispname = "GM"\nexpired_at = 2000000000\n`,
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.endsWith('/maitre-d/requirement')) {
        return new Response(
          '[register]\nusername = "lower+snake"\npassword = "password"\ndispname = "string"\nicon = "image/webp;base64"\n\n[login]\nusername = "lower+snake"\npassword = "password"\n',
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.endsWith('/maitre-d/list')) {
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
      props: { initialPath: '/', api },
    });
    flushSync();
    await new Promise((r) => setTimeout(r, 60));
    flushSync();

    const recentSection = target.querySelector<HTMLElement>('[data-testid="recent-rooms-list"]');
    expect(recentSection).not.toBeNull();
    const cards = recentSection!.querySelectorAll('[data-testid^="recent-room-card-"]');
    // Fallback width (0 in jsdom) caps at 4 cols * 2 rows = 8 cards (newest first)
    expect(cards).toHaveLength(8);
    expect(cards[0].getAttribute('data-testid')).toBe('recent-room-card-Room00010');
    expect(cards[7].getAttribute('data-testid')).toBe('recent-room-card-Room00003');

    window.localStorage.removeItem(RECENT_ROOMS_STORAGE_KEY);
    unmount(instance);
    target.remove();
  });

  it('scrolls LogPanel message list to bottom after initial message load and on first open', async () => {
    const uid = '11111111111111111111111111111111';
    const messagesToml = Array.from({ length: 15 }, (_, i) => {
      const seq = i + 1;
      const head = `0000000000000001${seq.toString(16).padStart(8, '0')}`;
      return [
        '[[messages]]',
        `head = "${head}"`,
        `seq = ${seq}`,
        `timestamp = ${1700000000 + seq}`,
        `entropy = "${'a'.repeat(32)}"`,
        `account_id = "${uid}"`,
        `payload = """`,
        '[message]',
        `speaker = "PL"`,
        `content = "メッセージ ${seq}"`,
        '"""',
      ].join('\n');
    }).join('\n\n');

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
          ].join('\n'),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/channel/0000000000000001/catchup')) {
        return new Response(messagesToml, {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/state/') && url.endsWith('/read')) {
        return new Response('incrn = "0000000000000001"\nseq = 1\n[entries]\nname = "ロビー"\n', {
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
    api.subscribeNotify = () => () => { };
    const instance = mount(App, {
      target,
      props: { initialPath: '/banquette/AbCdEf12_', api },
    });
    flushSync();

    // Define scrollable metrics on the message list before messages arrive
    const listEl = target.querySelector<HTMLDivElement>('.message-list');
    expect(listEl).not.toBeNull();
    Object.defineProperty(listEl!, 'scrollHeight', { value: 2400, configurable: true });
    Object.defineProperty(listEl!, 'clientHeight', { value: 400, configurable: true });
    listEl!.scrollTop = 0;

    await new Promise((r) => setTimeout(r, 120));
    flushSync();
    await new Promise((r) => setTimeout(r, 30));

    expect(listEl!.scrollTop).toBe(2400);

    window.localStorage.removeItem(RECENT_ROOMS_STORAGE_KEY);
    unmount(instance);
    target.remove();
  });

  it('prioritizes characters placed as pieces above a divider in LogComposer speaker selector', () => {
    const makeChar = (id: string, name: string): CharacterView => ({
      manifestId: id,
      profileStateAddr: `${id}00000001`,
      statusStateAddr: `${id}00000002`,
      secretStateAddr: `${id}00000003`,
      ownerUserIds: ['1'.repeat(32)],
      name,
      canReadStatus: true,
      canWriteStatus: true,
      initiative: 10,
      statuses: [],
      parameters: [],
      emotions: [],
      memo: '',
      refUrl: '',
      chatPalette: [],
    });

    const chars = [
      makeChar('00000001', '待機キャラA'),
      makeChar('00000002', '盤面キャラB'),
      makeChar('00000003', '待機キャラC'),
      makeChar('00000004', '盤面キャラD'),
    ];

    const target = document.createElement('div');
    document.body.appendChild(target);
    const instance = mount(LogComposer, {
      target,
      props: {
        activeTabAddr: '0000000000000001',
        canWriteActiveTab: true,
        characters: chars,
        placedCharacterIds: ['00000002', '00000004'],
        selectedCharacterId: '00000002',
      },
    });
    flushSync();

    const speakerBtn = target.querySelector<HTMLButtonElement>(
      'button[aria-label="キャラクターを選択"]',
    );
    expect(speakerBtn).not.toBeNull();
    speakerBtn!.click();
    flushSync();

    const menu = target.querySelector<HTMLElement>('.composer-char-menu .np-menu');
    expect(menu).not.toBeNull();
    const children = [...menu!.children];
    // 2 placed items, then divider, then 2 remaining items
    const labels = [...menu!.querySelectorAll<HTMLElement>('[role="menuitemradio"]')].map((el) =>
      el.textContent?.trim(),
    );
    expect(labels).toEqual(['盤面キャラB', '盤面キャラD', '待機キャラA', '待機キャラC']);
    expect(children.some((el) => el.classList.contains('np-divider') || el.tagName === 'HR')).toBe(
      true,
    );
    const dividerIdx = children.findIndex(
      (el) => el.classList.contains('np-divider') || el.tagName === 'HR',
    );
    expect(dividerIdx).toBe(2);

    unmount(instance);
    target.remove();
  });

  it('renders NovelLayer and LogMessageItem through the same .message-body path preserving line breaks and rich text', () => {
    const msg: ChatMessage = {
      head: '000000000000000100000001',
      seq: 1,
      timestamp: 1700000001,
      entropy: 'a'.repeat(32),
      userId: '1'.repeat(32),
      speaker: '探索者',
      content: '1行目\n2行目',
      ast: [],
      renderedHtml: '1行目\n<span class="alht-boten">2行目</span>',
      attachments: [],
      deleted: false,
      edited: false,
    };

    const chatTarget = document.createElement('div');
    document.body.appendChild(chatTarget);
    const chatInstance = mount(LogMessageItem, {
      target: chatTarget,
      props: { msg },
    });

    const novelTarget = document.createElement('div');
    document.body.appendChild(novelTarget);
    const mockStore = {
      activeTabMessages: [msg],
      activeScene: undefined,
      characters: [],
    } as unknown as RoomStore;
    const novelInstance = mount(NovelLayer, {
      target: novelTarget,
      props: { store: mockStore },
    });
    flushSync();

    const chatBody = chatTarget.querySelector<HTMLElement>('.message-body');
    const novelBody = novelTarget.querySelector<HTMLElement>('.novel-body > .message-body');
    expect(chatBody).not.toBeNull();
    expect(novelBody).not.toBeNull();
    expect(novelBody!.innerHTML).toBe(chatBody!.innerHTML);
    expect(novelBody!.innerHTML).toContain('1行目\n<span class="alht-boten">2行目</span>');
    const logContentCss = readFileSync(
      resolve(process.cwd(), 'src/styles/log-content.css'),
      'utf8',
    );
    expect(logContentCss).toMatch(/\.message-body\s*\{[^}]*white-space:\s*pre-wrap;/s);

    unmount(chatInstance);
    unmount(novelInstance);
    chatTarget.remove();
    novelTarget.remove();
  });

  it('renders typing indicator in LogPanel and emits onTypingChange from LogComposer', async () => {
    const typingEvents: Array<{ addr: string; active: boolean; speaker: string }> = [];
    const target = document.createElement('div');
    document.body.appendChild(target);
    const instance = mount(LogPanel, {
      target,
      props: {
        open: true,
        sceneName: '導入',
        activeTabAddr: '0000000000000001',
        localTabs: [
          {
            name: 'シーン',
            addrHex: '0000000000000001',
            binding: 'argenterie.scene.log.シーン',
            isGlobal: false,
            manifestId: '00000000',
            channelPtr: 1,
            canRead: true,
            canWrite: true,
            isOwner: true,
          },
        ],
        typingUsers: [
          { key: 'u1', name: '椎菜 雨寧' },
          { key: 'u2', name: '探索者B' },
        ],
        onTypingChange: (addr, active, speaker) => {
          typingEvents.push({ addr, active, speaker });
        },
        onSendMessage: () => {},
      },
    });
    flushSync();

    const indicator = target.querySelector<HTMLElement>('.log-typing-indicator');
    expect(indicator?.textContent).toContain('椎菜 雨寧、探索者B が入力中…');

    const textarea = target.querySelector<HTMLTextAreaElement>('textarea.composer-textarea');
    expect(textarea).not.toBeNull();
    textarea!.value = '目星を振ります';
    textarea!.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();

    expect(typingEvents.some((e) => e.addr === '0000000000000001' && e.active)).toBe(true);

    const sendBtn = target.querySelector<HTMLButtonElement>('button[aria-label="送信"]');
    expect(sendBtn).not.toBeNull();
    sendBtn!.click();
    await Promise.resolve();
    flushSync();

    expect(typingEvents[typingEvents.length - 1]?.active).toBe(false);

    unmount(instance);
    target.remove();
  });

  it('hides all-characters tab from non-GM in RosterDialog and opens foreground/background popover from SceneIsland', async () => {
    const gmUid = '11111111111111111111111111111111';
    const plUid = '22222222222222222222222222222222';

    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith('/maitre-d/current')) {
        return new Response(
          `user_id = "${plUid}"\nusername = "pl"\ndispname = "PL"\nexpired_at = 2000000000\n`,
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
            '"""',
            '',
            '[[manifests]]',
            'manifest_id = "00000001"',
            'timestamp = 110',
            'body = """',
            '[meta]',
            'scheme = "argenterie.character"',
            '[meta.auth]',
            'default = 0b0100',
            `"${gmUid}" = 0b0111`,
            '[[state]]',
            'binding = "argenterie.character.profile"',
            'ptr = 1',
            '[state.auth]',
            'default = 0b0100',
            `"${gmUid}" = 0b0111`,
            '"""',
            '',
            '[[manifests]]',
            'manifest_id = "00000002"',
            'timestamp = 120',
            'body = """',
            '[meta]',
            'scheme = "argenterie.character"',
            '[meta.auth]',
            'default = 0b0100',
            `"${plUid}" = 0b0111`,
            '[[state]]',
            'binding = "argenterie.character.profile"',
            'ptr = 1',
            '[state.auth]',
            'default = 0b0100',
            `"${plUid}" = 0b0111`,
            '"""',
          ].join('\n'),
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/state/0000000000000001/read')) {
        return new Response('incrn = "1"\nseq = 1\n[entries]\nname = "\\"非GMテスト卓\\""\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/state/0000000000000002/read')) {
        return new Response('incrn = "1"\nseq = 1\n[entries]\nname = "\\"導入\\""\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/state/0000000100000001/read')) {
        return new Response('incrn = "1"\nseq = 1\n[entries]\nname = "\\"GMの秘密NPC\\""\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/state/0000000200000001/read')) {
        return new Response('incrn = "1"\nseq = 1\n[entries]\nname = "\\"PLの探索者\\""\n', {
          status: 200,
          headers: { 'Content-Type': 'application/toml' },
        });
      }
      if (url.includes('/members')) {
        return new Response(
          `[[members]]\nuser_id = "${gmUid}"\nusername = "gm"\ndispname = "GM"\n[[members]]\nuser_id = "${plUid}"\nusername = "pl"\ndispname = "PL"\n`,
          { status: 200, headers: { 'Content-Type': 'application/toml' } },
        );
      }
      if (url.includes('/catchup')) {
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
      props: { initialPath: '/banquette/NonGmTest', api },
    });
    flushSync();
    await new Promise((r) => setTimeout(r, 80));
    flushSync();

    // 1. Non-GM opens Character Roster: SegmentedButton is hidden and GM's NPC is never listed
    const rosterBtn = target.querySelector<HTMLButtonElement>(
      'button[aria-label="キャラクター一覧"]',
    );
    expect(rosterBtn).not.toBeNull();
    rosterBtn!.click();
    await new Promise((r) => setTimeout(r, 20));
    flushSync();

    const rosterDialog = [...target.querySelectorAll<HTMLDialogElement>('dialog')].find((d) =>
      d.textContent?.includes('キャラクター一覧'),
    );
    expect(rosterDialog).not.toBeNull();
    expect(rosterDialog!.querySelector('.roster-filter-segmented')).toBeNull();
    expect(rosterDialog!.textContent).not.toContain('すべてのキャラ');
    expect(rosterDialog!.textContent).toContain('PLの探索者');
    expect(rosterDialog!.textContent).not.toContain('GMの秘密NPC');

    // Close dialog before clicking SceneIsland button
    const closeBtn = [...rosterDialog!.querySelectorAll<HTMLButtonElement>('button')].find((b) =>
      b.textContent?.includes('閉じる'),
    );
    closeBtn?.click();
    flushSync();

    // 2. Clicking foreground/background image button in SceneIsland opens VisualPopover cleanly
    const bgiBtn = target.querySelector<HTMLButtonElement>('button[aria-label="前景・背景画像"]');
    expect(bgiBtn).not.toBeNull();
    expect(() => {
      bgiBtn!.click();
      flushSync();
    }).not.toThrow();
    await new Promise((r) => setTimeout(r, 20));
    flushSync();
    expect(target.textContent).toContain('前景画像');
    expect(target.textContent).toContain('背景画像');

    unmount(instance);
    target.remove();
  });
});
