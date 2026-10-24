/**
 * Unit & Integration tests for ccfolia character clipboard parser and import UI (Issue #300).
 *
 * References:
 * - ARCHITECTURE.md: `## alhalte-argenterie -> ### キャラクター同期と ccfolia 駒互換読み込み（Issue #300）`
 * - GitHub Issue #300: キャラクター管理タブの新規作成の横にccfolia駒互換読み込みを追加
 */
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { mount, unmount } from 'svelte';
import { parseCcfoliaClipboard, parseCcfoliaCharacter } from '../src/utils/ccfolia.js';
import CharacterManagementTab from '../src/components/Control/tabs/CharacterManagementTab.svelte';
import type { Character } from '../src/types/index.js';

describe('ccfolia clipboard JSON parser (src/utils/ccfolia.ts)', () => {
  it('parses full ccfolia character clipboard JSON correctly', () => {
    const rawJson = JSON.stringify({
      kind: 'character',
      data: {
        name: '夜霧の探偵',
        memo: '霧の街で探偵事務所を営む私立探偵。',
        initiative: 14,
        externalUrl: 'https://charaeno.com/7th/sample-detective',
        status: [
          { label: 'HP', value: 12, max: 12 },
          { label: 'MP', value: 10, max: 10 },
          { label: 'SAN', value: 65, max: 99 },
        ],
        params: [
          { label: 'STR', value: 11 },
          { label: 'CON', value: 12 },
          { label: 'POW', value: 13 },
          { label: 'DEX', value: '14' },
        ],
        iconUrl: 'https://example.com/icons/detective.webp',
        commands: 'CCB<=70 【目星】\nCCB<=60 【聞き耳】\nCCB<=80 【心理学】',
        hideStatus: false,
        color: '#4a90e2',
      },
    });

    const char = parseCcfoliaClipboard(rawJson);

    expect(char.name).toBe('夜霧の探偵');
    expect(char.description).toBe('霧の街で探偵事務所を営む私立探偵。');
    expect(char.initiative).toBe(14);
    expect(char.reference).toBe('https://charaeno.com/7th/sample-detective');
    expect(char.statuses).toEqual([
      { label: 'HP', current: 12, max: 12 },
      { label: 'MP', current: 10, max: 10 },
      { label: 'SAN', current: 65, max: 99 },
    ]);
    expect(char.parameters).toEqual([
      { label: 'STR', value: 11 },
      { label: 'CON', value: 12 },
      { label: 'POW', value: 13 },
      { label: 'DEX', value: 14 },
    ]);
    expect(char.iconUrl).toBe('https://example.com/icons/detective.webp');
    expect(char.chatPalette).toBe('CCB<=70 【目星】\nCCB<=60 【聞き耳】\nCCB<=80 【心理学】');
    expect(char.hideStatus).toBe(false);
    expect(char.color).toBe('#4a90e2');
    expect(char.id).toMatch(/^char-\d+-[a-z0-9]+$/);
    expect(char.isNarrative).toBe(false);
    expect(char.placedAsPiece).toBe(false);
  });

  it('handles minimal valid ccfolia character JSON with sensible defaults', () => {
    const rawJson = JSON.stringify({
      kind: 'character',
      data: {},
    });

    const char = parseCcfoliaClipboard(rawJson);

    expect(char.name).toBe('新規キャラクター');
    expect(char.description).toBe('');
    expect(char.reference).toBe('');
    expect(char.initiative).toBe(0);
    expect(char.statuses).toEqual([]);
    expect(char.parameters).toEqual([]);
    expect(char.chatPalette).toBe('');
    expect(char.hideStatus).toBe(false);
    expect(char.color).toBeUndefined();
    expect(char.iconUrl).toBeUndefined();
  });

  it('falls back to faces[0].iconUrl if iconUrl is missing or empty', () => {
    const rawJson = JSON.stringify({
      kind: 'character',
      data: {
        name: 'アイコンテスト',
        faces: [{ iconUrl: 'https://example.com/faces/0.png' }],
      },
    });

    const char = parseCcfoliaClipboard(rawJson);
    expect(char.iconUrl).toBe('https://example.com/faces/0.png');
  });

  it('handles string numbers and missing status max fallback', () => {
    const rawJson = JSON.stringify({
      kind: 'character',
      data: {
        name: '数値テスト',
        initiative: '18.5',
        status: [
          { label: 'HP', value: '25' }, // max is omitted, should default to value (25)
          { label: 'MP', value: 0, max: 10 },
        ],
        params: [
          { label: 'STR', value: '15' },
          { label: 'CON', value: 'invalid' },
        ],
      },
    });

    const char = parseCcfoliaClipboard(rawJson);
    expect(char.initiative).toBe(18.5);
    expect(char.statuses).toEqual([
      { label: 'HP', current: 25, max: 25 },
      { label: 'MP', current: 0, max: 10 },
    ]);
    expect(char.parameters).toEqual([
      { label: 'STR', value: 15 },
      { label: 'CON', value: 0 },
    ]);
  });

  it('throws descriptive error on empty or whitespace clipboard', () => {
    expect(() => parseCcfoliaClipboard('')).toThrow('クリップボードが空です');
    expect(() => parseCcfoliaClipboard('   \n  ')).toThrow('クリップボードが空です');
  });

  it('throws descriptive error on malformed JSON', () => {
    expect(() => parseCcfoliaClipboard('{ invalid json')).toThrow(
      'クリップボードのデータが正しいJSON形式ではありません',
    );
  });

  it('throws descriptive error if kind is not "character"', () => {
    const paletteJson = JSON.stringify({ kind: 'palette', data: {} });
    expect(() => parseCcfoliaClipboard(paletteJson)).toThrow(
      'ccfolia 駒データではありません (kind が "character" ではありません)',
    );

    const emptyObjJson = JSON.stringify({ other: true });
    expect(() => parseCcfoliaClipboard(emptyObjJson)).toThrow(
      'ccfolia 駒データではありません (kind が "character" ではありません)',
    );
  });

  it('throws descriptive error if data is missing or not an object', () => {
    const noDataJson = JSON.stringify({ kind: 'character' });
    expect(() => parseCcfoliaClipboard(noDataJson)).toThrow(
      'ccfolia 駒データが不正です (data が存在しません)',
    );

    const arrayDataJson = JSON.stringify({ kind: 'character', data: [] });
    expect(() => parseCcfoliaClipboard(arrayDataJson)).toThrow(
      'ccfolia 駒データが不正です (data が存在しません)',
    );
  });
});

