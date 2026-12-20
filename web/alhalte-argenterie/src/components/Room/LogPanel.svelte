<script module lang="ts">
  import type {
    ChatMessage,
    CharacterView,
    LogTabRef,
    MessageAttachment,
    UserProfile,
  } from '../../lib/types';

  /** Payload passed to `onSendMessage` when sending a chat message. */
  export interface LogPanelSendPayload {
    channelAddrHex: string;
    content: string;
    characterId?: string;
    speaker?: string;
    replyTo?: string;
    attachments: MessageAttachment[];
  }

  /** Payload passed to `onCreateTab` when creating a local or global log tab. */
  export interface CreateTabPayload {
    scope: 'local' | 'global';
    name: string;
    secret: boolean;
    allowedUserIds: string[];
  }

  /** Props for `LogPanel.svelte`. */
  export interface LogPanelProps {
    open?: boolean;
    isPortrait?: boolean;
    loading?: boolean;
    sceneName?: string;
    canRenameScene?: boolean;
    localTabs?: LogTabRef[];
    globalTabs?: LogTabRef[];
    activeTabAddr?: string;
    messages?: ChatMessage[];
    characters?: CharacterView[];
    speakerCharacters?: CharacterView[];
    placedCharacterIds?: string[];
    selectedCharacterId?: string | null;
    userProfiles?: Record<string, UserProfile>;
    currentUserId?: string | null;
    isChannelOwner?: boolean;
    canCreateLocalTab?: boolean;
    canCreateGlobalTab?: boolean;
    canUseAssets?: boolean;
    canSplitScene?: boolean;
    canManageScenePermissions?: boolean;
    downloadUrl?: (tin: string) => string;
    replyToHead?: string | undefined;
    pendingAttachments?: MessageAttachment[];
    attachmentNames?: Record<string, string>;
    onClose?: () => void;
    onSelectTab?: (addrHex: string) => void;
    onCreateTab?: (payload: CreateTabPayload) => void | Promise<void>;
    onExport?: (scope: 'scene' | 'room', format: 'html' | 'toml' | 'zip') => void | Promise<void>;
    onSendMessage?: (payload: LogPanelSendPayload) => void | Promise<void>;
    onEditMessage?: (head: string, newContent: string) => void | Promise<void>;
    onDeleteMessage?: (head: string) => void | Promise<void>;
    onAttachFile?: () =>
      | void
      | MessageAttachment
      | MessageAttachment[]
      | Promise<void | MessageAttachment | MessageAttachment[]>;
    onOpenSceneSplit?: () => void;
    onOpenScenePermissions?: () => void;
    onOpenMetro?: (anchorEl?: HTMLElement) => void;
    onRenameScene?: (nextName: string) => void | Promise<void>;
    onFeedback?: (message: string) => void;
  }
</script>

