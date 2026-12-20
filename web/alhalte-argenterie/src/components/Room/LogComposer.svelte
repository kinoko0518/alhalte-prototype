<script lang="ts">
  import { tick } from 'svelte';
  import { Button, Divider, IconButton, InputChip, List, ListItem, MenuItem, TextField } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';
  import EntityAvatar from '../ui/EntityAvatar.svelte';
  import {
    resolveAssetUrl,
    resolveCharacterIconUrl,
    resolveUserDisplayName,
  } from '../../lib/resolvers';
  import { parseAttachment } from './LogMessageItem.svelte';
  import type { CharacterView, ChatMessage, MessageAttachment, UserProfile } from '../../lib/types';
  import type { LogPanelSendPayload } from './LogPanel.svelte';

  interface Props {
    activeTabAddr?: string;
    canWriteActiveTab?: boolean;
    canUseAssets?: boolean;
    canSplitScene?: boolean;
    characters?: CharacterView[];
    placedCharacterIds?: string[];
    selectedCharacterId?: string | null;
    currentUserProfile?: UserProfile;
    downloadUrl?: (tin: string) => string;
    isPortrait?: boolean;
    replyToHead?: string | undefined;
    replyTargetMessage?: ChatMessage;
    pendingAttachments?: MessageAttachment[];
    attachmentNames?: Record<string, string>;
    onSendMessage?: (payload: LogPanelSendPayload) => void | Promise<void>;
    onAttachFile?: () =>
      | void
      | MessageAttachment
      | MessageAttachment[]
      | Promise<void | MessageAttachment | MessageAttachment[]>;
    onOpenSceneSplit?: () => void;
  }

  let {
    activeTabAddr = '',
    canWriteActiveTab = true,
    canUseAssets = true,
    canSplitScene = true,
    characters = [],
    placedCharacterIds = [],
    selectedCharacterId = $bindable<string | null>(null),
    currentUserProfile,
    downloadUrl = (tin: string) => `/cellar/${encodeURIComponent(tin)}/download`,
    isPortrait = false,
    replyToHead = $bindable<string | undefined>(undefined),
    replyTargetMessage,
    pendingAttachments = $bindable<MessageAttachment[]>([]),
    attachmentNames = {},
    onSendMessage,
    onAttachFile,
    onOpenSceneSplit,
  }: Props = $props();

  let composerText = $state('');
  let composerCursor = $state(0);
  let composerFocused = $state(false);
  let paletteDismissedText = $state<string | null>(null);
  let paletteActiveIdx = $state(0);
  let composerWrapperEl = $state<HTMLDivElement | undefined>(undefined);
  let composerFrameEl = $state<HTMLDivElement | undefined>(undefined);
  let composerInputAreaEl = $state<HTMLDivElement | undefined>(undefined);
  let composerPlusAreaEl = $state<HTMLDivElement | undefined>(undefined);
  let composerInputEl = $state<HTMLTextAreaElement | undefined>(undefined);
  let sendingMessage = $state(false);
  let blurCloseTimer: ReturnType<typeof setTimeout> | null = null;
  let suggestionPointerActive = false;
  let suggestionTouchStart: { x: number; y: number; moved: boolean } | null = null;
  let lastTouchApplyAt = 0;

  // Speaker override persists until a character is re-selected
  let speakerOverride = $state('');
  let editingSpeakerName = $state(false);
  let speakerDraft = $state('');
  let speakerInputEl = $state<HTMLInputElement | HTMLTextAreaElement | undefined>(undefined);

  const SPEAKER_MENU_MAX_VISIBLE_ROWS = 12;
  const SPEAKER_MENU_ROW_HEIGHT_PX = 48;

  let charPillEl = $state<HTMLDivElement | undefined>(undefined);
  let charMenuOpen = $state(false);

  let plusBtnEl = $state<HTMLElement | undefined>(undefined);
  let plusMenuOpen = $state(false);

  const selectedCharacter = $derived(
    selectedCharacterId
      ? characters.find((c) => c.manifestId === selectedCharacterId)
      : undefined,
  );

  const placedCharacterIdSet = $derived(new Set(placedCharacterIds));
  const prioritizedCharacters = $derived(
    characters.filter((c) => placedCharacterIdSet.has(c.manifestId)),
  );
  const otherCharacters = $derived(
    characters.filter((c) => !placedCharacterIdSet.has(c.manifestId)),
  );

  const baseSpeakerName = $derived(
    selectedCharacter?.name ?? resolveUserDisplayName(currentUserProfile, 'PL'),
  );

  const effectiveSpeakerName = $derived(speakerOverride || baseSpeakerName);

  const selectedSpeakerAvatarUrl = $derived.by(() => {
    if (selectedCharacter) {
      return resolveCharacterIconUrl(selectedCharacter, undefined, downloadUrl);
    }
    return currentUserProfile?.icon
      ? resolveAssetUrl(currentUserProfile.icon, undefined, downloadUrl)
      : '';
  });

  const isComposerExpanded = $derived(
    composerFocused ||
      composerText.length > 0 ||
      Boolean(replyToHead) ||
      pendingAttachments.length > 0 ||
      editingSpeakerName ||
      charMenuOpen ||
      plusMenuOpen,
  );

  const hasPlusActions = $derived(canUseAssets || canSplitScene);

  const canSend = $derived(
    !sendingMessage &&
      canWriteActiveTab &&
      (composerText.trim().length > 0 || pendingAttachments.length > 0),
  );

  /** Focuses the composer textarea (e.g. after triggering a reply action). */
  export function focusInput(): void {
    composerInputEl?.focus();
  }

  // M3 Expressive FLIP animation between compact (1-row pill) and expanded (2-row) composer
  let prevComposerExpanded: boolean | null = null;
  let composerFlipSnapshot: {
    frameRect: DOMRect;
    rects: Array<[HTMLElement, DOMRect]>;
  } | null = null;
  let activeComposerAnims: Animation[] = [];

  function syncTextareaHeight(expanded: boolean): void {
    const el = composerInputEl;
    if (!el) return;
    if (!expanded) {
      el.style.height = '';
      return;
    }
    el.style.height = 'auto';
    if (el.scrollHeight > 0) {
      el.style.height = `${Math.min(el.scrollHeight, 144)}px`;
    } else {
      el.style.height = '';
    }
  }

  $effect.pre(() => {
    const expanded = isComposerExpanded;
    if (prevComposerExpanded !== null && prevComposerExpanded !== expanded && composerFrameEl) {
      const targets = [composerInputAreaEl, composerPlusAreaEl, charPillEl].filter(
        (el): el is HTMLDivElement => Boolean(el),
      );
      composerFlipSnapshot = {
        frameRect: composerFrameEl.getBoundingClientRect(),
        rects: targets.map((el) => [el, el.getBoundingClientRect()]),
      };
    }
    prevComposerExpanded = expanded;
  });

  $effect(() => {
    const _text = composerText;
    const expanded = isComposerExpanded;
    // Sync textarea height BEFORE measuring final FLIP target geometry so
    // collapsing never measures a stale expanded inline height.
    syncTextareaHeight(expanded);

    const snap = composerFlipSnapshot;
    composerFlipSnapshot = null;
    if (!snap || !composerFrameEl || typeof window === 'undefined') return;
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return;
    if (typeof composerFrameEl.animate !== 'function') return;

    for (const anim of activeComposerAnims) {
      anim.cancel();
    }
    activeComposerAnims = [];

    // Expand uses M3E default-spatial spring; collapse uses M3E slow-effects
    // deceleration so the frame never overshoots below its 1-row compact height.
    const timing: KeyframeAnimationOptions = expanded
      ? { duration: 420, easing: 'cubic-bezier(0.38, 1.21, 0.22, 1)' }
      : { duration: 300, easing: 'cubic-bezier(0.34, 0.88, 0.34, 1)' };

    const nextFrameRect = composerFrameEl.getBoundingClientRect();
    if (Math.abs(snap.frameRect.height - nextFrameRect.height) > 0.5) {
      activeComposerAnims.push(
        composerFrameEl.animate(
          [
            { height: `${snap.frameRect.height}px`, overflow: 'hidden' },
            { height: `${nextFrameRect.height}px`, overflow: 'hidden' },
          ],
          timing,
        ),
      );
    }

    for (const [el, prevRect] of snap.rects) {
      if (typeof el.animate !== 'function') continue;
      const nextRect = el.getBoundingClientRect();
      // Compute deltas relative to composerFrameEl's top-left so the bottom-anchored
      // frame height transition does not double-count vertical displacement.
      const dx = prevRect.left - snap.frameRect.left - (nextRect.left - nextFrameRect.left);
      const dy = prevRect.top - snap.frameRect.top - (nextRect.top - nextFrameRect.top);
      if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) {
        activeComposerAnims.push(
          el.animate(
            [
              { transform: `translate(${dx}px, ${dy}px)` },
              { transform: 'translate(0, 0)' },
            ],
            timing,
          ),
        );
      }
    }
  });

  function clearBlurCloseTimer(): void {
    if (blurCloseTimer !== null) {
      clearTimeout(blurCloseTimer);
      blurCloseTimer = null;
    }
  }

  $effect(() => () => clearBlurCloseTimer());

  function handleComposerFocusIn(): void {
    clearBlurCloseTimer();
    composerFocused = true;
  }

  function handleComposerFocusOut(event: FocusEvent): void {
    const next = event.relatedTarget as Node | null;
    if (next && composerWrapperEl?.contains(next)) {
      return;
    }
    if (suggestionPointerActive) {
      return;
    }
    // Defer unfocus briefly so iOS Safari (which fires focusout with relatedTarget=null
    // before click/touchend when tapping a suggestion item) does not unmount the popup first.
    clearBlurCloseTimer();
    blurCloseTimer = setTimeout(() => {
      blurCloseTimer = null;
      if (suggestionPointerActive) return;
      const active = typeof document !== 'undefined' ? document.activeElement : null;
      if (active && composerWrapperEl?.contains(active)) return;
      composerFocused = false;
    }, 180);
  }

  function handleSuggestionTouchStart(event: TouchEvent): void {
    clearBlurCloseTimer();
    suggestionPointerActive = true;
    const touch = event.touches[0];
    suggestionTouchStart = touch
      ? { x: touch.clientX, y: touch.clientY, moved: false }
      : { x: 0, y: 0, moved: false };
  }

  function handleSuggestionTouchMove(event: TouchEvent): void {
    if (!suggestionTouchStart || suggestionTouchStart.moved) return;
    const touch = event.touches[0];
    if (!touch) return;
    if (Math.hypot(touch.clientX - suggestionTouchStart.x, touch.clientY - suggestionTouchStart.y) > 8) {
      suggestionTouchStart.moved = true;
    }
  }

  function handleSuggestionTouchEnd(event: TouchEvent, apply: () => void): void {
    const wasTap = suggestionTouchStart !== null && !suggestionTouchStart.moved;
    suggestionTouchStart = null;
    suggestionPointerActive = false;
    if (wasTap) {
      // Apply synchronously inside touchend so iOS Safari treats textarea.focus() as a
      // direct user gesture and does not drop the tap due to pre-click blur.
      event.preventDefault();
      lastTouchApplyAt = Date.now();
      apply();
    }
  }

  function handleSuggestionTouchCancel(): void {
    suggestionTouchStart = null;
    suggestionPointerActive = false;
  }

  function handleSuggestionClick(apply: () => void): void {
    if (Date.now() - lastTouchApplyAt < 500) return;
    apply();
  }

  function selectCharacter(charId: string | null): void {
    selectedCharacterId = charId;
    // Temporary speaker override persists until a character is re-selected
    speakerOverride = '';
    editingSpeakerName = false;
    charMenuOpen = false;
  }

  function startEditingSpeakerName(): void {
    speakerDraft = effectiveSpeakerName;
    editingSpeakerName = true;
    void tick().then(() => {
      speakerInputEl?.focus();
    });
  }

  function commitSpeakerName(): void {
    const trimmed = speakerDraft.trim();
    if (trimmed === '' || trimmed === baseSpeakerName) {
      speakerOverride = '';
    } else {
      speakerOverride = trimmed;
    }
    editingSpeakerName = false;
  }

  function handleSpeakerKeydown(event: KeyboardEvent): void {
    if (event.key === 'Enter' && !event.isComposing) {
      event.preventDefault();
      commitSpeakerName();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      editingSpeakerName = false;
    }
  }

  // @ファイル名 support: derive parsed attachment items & autocomplete suggestions
  const parsedPendingAttachments = $derived(
    pendingAttachments.map((raw) => parseAttachment(raw, attachmentNames, downloadUrl)),
  );

  const mentionMatch = $derived.by(() => {
    if (parsedPendingAttachments.length === 0) return null;
    const match = /(?:^|\s)@([^\s]*)$/.exec(composerText);
    if (!match) return null;
    const query = match[1].toLowerCase();
    const candidates = parsedPendingAttachments.filter((att) =>
      att.name.toLowerCase().includes(query),
    );
    return candidates.length > 0 ? { query, candidates } : null;
  });

  function syncComposerCursor(): void {
    const el = composerInputEl;
    if (!el) return;
    composerCursor = el.selectionStart ?? composerText.length;
  }

  // Chat-palette autocomplete: active when cursor is on the first line
  const paletteLines = $derived.by<string[]>(() => {
    const raw = selectedCharacter?.chatPalette;
    const lines = Array.isArray(raw)
      ? raw
      : typeof raw === 'string'
        ? raw.split(/\r?\n/)
        : [];
    const seen = new Set<string>();
    const out: string[] = [];
    for (const line of lines) {
      const trimmed = String(line).trim();
      if (trimmed && !seen.has(trimmed)) {
        seen.add(trimmed);
        out.push(trimmed);
      }
    }
    return out;
  });

  const isCursorOnFirstLine = $derived(!composerText.slice(0, composerCursor).includes('\n'));
  const firstLineQuery = $derived.by(() => {
    const nl = composerText.indexOf('\n');
    return (nl >= 0 ? composerText.slice(0, nl) : composerText).trim();
  });

  const paletteMatch = $derived.by(() => {
    if (mentionMatch || !composerFocused || !isCursorOnFirstLine) return null;
    if (paletteLines.length === 0 || !firstLineQuery) return null;
    if (paletteDismissedText === firstLineQuery) return null;
    const q = firstLineQuery.toLowerCase();
    const candidates = paletteLines
      .filter((line) => line.toLowerCase().includes(q))
      .slice(0, 12);
    if (candidates.length === 0) return null;
    if (candidates.length === 1 && candidates[0] === firstLineQuery) return null;
    return { query: firstLineQuery, candidates };
  });

  $effect(() => {
    const len = paletteMatch?.candidates.length ?? 0;
    if (paletteActiveIdx >= len) {
      paletteActiveIdx = 0;
    }
  });

  function handleComposerInput(): void {
    paletteDismissedText = null;
    syncComposerCursor();
  }

  function applyPaletteLine(line: string): void {
    clearBlurCloseTimer();
    suggestionPointerActive = false;
    const nl = composerText.indexOf('\n');
    const rest = nl >= 0 ? composerText.slice(nl) : '';
    const nextText = `${line}${rest}`;
    composerText = nextText;
    composerCursor = line.length;
    paletteDismissedText = line.trim();
    composerFocused = true;
    if (composerInputEl) {
      composerInputEl.value = nextText;
      composerInputEl.focus();
    }
    void tick().then(() => {
      if (composerInputEl) {
        composerInputEl.focus();
        composerInputEl.setSelectionRange(line.length, line.length);
      }
    });
  }

  function insertMentionFilename(filename: string): void {
    clearBlurCloseTimer();
    suggestionPointerActive = false;
    const nextText = composerText.replace(
      /(^|\s)@[^\s]*$/,
      (_full, prefix: string) => `${prefix}@${filename} `,
    );
    composerText = nextText;
    composerCursor = nextText.length;
    composerFocused = true;
    if (composerInputEl) {
      composerInputEl.value = nextText;
      composerInputEl.focus();
    }
    void tick().then(() => {
      composerInputEl?.focus();
    });
  }

  function removePendingAttachment(key: string): void {
    pendingAttachments = pendingAttachments.filter((a) => `${a.tin}:${a.name}` !== key);
  }

  async function handleAttachFile(): Promise<void> {
    plusMenuOpen = false;
    const res = await onAttachFile?.();
    if (Array.isArray(res) && res.length > 0) {
      pendingAttachments = [...pendingAttachments, ...res];
    } else if (res && !Array.isArray(res) && res.tin) {
      pendingAttachments = [...pendingAttachments, res];
    }
  }

  function handleSceneSplit(): void {
    plusMenuOpen = false;
    onOpenSceneSplit?.();
  }

  async function handleSend(): Promise<void> {
    if (!canSend) return;
    const text = composerText;
    const attachments = [...pendingAttachments];
    const replyTo = replyToHead;
    const override = speakerOverride || undefined;

    sendingMessage = true;
    try {
      await onSendMessage?.({
        channelAddrHex: activeTabAddr,
        content: text,
        characterId: selectedCharacterId ?? undefined,
        speaker: override,
        replyTo,
        attachments,
      });
      composerText = '';
      composerCursor = 0;
      paletteDismissedText = null;
      replyToHead = undefined;
      pendingAttachments = [];
      if (typeof document !== 'undefined' && document.activeElement !== composerInputEl) {
        composerFocused = false;
      }
    } finally {
      sendingMessage = false;
    }
  }

  function handleComposerKeydown(event: KeyboardEvent): void {
    if (paletteMatch && paletteMatch.candidates.length > 0 && !event.isComposing) {
      if (event.key === 'ArrowDown') {
        event.preventDefault();
        paletteActiveIdx = (paletteActiveIdx + 1) % paletteMatch.candidates.length;
        return;
      }
      if (event.key === 'ArrowUp') {
        event.preventDefault();
        paletteActiveIdx =
          (paletteActiveIdx - 1 + paletteMatch.candidates.length) %
          paletteMatch.candidates.length;
        return;
      }
      if (event.key === 'Tab') {
        event.preventDefault();
        applyPaletteLine(paletteMatch.candidates[paletteActiveIdx] ?? paletteMatch.candidates[0]);
        return;
      }
      if (event.key === 'Escape') {
        event.preventDefault();
        paletteDismissedText = firstLineQuery;
        return;
      }
    }
    if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      void handleSend();
    }
  }