describe('ccfolia import in CharacterManagementTab (Issue #300)', () => {
  let target: HTMLDivElement;

  beforeEach(() => {
    target = document.createElement('div');
    document.body.appendChild(target);
  });

  it('renders "ccfolia 駒互換読み込み" button next to "新規作成" button in tab header', () => {
    const instance = mount(CharacterManagementTab, {
      target,
      props: {
        characters: [],
        role: 'participant',
      },
    });

    const createBtn = target.querySelector<HTMLButtonElement>('[data-testid="create-character-btn"]');
    expect(createBtn).toBeTruthy();

    const importBtn = target.querySelector<HTMLButtonElement>('[data-testid="import-ccfolia-btn"]');
    expect(importBtn).toBeTruthy();
    expect(importBtn?.getAttribute('aria-label')).toBe('ccfolia 駒互換読み込み');
    expect(importBtn?.disabled).toBe(false);

    unmount(instance);
    target.remove();
  });

  it('disables "ccfolia 駒互換読み込み" button for viewers who cannot manage characters', () => {
    const instance = mount(CharacterManagementTab, {
      target,
      props: {
        characters: [],
        role: 'viewer',
      },
    });

    const importBtn = target.querySelector<HTMLButtonElement>('[data-testid="import-ccfolia-btn"]');
    expect(importBtn).toBeTruthy();
    expect(importBtn?.disabled).toBe(true);

    unmount(instance);
    target.remove();
  });

  it('imports character via clipboard and triggers onRequestCreateCharacter', async () => {
    const sampleCharJson = JSON.stringify({
      kind: 'character',
      data: {
        name: 'クリップボード探偵',
        memo: 'クリップボードから読み込まれたキャラクター',
        initiative: 12,
        status: [{ label: 'HP', value: 15, max: 15 }],
        params: [{ label: 'STR', value: 14 }],
        commands: '1D100<=70 【近接格闘】',
      },
    });

    // Mock navigator.clipboard.readText
    const readTextMock = vi.fn().mockResolvedValue(sampleCharJson);
    Object.assign(navigator, {
      clipboard: {
        readText: readTextMock,
      },
    });

    let createdDraft: Character | null = null;

    const instance = mount(CharacterManagementTab, {
      target,
      props: {
        characters: [],
        role: 'participant',
        onRequestCreateCharacter: (draft) => {
          createdDraft = draft;
        },
      },
    });

    const importBtn = target.querySelector<HTMLButtonElement>('[data-testid="import-ccfolia-btn"]');
    expect(importBtn).toBeTruthy();

    importBtn?.click();
    await new Promise((r) => setTimeout(r, 50));

    expect(readTextMock).toHaveBeenCalledTimes(1);
    expect(createdDraft).not.toBeNull();
    expect(createdDraft?.name).toBe('クリップボード探偵');
    expect(createdDraft?.description).toBe('クリップボードから読み込まれたキャラクター');
    expect(createdDraft?.initiative).toBe(12);
    expect(createdDraft?.statuses).toEqual([{ label: 'HP', current: 15, max: 15 }]);
    expect(createdDraft?.parameters).toEqual([{ label: 'STR', value: 14 }]);
    expect(createdDraft?.chatPalette).toBe('1D100<=70 【近接格闘】');

    unmount(instance);
    target.remove();
  });

  it('displays error message when clipboard contains invalid data or non-character JSON', async () => {
    const invalidJson = JSON.stringify({
      kind: 'room',
      data: {},
    });

    const readTextMock = vi.fn().mockResolvedValue(invalidJson);
    Object.assign(navigator, {
      clipboard: {
        readText: readTextMock,
      },
    });

    const instance = mount(CharacterManagementTab, {
      target,
      props: {
        characters: [],
        role: 'participant',
      },
    });

    const importBtn = target.querySelector<HTMLButtonElement>('[data-testid="import-ccfolia-btn"]');
    importBtn?.click();
    await new Promise((r) => setTimeout(r, 50));

    const errorEl = target.querySelector<HTMLElement>('[data-testid="character-action-error"]');
    expect(errorEl).toBeTruthy();
    expect(errorEl?.textContent).toContain('kind が "character" ではありません');

    unmount(instance);
    target.remove();
  });

  it('supports window paste event with ccfolia character data', async () => {
    const sampleCharJson = JSON.stringify({
      kind: 'character',
      data: {
        name: 'ペースト戦士',
        initiative: 10,
      },
    });

    let createdDraft: Character | null = null;

    const instance = mount(CharacterManagementTab, {
      target,
      props: {
        characters: [],
        role: 'participant',
        onRequestCreateCharacter: (draft) => {
          createdDraft = draft;
        },
      },
    });

    const pasteEvent = new Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(pasteEvent, 'clipboardData', {
      value: {
        getData: (format: string) => (format === 'text' ? sampleCharJson : ''),
      },
    });

    window.dispatchEvent(pasteEvent);
    await new Promise((r) => setTimeout(r, 50));

    expect(createdDraft).not.toBeNull();
    expect(createdDraft?.name).toBe('ペースト戦士');

    unmount(instance);
    target.remove();
  });
});