<script lang="ts">
  import { tick } from 'svelte';
  import {
    Button,
    Divider,
    IconButton,
    LoadingIndicator,
    MenuItem,
    Sheet,
    TextField,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import { serializeMessageToml } from '../../lib/roomExport';
  import AdaptiveMenu from '../ui/AdaptiveMenu.svelte';
  import LogComposer from './LogComposer.svelte';
  import LogMessageItem, { type ContextMenuTarget } from './LogMessageItem.svelte';
  import LogTabCreator from './LogTabCreator.svelte';

  let {
    open = $bindable(true),
    isPortrait = false,
    loading = false,
    sceneName = '',
    canRenameScene = false,
    localTabs = [],
    globalTabs = [],
    activeTabAddr = $bindable(''),
    messages = [],
    characters = [],
    speakerCharacters,
    placedCharacterIds = [],
    selectedCharacterId = $bindable<string | null>(null),
    userProfiles = {},
    currentUserId = null,
    isChannelOwner = false,
    canCreateLocalTab = true,
    canCreateGlobalTab = true,
    canUseAssets = true,
    canSplitScene = true,
    canManageScenePermissions = false,
    downloadUrl = (tin: string) => `/cellar/${encodeURIComponent(tin)}/download`,
    replyToHead = $bindable<string | undefined>(undefined),
    pendingAttachments = $bindable<MessageAttachment[]>([]),
    attachmentNames = {},
    onClose,
    onSelectTab,
    onCreateTab,
    onExport,
    onSendMessage,
    onEditMessage,
    onDeleteMessage,
    onAttachFile,
    onOpenSceneSplit,
    onOpenScenePermissions,
    onOpenMetro,
    onRenameScene,
    onFeedback,
  }: LogPanelProps = $props();

  // ===========================================================================
  // Derived data & tabs
  // ===========================================================================

  const visibleLocalTabs = $derived(localTabs.filter((t) => t.canRead));
  const visibleGlobalTabs = $derived(globalTabs.filter((t) => t.canRead));
  const allVisibleTabs = $derived([...visibleLocalTabs, ...visibleGlobalTabs]);
  const activeTab = $derived(allVisibleTabs.find((t) => t.addrHex === activeTabAddr));
  const canWriteActiveTab = $derived(activeTab ? activeTab.canWrite : true);
  const effectiveChannelOwner = $derived(isChannelOwner || Boolean(activeTab?.isOwner));

  const visibleMessages = $derived(messages.filter((m) => !m.deleted));
  const messageByHead = $derived.by(() => {
    const map = new Map<string, ChatMessage>();
    for (const m of messages) {
      map.set(m.head, m);
    }
    return map;
  });

  const currentUserProfile = $derived(
    currentUserId ? userProfiles[currentUserId.toLowerCase()] : undefined,
  );

  const participantPool = $derived(Object.values(userProfiles));

  const replyTargetMessage = $derived(
    replyToHead ? messageByHead.get(replyToHead) : undefined,
  );

  function showToast(msg: string): void {
    onFeedback?.(msg);
  }

  // ===========================================================================
  // Responsive Drawer (Portrait Swipe-Right & Back popstate)
  // ===========================================================================

  let swipeOffsetX = $state(0);
  let isSwiping = $state(false);
  let touchStart: { x: number; y: number; time: number; locked: 'none' | 'horizontal' | 'vertical' } | null =
    null;

  let pushedHistoryEntry = false;
  let closingFromPopstate = false;

  function closePanel(): void {
    if (!open) return;
    open = false;
    onClose?.();
  }

  $effect(() => {
    if (typeof window === 'undefined') return;
    if (isPortrait && open) {
      if (!pushedHistoryEntry) {
        try {
          window.history.pushState({ alhalteLogPanel: true }, '');
          pushedHistoryEntry = true;
        } catch {
          // Ignore restricted history API environments
        }
      }
      const handlePopState = () => {
        if (pushedHistoryEntry && open) {
          pushedHistoryEntry = false;
          closingFromPopstate = true;
          open = false;
          onClose?.();
        }
      };
      window.addEventListener('popstate', handlePopState);
      return () => {
        window.removeEventListener('popstate', handlePopState);
      };
    }

    if (pushedHistoryEntry) {
      pushedHistoryEntry = false;
      if (!closingFromPopstate) {
        try {
          window.history.back();
        } catch {
          // Ignore
        }
      }
    }
    closingFromPopstate = false;
  });

  function handleDrawerTouchStart(event: TouchEvent): void {
    if (!isPortrait || !open || event.touches.length !== 1) return;
    const t = event.touches[0];
    touchStart = { x: t.clientX, y: t.clientY, time: performance.now(), locked: 'none' };
    isSwiping = false;
    swipeOffsetX = 0;
  }

  function handleDrawerTouchMove(event: TouchEvent): void {
    if (!touchStart || event.touches.length !== 1) return;
    const t = event.touches[0];
    const dx = t.clientX - touchStart.x;
    const dy = t.clientY - touchStart.y;

    if (touchStart.locked === 'none') {
      if (Math.abs(dx) < 8 && Math.abs(dy) < 8) return;
      if (dx > 0 && Math.abs(dx) > Math.abs(dy) * 1.2) {
        touchStart.locked = 'horizontal';
        isSwiping = true;
      } else {
        touchStart.locked = 'vertical';
        return;
      }
    }

    if (touchStart.locked === 'horizontal') {
      swipeOffsetX = Math.max(0, dx);
    }
  }

  function handleDrawerTouchEnd(): void {
    if (!touchStart) return;
    const dt = Math.max(1, performance.now() - touchStart.time);
    const velocity = swipeOffsetX / dt;
    const shouldClose = touchStart.locked === 'horizontal' && (swipeOffsetX > 72 || (swipeOffsetX > 32 && velocity > 0.35));
    touchStart = null;
    isSwiping = false;
    swipeOffsetX = 0;
    if (shouldClose) {
      closePanel();
    }
  }

  // ===========================================================================
  // Header: Share & Export Menu
  // ===========================================================================

  let metroAnchorEl = $state<HTMLElement | undefined>(undefined);
  let exportAnchorEl = $state<HTMLElement | undefined>(undefined);
  let exportMenuOpen = $state(false);

  async function copyToClipboard(text: string): Promise<boolean> {
    if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
      try {
        await navigator.clipboard.writeText(text);
        return true;
      } catch {
        // Fall through to execCommand fallback
      }
    }
    if (typeof document !== 'undefined') {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.setAttribute('readonly', 'true');
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      let ok = false;
      try {
        ok = document.execCommand('copy');
      } catch {
        ok = false;
      }
      document.body.removeChild(ta);
      return ok;
    }
    return false;
  }

  async function handleShare(): Promise<void> {
    const shareUrl = typeof window !== 'undefined' ? window.location.href : '';
    if (typeof navigator !== 'undefined' && typeof navigator.share === 'function') {
      try {
        await navigator.share({
          title: sceneName || 'Alhalte Argenterie',
          url: shareUrl,
        });
        return;
      } catch (err) {
        if (err instanceof Error && err.name === 'AbortError') return;
        // Fallback to clipboard copy if share fails
      }
    }
    if (await copyToClipboard(shareUrl)) {
      showToast('共有URLをコピーしました');
    }
  }

  async function handleShareClick(): Promise<void> {
    exportMenuOpen = false;
    await handleShare();
  }

  async function triggerExport(
    scope: 'scene' | 'room',
    format: 'html' | 'toml' | 'zip',
  ): Promise<void> {
    exportMenuOpen = false;
    await onExport?.(scope, format);
  }

  // ===========================================================================
  // Tab Bar & Tab Creation (+ Menu / Bottom Sheet)
  // ===========================================================================

  let localAddBtnEl = $state<HTMLElement | undefined>(undefined);
  let globalAddBtnEl = $state<HTMLElement | undefined>(undefined);
  let createTabOpen = $state(false);
  let createTabScope = $state<'local' | 'global'>('local');

  const createTabAnchorEl = $derived(
    createTabScope === 'local' ? localAddBtnEl : globalAddBtnEl,
  );

  function openCreateTab(scope: 'local' | 'global'): void {
    createTabScope = scope;
    createTabOpen = true;
  }

  function selectTab(addrHex: string): void {
    activeTabAddr = addrHex;
    onSelectTab?.(addrHex);
  }

  // ===========================================================================
  // Message List: Scroll, Context Menu & Inline Edit
  // ===========================================================================

  let messageListEl = $state<HTMLDivElement | undefined>(undefined);
  let composerRef = $state<LogComposer | undefined>(undefined);
  let lastScrolledTab = '';
  let lastMessageCount = 0;
  let hasScrolledInitialOpen = false;
  let wasOpen = false;
  let wasNearBottomBeforeUpdate = true;

  function scrollMessageListToBottom(): void {
    const apply = () => {
      if (messageListEl) {
        messageListEl.scrollTop = messageListEl.scrollHeight;
      }
    };
    void tick().then(() => {
      apply();
      if (typeof requestAnimationFrame === 'function') {
        requestAnimationFrame(apply);
      }
    });
  }

  $effect.pre(() => {
    const _count = visibleMessages.length;
    const _tab = activeTabAddr;
    const _open = open;
    const el = messageListEl;
    if (el) {
      wasNearBottomBeforeUpdate = el.scrollHeight - el.scrollTop - el.clientHeight < 120;
    }
  });

  $effect(() => {
    const el = messageListEl;
    const isOpen = open;
    const tab = activeTabAddr;
    const count = visibleMessages.length;
    const tabChanged = tab !== lastScrolledTab;
    const justOpened = isOpen && !wasOpen;
    if (!el) {
      wasOpen = isOpen;
      return;
    }

    if (tabChanged) {
      hasScrolledInitialOpen = false;
    }

    const needsInitialBottomScroll = isOpen && count > 0 && !hasScrolledInitialOpen;
    const hasNewMessages = count > lastMessageCount;

    if (
      isOpen &&
      (needsInitialBottomScroll ||
        tabChanged ||
        (justOpened && !hasScrolledInitialOpen) ||
        (hasNewMessages && wasNearBottomBeforeUpdate))
    ) {
      if (count > 0) {
        hasScrolledInitialOpen = true;
      }
      scrollMessageListToBottom();
    }

    wasOpen = isOpen;
    lastScrolledTab = tab;
    lastMessageCount = count;
  });

  $effect(() => {
    if (typeof window === 'undefined' || !open) return;
    const vv = window.visualViewport;
    if (!vv) return;
    let prevHeight = vv.height;
    const handleVvResize = () => {
      const nextHeight = vv.height;
      const el = messageListEl;
      if (el && nextHeight < prevHeight) {
        const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 160;
        if (nearBottom) {
          requestAnimationFrame(() => {
            el.scrollTop = el.scrollHeight;
          });
        }
      }
      prevHeight = nextHeight;
    };
    vv.addEventListener('resize', handleVvResize);
    return () => {
      vv.removeEventListener('resize', handleVvResize);
    };
  });

  // Context Menu / Bottom Sheet for messages
  let activeMsgForMenu = $state<ChatMessage | null>(null);
  let msgMenuOpen = $state(false);
  let msgMenuAnchorEl = $state<HTMLElement | undefined>(undefined);
  let virtualPointAnchorEl = $state<HTMLSpanElement | undefined>(undefined);
  let virtualPointPos = $state<{ x: number; y: number } | null>(null);

  function canModifyMessage(msg: ChatMessage): boolean {
    if (effectiveChannelOwner) return true;
    if (currentUserId && msg.userId && currentUserId.toLowerCase() === msg.userId.toLowerCase()) {
      return true;
    }
    return false;
  }

  function handleOpenMessageContextMenu(msg: ChatMessage, target: ContextMenuTarget): void {
    activeMsgForMenu = msg;
    if (target.point) {
      virtualPointPos = target.point;
      msgMenuAnchorEl = undefined;
    } else {
      virtualPointPos = null;
      msgMenuAnchorEl = target.anchor;
    }
    msgMenuOpen = true;
  }

  function handleReplyAction(msg: ChatMessage): void {
    msgMenuOpen = false;
    // Preserves the active secret conversation tab context while setting replyToHead
    replyToHead = msg.head;
    void tick().then(() => {
      composerRef?.focusInput();
    });
  }

  async function handleCopyTextAction(msg: ChatMessage): Promise<void> {
    msgMenuOpen = false;
    if (await copyToClipboard(msg.content)) {
      showToast('テキストをコピーしました');
    }
  }

  async function handleCopyTomlAction(msg: ChatMessage): Promise<void> {
    msgMenuOpen = false;
    if (await copyToClipboard(serializeMessageToml(msg))) {
      showToast('tomlをコピーしました');
    }
  }

  // Inline Edit Mode
  let editingHead = $state<string | null>(null);
  let savingEdit = $state(false);

  function startInlineEdit(msg: ChatMessage): void {
    msgMenuOpen = false;
    editingHead = msg.head;
  }

  function cancelInlineEdit(): void {
    editingHead = null;
  }

  async function saveInlineEdit(head: string, content: string): Promise<void> {
    if (savingEdit) return;
    savingEdit = true;
    try {
      await onEditMessage?.(head, content);
      editingHead = null;
    } finally {
      savingEdit = false;
    }
  }

  async function handleDeleteAction(msg: ChatMessage): Promise<void> {
    msgMenuOpen = false;
    await onDeleteMessage?.(msg.head);
  }

  function scrollToMessage(head: string): void {
    const target = messageListEl?.querySelector<HTMLElement>(`[data-head="${CSS.escape(head)}"]`);
    target?.scrollIntoView({ behavior: 'smooth', block: 'center' });
  }

  // Inline Scene Rename in Header
  let editingSceneName = $state(false);
  let sceneNameDraft = $state('');
  let savingSceneName = $state(false);
  let sceneNameInputEl = $state<HTMLInputElement | HTMLTextAreaElement | undefined>(undefined);

  function startEditingSceneName(): void {
    if (!canRenameScene) return;
    sceneNameDraft = sceneName;
    editingSceneName = true;
    void tick().then(() => {
      sceneNameInputEl?.focus();
    });
  }

  async function commitSceneName(): Promise<void> {
    if (!editingSceneName || savingSceneName) return;
    const trimmed = sceneNameDraft.trim();
    editingSceneName = false;
    if (trimmed === sceneName.trim()) return;
    savingSceneName = true;
    try {
      await onRenameScene?.(trimmed);
    } finally {
      savingSceneName = false;
    }
  }

  function handleSceneNameKeydown(event: KeyboardEvent): void {
    if (event.key === 'Enter' && !event.isComposing) {
      event.preventDefault();
      void commitSceneName();
    } else if (event.key === 'Escape') {
      event.preventDefault();
      editingSceneName = false;
    }
  }