</script>

<div
  class="composer-wrapper"
  bind:this={composerWrapperEl}
  onfocusin={handleComposerFocusIn}
  onfocusout={handleComposerFocusOut}
>
  {#if mentionMatch}
    <div class="mention-suggestions" role="listbox" aria-label="添付ファイル候補">
      <List>
        {#each mentionMatch.candidates as candidate (candidate.raw)}
          <ListItem
            type="button"
            onmousedown={(e) => e.preventDefault()}
            ontouchstart={handleSuggestionTouchStart}
            ontouchmove={handleSuggestionTouchMove}
            ontouchend={(e) =>
              handleSuggestionTouchEnd(e, () => insertMentionFilename(candidate.name))}
            ontouchcancel={handleSuggestionTouchCancel}
            onclick={() => handleSuggestionClick(() => insertMentionFilename(candidate.name))}
          >
            {#snippet start()}<Icon>attach_file</Icon>{/snippet}
            @{candidate.name}
          </ListItem>
        {/each}
      </List>
    </div>
  {:else if paletteMatch}
    <div class="mention-suggestions" role="listbox" aria-label="チャットパレット候補">
      <List>
        {#each paletteMatch.candidates as line, idx (line)}
          <ListItem
            type="button"
            selected={idx === paletteActiveIdx}
            onmousedown={(e) => e.preventDefault()}
            ontouchstart={handleSuggestionTouchStart}
            ontouchmove={handleSuggestionTouchMove}
            ontouchend={(e) => handleSuggestionTouchEnd(e, () => applyPaletteLine(line))}
            ontouchcancel={handleSuggestionTouchCancel}
            onclick={() => handleSuggestionClick(() => applyPaletteLine(line))}
          >
            {#snippet start()}<Icon>casino</Icon>{/snippet}
            {line}
          </ListItem>
        {/each}
      </List>
    </div>
  {/if}

  {#if replyToHead}
    <div class="composer-reply-bar">
      <span class="composer-reply-label">
        <Icon>reply</Icon>
        {#if replyTargetMessage && !replyTargetMessage.deleted}
          {replyTargetMessage.speaker} へ返信: {replyTargetMessage.content.slice(0, 36)}
        {:else}
          返信 ({replyToHead.slice(0, 8)}…)
        {/if}
      </span>
      <IconButton
        size="xs"
        variant="text"
        aria-label="返信を解除"
        onclick={() => (replyToHead = undefined)}
      >
        <Icon>close</Icon>
      </IconButton>
    </div>
  {/if}

  {#if parsedPendingAttachments.length > 0}
    <div class="composer-pending-chips">
      {#each parsedPendingAttachments as att (att.key)}
        <InputChip
          label={`@${att.name}`}
          removeAriaLabel={`${att.name} を削除`}
          onremove={() => removePendingAttachment(att.key)}
        >
          {#snippet icon()}<Icon>attach_file</Icon>{/snippet}
        </InputChip>
      {/each}
    </div>
  {/if}

  <div
    class={['composer-frame', isComposerExpanded && 'composer-frame-expanded']}
    bind:this={composerFrameEl}
  >
    <div class={['composer-grid', isComposerExpanded && 'composer-expanded']}>
      <!-- Text input (kept mounted across compact <-> expanded to preserve focus & IME) -->
      <div class="composer-input-area" bind:this={composerInputAreaEl}>
        <textarea
          bind:this={composerInputEl}
          bind:value={composerText}
          rows={1}
          disabled={!canWriteActiveTab}
          placeholder={canWriteActiveTab
            ? `${effectiveSpeakerName}として発言……`
            : 'このタブへの書き込み権限がありません'}
          aria-label={canWriteActiveTab
            ? `${effectiveSpeakerName}として発言`
            : 'このタブへの書き込み権限がありません'}
          onfocus={() => {
            clearBlurCloseTimer();
            composerFocused = true;
            syncComposerCursor();
          }}
          oninput={handleComposerInput}
          oncompositionend={handleComposerInput}
          onclick={syncComposerCursor}
          onkeyup={syncComposerCursor}
          onselect={syncComposerCursor}
          onkeydown={handleComposerKeydown}
          class="composer-textarea"
        ></textarea>
      </div>

      <!-- Plus action button -->
      {#if hasPlusActions}
        <div class="composer-plus-area" bind:this={composerPlusAreaEl}>
          <IconButton
            bind:element={plusBtnEl}
            width="default"
            size="s"
            variant="text"
            disabled={!canWriteActiveTab}
            aria-label="アクションメニュー"
            aria-expanded={plusMenuOpen}
            onclick={() => (plusMenuOpen = !plusMenuOpen)}
          >
            <Icon>add</Icon>
          </IconButton>
        </div>
      {/if}

      <!-- Character icon / expandable speaker pill -->
      <div
        class={['composer-char-area', isComposerExpanded && 'char-pill-expanded']}
        bind:this={charPillEl}
      >
        <IconButton
          size="xs"
          variant="text"
          aria-label="キャラクターを選択"
          aria-expanded={charMenuOpen}
          onclick={() => (charMenuOpen = !charMenuOpen)}
          class="char-pill-avatar-btn"
        >
          <span class="char-pill-avatar-slot">
            <EntityAvatar
              src={selectedSpeakerAvatarUrl}
              alt={selectedCharacter?.name ?? effectiveSpeakerName}
            />
          </span>
        </IconButton>

        {#if isComposerExpanded}
          <div class="char-pill-name-wrap">
            {#if editingSpeakerName}
              <div class="char-pill-name-edit">
                <TextField
                  variant="outlined"
                  bind:value={speakerDraft}
                  bind:inputElement={speakerInputEl}
                  aria-label="一時発言者名"
                  placeholder={baseSpeakerName}
                  onblur={commitSpeakerName}
                  onkeydown={handleSpeakerKeydown}
                />
              </div>
            {:else}
              <Button
                variant="text"
                size="xs"
                onclick={startEditingSpeakerName}
                class="char-pill-name-btn"
              >
                {effectiveSpeakerName}
              </Button>
            {/if}
          </div>
        {/if}
      </div>

      <!-- Send button (rendered only when input or pending media is non-empty) -->
      {#if canSend}
        <div class="composer-send-area">
          <IconButton
            variant="filled"
            shape="round"
            size="s"
            aria-label="送信"
            onclick={handleSend}
          >
            <Icon>send</Icon>
          </IconButton>
        </div>
      {/if}
    </div>
  </div>
</div>

<!-- Composer + Action Menu -->
{#if hasPlusActions}
  <AdaptiveMenu
    bind:open={plusMenuOpen}
    anchor={plusBtnEl ?? null}
    portrait={isPortrait}
    headline="アクション"
    ariaLabel="アクションメニュー"
    placement="top-start"
  >
    {#if canUseAssets}
      <MenuItem onclick={handleAttachFile}>
        {#snippet start()}<Icon>attach_file</Icon>{/snippet}
        ファイル添付
      </MenuItem>
    {/if}
    {#if canSplitScene}
      <MenuItem onclick={handleSceneSplit}>
        {#snippet start()}<Icon>call_split</Icon>{/snippet}
        シーンを切る
      </MenuItem>
    {/if}
  </AdaptiveMenu>
{/if}

{#snippet speakerMenuItem(ch: CharacterView)}
  {@const chAvatarUrl = resolveCharacterIconUrl(ch, undefined, downloadUrl)}
  <MenuItem
    role="menuitemradio"
    selected={selectedCharacterId === ch.manifestId}
    onclick={() => selectCharacter(ch.manifestId)}
  >
    {#snippet avatar()}
      <span class="char-menu-avatar-slot">
        <EntityAvatar src={chAvatarUrl} alt="" />
      </span>
    {/snippet}
    {ch.name}
  </MenuItem>
{/snippet}

<!-- Composer Character Selector Menu (explicitly owned characters ONLY; baseSpeakerName falls back to account name) -->
<AdaptiveMenu
  bind:open={charMenuOpen}
  anchor={charPillEl ?? null}
  portrait={isPortrait}
  headline="キャラクターを選択"
  ariaLabel="キャラクターを選択"
  placement="top-start"
  class="composer-char-menu"
  sheetClass="composer-char-sheet"
  options={{
    offset: 6,
    estimatedWidth: 220,
    estimatedHeight:
      Math.min(SPEAKER_MENU_MAX_VISIBLE_ROWS, Math.max(1, characters.length)) *
        SPEAKER_MENU_ROW_HEIGHT_PX +
      16,
  }}
>
  {#if characters.length === 0}
    <MenuItem disabled>所有しているキャラクターがいません</MenuItem>
  {:else}
    {#each prioritizedCharacters as ch (ch.manifestId)}
      {@render speakerMenuItem(ch)}
    {/each}
    {#if prioritizedCharacters.length > 0 && otherCharacters.length > 0}
      <Divider />
    {/if}
    {#each otherCharacters as ch (ch.manifestId)}
      {@render speakerMenuItem(ch)}
    {/each}
  {/if}
</AdaptiveMenu>

<style>
  .composer-wrapper {
    position: relative;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
    padding: 0.5rem 0.625rem 0.625rem;
    background-color: var(--np-color-surface-container-low);
    border-top: 1px solid var(--np-color-outline-variant);
  }

  .mention-suggestions {
    position: absolute;
    inset-inline: 0.625rem;
    bottom: 100%;
    margin-bottom: 0.25rem;
    max-height: 11rem;
    overflow-y: auto;
    border-radius: var(--np-shape-corner-medium);
    background-color: var(--np-color-surface-container-high);
    box-shadow: var(--np-elevation-2);
    z-index: 4;
  }

  .composer-reply-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    padding: 0.25rem 0.5rem;
    border-radius: var(--np-shape-corner-small);
    background-color: var(--np-color-surface-container);
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .composer-reply-label {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .composer-pending-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.375rem;
  }

  .composer-frame {
    box-sizing: border-box;
    background-color: var(--np-color-surface-container-highest);
    border-radius: 1.5rem;
    padding: 0.25rem 0.375rem;
    border: 1px solid var(--np-color-outline-variant);
    transition:
      border-color var(--np-motion-expressive-fast-effects),
      border-radius var(--np-motion-expressive-fast-spatial),
      background-color var(--np-motion-expressive-fast-effects);
  }

  .composer-frame.composer-frame-expanded {
    border-radius: 1.25rem;
  }

  .composer-frame:focus-within {
    border-color: var(--np-color-primary);
  }

  .composer-grid {
    display: grid;
    grid-template-columns: auto auto 1fr;
    grid-template-areas: 'plus char input';
    align-items: center;
    gap: 0.25rem;
  }

  .composer-grid.composer-expanded {
    grid-template-columns: auto minmax(0, 1fr) auto;
    grid-template-rows: auto auto;
    grid-template-areas:
      'input input input'
      'plus char send';
    row-gap: 0.375rem;
    column-gap: 0.25rem;
  }

  .composer-plus-area {
    grid-area: plus;
    display: flex;
    align-items: center;
  }

  .composer-char-area {
    grid-area: char;
    display: flex;
    align-items: center;
    min-width: 0;
    border-radius: var(--np-shape-corner-full);
    transition:
      background-color var(--np-motion-expressive-fast-effects),
      padding var(--np-motion-expressive-fast-spatial),
      gap var(--np-motion-expressive-fast-spatial);
  }

  .composer-char-area.char-pill-expanded {
    justify-self: start;
    max-width: 100%;
    padding: 0.125rem 0.5rem 0.125rem 0.125rem;
    gap: 0.25rem;
    border-radius: var(--np-shape-corner-full);
    background-color: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
  }

  .char-pill-name-wrap {
    display: flex;
    align-items: center;
    min-width: 0;
    transform-origin: left center;
    animation:
      composer-pill-fade var(--np-motion-expressive-fast-effects) both,
      composer-pill-slide var(--np-motion-expressive-fast-spatial) both;
  }

  @keyframes composer-pill-fade {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  @keyframes composer-pill-slide {
    from {
      transform: translateX(-0.375rem) scale(0.94);
    }
    to {
      transform: translateX(0) scale(1);
    }
  }

  :global(.char-pill-avatar-btn) {
    flex: none;
  }

  .char-pill-avatar-slot {
    width: 1.5rem;
    height: 1.5rem;
    border-radius: var(--np-shape-corner-full);
    display: inline-flex;
  }

  .char-menu-avatar-slot {
    width: 100%;
    height: 100%;
    border-radius: var(--np-shape-corner-full);
    display: inline-flex;
  }

  :global(.char-pill-name-btn) {
    min-width: 0;
    max-width: 11rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .char-pill-name-edit {
    min-width: 7rem;
    max-width: 12rem;
  }

  .composer-input-area {
    grid-area: input;
    min-width: 0;
    display: flex;
    align-items: center;
  }

  .composer-textarea {
    width: 100%;
    min-width: 0;
    margin: 0;
    padding: 0.375rem 0.25rem;
    background: transparent;
    border: none;
    outline: none;
    color: var(--np-color-on-surface);
    font: inherit;
    font-size: 0.9375rem;
    line-height: 1.4;
    resize: none;
    max-height: 9rem;
    overflow-y: auto;
    field-sizing: content;
  }

  .composer-textarea::placeholder {
    color: var(--np-color-on-surface-variant);
  }

  .composer-textarea:disabled {
    opacity: 0.38;
    cursor: not-allowed;
  }

  .composer-grid.composer-expanded .composer-textarea {
    padding: 0.375rem 0.5rem;
    min-height: 2.5rem;
  }

  .composer-send-area {
    grid-area: send;
    display: flex;
    align-items: center;
    transform-origin: center;
    animation:
      composer-pill-fade var(--np-motion-expressive-fast-effects) both,
      composer-send-pop var(--np-motion-expressive-fast-spatial) both;
  }

  @keyframes composer-send-pop {
    from {
      transform: scale(0.65);
    }
    to {
      transform: scale(1);
    }
  }

  :global(.composer-char-menu > .np-menu) {
    max-height: calc(12 * var(--np-menu-item-container-height, 3rem) + 1rem);
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  :global(.composer-char-sheet > .np-sheet-content) {
    max-height: calc(12 * var(--np-menu-item-container-height, 3rem) + 2.5rem);
  }

  @media (prefers-reduced-motion: reduce) {
    .composer-frame,
    .composer-char-area {
      transition: none;
    }

    .char-pill-name-wrap,
    .composer-send-area {
      animation: none;
    }
  }
</style>