</script>

{#snippet panelBody()}
  <div class="log-panel-shell">
    <!-- 2. Header -->
    <header class="log-header">
      <div class="log-header-left">
        <IconButton
          variant="text"
          size="m"
          aria-label="ログを閉じる"
          onclick={closePanel}
        >
          <Icon>{isPortrait ? 'close' : 'chevron_right'}</Icon>
        </IconButton>
      </div>

      {#if editingSceneName}
        <div class="log-header-title-edit">
          <TextField
            variant="outlined"
            bind:value={sceneNameDraft}
            bind:inputElement={sceneNameInputEl}
            aria-label="シーン名"
            placeholder="シーン名（空欄で無題）"
            disabled={savingSceneName}
            onblur={() => void commitSceneName()}
            onkeydown={handleSceneNameKeydown}
          />
        </div>
      {:else if canRenameScene}
        <Button
          type="button"
          variant="text"
          size="s"
          class="log-header-title-btn"
          title="クリックしてシーン名を変更"
          onclick={startEditingSceneName}
        >
          <span class="log-header-title-text">{sceneName || 'ログ'}</span>
        </Button>
      {:else}
        <h2 class="log-header-title" title={sceneName}>{sceneName || 'ログ'}</h2>
      {/if}

      <div class="log-header-right">
        <IconButton
          bind:element={metroAnchorEl}
          width="default"
          size="m"
          variant="text"
          aria-label="シーンメトロ"
          onclick={(e) => onOpenMetro?.(metroAnchorEl ?? (e.currentTarget as HTMLElement))}
        >
          <Icon>account_tree</Icon>
        </IconButton>
        <IconButton
          bind:element={exportAnchorEl}
          width="narrow"
          size="m"
          variant="tonal"
          aria-label="ログ出力メニュー"
          aria-expanded={exportMenuOpen}
          onclick={() => (exportMenuOpen = !exportMenuOpen)}
        >
          <Icon>more_vert</Icon>
        </IconButton>
      </div>
    </header>

    <Divider />

    <!-- 3. Tab Bar (Unified horizontal scrollable strip: Local Tabs + | Global Tabs +) -->
    {#snippet tabStrip(tabs: LogTabRef[])}
      {#each tabs as tab (tab.addrHex)}
        <Button
          variant={tab.addrHex === activeTabAddr ? 'tonal' : 'text'}
          size="s"
          class="log-tab-btn"
          aria-pressed={tab.addrHex === activeTabAddr}
          onclick={() => selectTab(tab.addrHex)}
        >
          {tab.name}
        </Button>
      {/each}
    {/snippet}

    <div class="tab-bar tab-strip-scroll" role="region" aria-label="ログチャンネルタブ">
      {@render tabStrip(visibleLocalTabs)}
      {#if canCreateLocalTab}
        <IconButton
          bind:element={localAddBtnEl}
          size="xs"
          variant="text"
          class="tab-add-btn"
          aria-label="ローカルタブを追加"
          onclick={() => openCreateTab('local')}
        >
          <Icon>add</Icon>
        </IconButton>
      {/if}

      <span class="tab-scope-divider" aria-hidden="true"></span>

      {@render tabStrip(visibleGlobalTabs)}
      {#if canCreateGlobalTab}
        <IconButton
          bind:element={globalAddBtnEl}
          size="xs"
          variant="text"
          class="tab-add-btn"
          aria-label="グローバルタブを追加"
          onclick={() => openCreateTab('global')}
        >
          <Icon>add</Icon>
        </IconButton>
      {/if}
    </div>

    <Divider />

    <!-- 4. Message List -->
    <div
      class="message-list"
      bind:this={messageListEl}
      role="log"
      aria-live="polite"
      aria-busy={loading}
    >
      {#if loading && visibleMessages.length === 0}
        <div class="message-loading" role="status" aria-label="シーンを読み込み中">
          <LoadingIndicator contained />
        </div>
      {:else if visibleMessages.length === 0}
        <div class="message-empty">まだメッセージはありません</div>
      {:else}
        {#if loading}
          <div class="message-loading-banner" role="status" aria-label="シーンを読み込み中">
            <LoadingIndicator contained class="message-loading-compact" />
          </div>
        {/if}
        {#each visibleMessages as msg (msg.head)}
          <LogMessageItem
            {msg}
            replyTarget={msg.replyTo ? messageByHead.get(msg.replyTo) : undefined}
            {characters}
            {userProfiles}
            {downloadUrl}
            {attachmentNames}
            canReply={canWriteActiveTab}
            isEditing={editingHead === msg.head}
            {savingEdit}
            onReply={handleReplyAction}
            onOpenContextMenu={handleOpenMessageContextMenu}
            onScrollToMessage={scrollToMessage}
            onSaveEdit={saveInlineEdit}
            onCancelEdit={cancelInlineEdit}
          />
        {/each}
      {/if}
    </div>

    <!-- 5. 2-State Discord-Style Composer (hidden when active tab is read-only) -->
    {#if canWriteActiveTab}
      <LogComposer
        bind:this={composerRef}
        {activeTabAddr}
        {canWriteActiveTab}
        {canUseAssets}
        {canSplitScene}
        characters={speakerCharacters ?? characters}
        {placedCharacterIds}
        bind:selectedCharacterId
        {currentUserProfile}
        {downloadUrl}
        {isPortrait}
        bind:replyToHead
        {replyTargetMessage}
        bind:pendingAttachments
        {attachmentNames}
        {onSendMessage}
        {onAttachFile}
        {onOpenSceneSplit}
      />
    {/if}
  </div>
{/snippet}

<!-- Responsive Root Container -->
{#if isPortrait}
  <Sheet
    bind:open
    placement="end"
    modal={true}
    class={['log-panel-sheet', isSwiping && 'log-panel-sheet-swiping']}
    style={swipeOffsetX > 0 ? `translate: ${swipeOffsetX}px 0` : undefined}
    ontouchstart={handleDrawerTouchStart}
    ontouchmove={handleDrawerTouchMove}
    ontouchend={handleDrawerTouchEnd}
    ontouchcancel={handleDrawerTouchEnd}
    onclose={() => {
      if (open) {
        open = false;
        onClose?.();
      }
    }}
  >
    {@render panelBody()}
  </Sheet>
{:else}
  <aside
    class={['log-panel-docked', !open && 'log-panel-docked-closed']}
    aria-label="ログパネル"
    aria-hidden={!open}
    inert={!open ? true : undefined}
  >
    <div class="log-panel-docked-inner">
      {@render panelBody()}
    </div>
  </aside>
{/if}

<!-- Virtual anchor for message right-click / long-press -->
<span
  bind:this={virtualPointAnchorEl}
  class="virtual-point-anchor"
  style={virtualPointPos
    ? `left: ${virtualPointPos.x}px; top: ${virtualPointPos.y}px;`
    : 'left: 0; top: 0; visibility: hidden;'}
  aria-hidden="true"
></span>

<!-- 3-dot Scene / Export Menu (Landscape) / Bottom Sheet (Portrait) -->
<AdaptiveMenu
  bind:open={exportMenuOpen}
  anchor={exportAnchorEl ?? null}
  portrait={isPortrait}
  headline="メニュー"
  ariaLabel="シーン・ログ出力メニュー"
  placement="bottom-end"
>
  <MenuItem onclick={handleShareClick}>
    {#snippet start()}<Icon>share</Icon>{/snippet}
    共有
  </MenuItem>
  {#if canManageScenePermissions && onOpenScenePermissions}
    <MenuItem
      onclick={() => {
        exportMenuOpen = false;
        onOpenScenePermissions();
      }}
    >
      {#snippet start()}<Icon>admin_panel_settings</Icon>{/snippet}
      権限設定
    </MenuItem>
  {/if}
  <Divider />
  <MenuItem onclick={() => triggerExport('scene', 'html')}>
    {#snippet start()}<Icon>code</Icon>{/snippet}
    シーンHTML出力
  </MenuItem>
  <MenuItem onclick={() => triggerExport('scene', 'toml')}>
    {#snippet start()}<Icon>description</Icon>{/snippet}
    シーンtoml出力
  </MenuItem>
  <MenuItem onclick={() => triggerExport('room', 'html')}>
    {#snippet start()}<Icon>code</Icon>{/snippet}
    全体HTML出力
  </MenuItem>
  <MenuItem onclick={() => triggerExport('room', 'zip')}>
    {#snippet start()}<Icon>folder_zip</Icon>{/snippet}
    部屋ZIP出力
  </MenuItem>
</AdaptiveMenu>

<!-- Create Tab Popover / Bottom Sheet -->
<LogTabCreator
  bind:open={createTabOpen}
  scope={createTabScope}
  anchor={createTabAnchorEl ?? null}
  {isPortrait}
  {participantPool}
  {onCreateTab}
/>

<!-- Message Context Menu (Landscape) / Bottom Sheet (Portrait) -->
<AdaptiveMenu
  bind:open={msgMenuOpen}
  anchor={(virtualPointPos ? virtualPointAnchorEl : msgMenuAnchorEl) ?? null}
  portrait={isPortrait}
  headline="メッセージ操作"
  ariaLabel="メッセージ操作"
  placement={virtualPointPos ? 'bottom-start' : 'bottom-end'}
  manual={true}
>
  {#if activeMsgForMenu}
    {#if canWriteActiveTab}
      <MenuItem onclick={() => handleReplyAction(activeMsgForMenu!)}>
        {#snippet start()}<Icon>reply</Icon>{/snippet}
        返信
      </MenuItem>
    {/if}
    <MenuItem onclick={() => handleCopyTextAction(activeMsgForMenu!)}>
      {#snippet start()}<Icon>content_copy</Icon>{/snippet}
      テキストをコピー
    </MenuItem>
    <MenuItem onclick={() => handleCopyTomlAction(activeMsgForMenu!)}>
      {#snippet start()}<Icon>code</Icon>{/snippet}
      tomlをコピー
    </MenuItem>
    {#if canModifyMessage(activeMsgForMenu)}
      <Divider />
      <MenuItem onclick={() => startInlineEdit(activeMsgForMenu!)}>
        {#snippet start()}<Icon>edit</Icon>{/snippet}
        編集
      </MenuItem>
      <MenuItem
        class="alht-destructive-item"
        onclick={() => handleDeleteAction(activeMsgForMenu!)}
      >
        {#snippet start()}<Icon>delete</Icon>{/snippet}
        削除
      </MenuItem>
    {/if}
  {/if}
</AdaptiveMenu>

<style>
  /* Responsive Containers */
  .log-panel-docked {
    --_panel-w: var(--alht-log-panel-width, min(24rem, 45vw));
    flex: 0 0 auto;
    display: flex;
    width: var(--_panel-w);
    max-width: 100%;
    height: 100%;
    background-color: var(--np-color-surface);
    color: var(--np-color-on-surface);
    border-inline-start: 1px solid var(--np-color-outline-variant);
    box-shadow: var(--np-elevation-1);
    overflow: hidden;
    opacity: 1;
    transition:
      width var(--np-motion-expressive-default-spatial),
      opacity var(--np-motion-expressive-default-effects),
      border-inline-start-color var(--np-motion-expressive-fast-effects),
      box-shadow var(--np-motion-expressive-default-effects);
  }

  .log-panel-docked-closed {
    width: 0;
    border-inline-start-color: transparent;
    box-shadow: none;
    opacity: 0;
    pointer-events: none;
  }

  .log-panel-docked-inner {
    width: var(--_panel-w);
    min-width: var(--_panel-w);
    height: 100%;
    display: flex;
    flex-direction: column;
    transform: translateX(0);
    transition: transform var(--np-motion-expressive-default-spatial);
  }

  .log-panel-docked-closed .log-panel-docked-inner {
    transform: translateX(2rem);
  }

  :global(.log-panel-sheet) {
    --np-sheet-size: min(92vw, 26rem);
    --np-sheet-container-color: var(--np-color-surface);
    top: var(--alht-vv-top, 0px);
    bottom: auto;
    height: var(--alht-vv-height, 100dvh);
    max-height: var(--alht-vv-height, 100dvh);
  }

  :global(.log-panel-sheet > .np-sheet-content) {
    padding: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  :global(.log-panel-sheet.log-panel-sheet-swiping) {
    transition: none;
  }

  .log-panel-shell {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
    background-color: var(--np-color-surface);
    color: var(--np-color-on-surface);
  }

  /* Header */
  .log-header {
    flex: none;
    display: flex;
    align-items: center;
    gap: 0.25rem;
    padding: 0.375rem 0.5rem;
    background-color: var(--np-color-surface-container-low);
  }

  .log-header-left,
  .log-header-right {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    flex: none;
  }

  .log-header-title {
    flex: 1;
    min-width: 0;
    margin: 0;
    text-align: center;
    font-size: 1rem;
    font-weight: 600;
    line-height: 1.5rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--np-color-on-surface);
  }

  :global(.log-header-title-btn) {
    flex: 1;
    min-width: 0;
    max-width: 100%;
    justify-content: center;
    --np-button-label-text-color: var(--np-color-on-surface);
  }

  .log-header-title-text {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 1rem;
    font-weight: 600;
  }

  .log-header-title-edit {
    flex: 1;
    min-width: 0;
  }

  /* Tab Bar */
  .tab-bar {
    flex: none;
    background-color: var(--np-color-surface);
    min-height: 3rem;
  }

  .tab-strip-scroll {
    display: flex;
    align-items: center;
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: thin;
    white-space: nowrap;
    gap: 0.25rem;
    padding: 0.25rem 0.5rem;
  }

  :global(.log-tab-btn),
  :global(.tab-add-btn) {
    flex: none;
    white-space: nowrap;
  }

  .tab-scope-divider {
    width: 1px;
    height: 1.25rem;
    background-color: var(--np-color-outline-variant);
    flex: none;
    margin-inline: 0.25rem;
  }

  /* Message List */
  .message-list {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0.75rem 0.625rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    overscroll-behavior: contain;
  }

  .message-loading {
    margin: auto;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 1rem;
  }

  .message-loading-banner {
    position: sticky;
    top: 0;
    z-index: 2;
    display: flex;
    justify-content: center;
    pointer-events: none;
    padding-block: 0.25rem;
  }

  :global(.message-loading-compact) {
    --np-loading-indicator-size: 2.25rem;
    box-shadow: var(--np-elevation-1);
  }

  .message-empty {
    margin: auto;
    font-size: 0.875rem;
    color: var(--np-color-on-surface-variant);
  }

  .virtual-point-anchor {
    position: fixed;
    width: 1px;
    height: 1px;
    pointer-events: none;
  }

  @media (prefers-reduced-motion: reduce) {
    .log-panel-docked,
    .log-panel-docked-inner {
      transition: none;
    }
  }
</style>
