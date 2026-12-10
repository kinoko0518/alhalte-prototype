<script module lang="ts">
  import type { ChatMessage, CharacterView, LogTabRef, UserProfile } from '../../lib/types';

  /** Payload passed to `onSendMessage` when sending a chat message. */
  export interface LogPanelSendPayload {
    channelAddrHex: string;
    content: string;
    characterId?: string;
    speakerOverride?: string;
    speaker?: string;
    replyTo?: string;
    attachments: string[];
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
    sceneName?: string;
    localTabs?: LogTabRef[];
    globalTabs?: LogTabRef[];
    activeTabAddr?: string;
    messages?: ChatMessage[];
    characters?: CharacterView[];
    selectedCharacterId?: string | null;
    userProfiles?: Record<string, UserProfile>;
    roomUsers?: UserProfile[];
    currentUserId?: string | null;
    isChannelOwner?: boolean;
    downloadUrl?: (tin: string) => string;
    replyToHead?: string | undefined;
    pendingAttachments?: string[];
    attachmentNames?: Record<string, string>;
    onClose?: () => void;
    onSelectTab?: (addrHex: string) => void;
    onCreateTab?: (payload: CreateTabPayload) => void | Promise<void>;
    onExport?: (scope: 'scene' | 'room', format: 'html' | 'toml') => void | Promise<void>;
    onSendMessage?: (payload: LogPanelSendPayload) => void | Promise<void>;
    onEditMessage?: (head: string, newContent: string) => void | Promise<void>;
    onDeleteMessage?: (head: string) => void | Promise<void>;
    onAttachFile?: () => void | string | string[] | Promise<void | string | string[]>;
    onOpenSceneSplit?: () => void;
    onOpenMetro?: (anchorEl?: HTMLElement) => void;
  }
</script>

<script lang="ts">
  import { tick } from 'svelte';
  import { stringify as stringifyToml } from 'smol-toml';
  import {
    AssistChip,
    Button,
    Divider,
    IconButton,
    InputChip,
    List,
    ListItem,
    Menu,
    MenuItem,
    Sheet,
    Snackbar,
    Switch,
    TextField,
  } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import {
    resolveAssetUrl,
    resolveCharacterIconUrl,
    resolveInitial,
    resolveUserDisplayName,
  } from '../../lib/resolvers';
  import {
    applyMenuPosition,
    bindManualPopoverDismiss,
    computeMenuPosition,
    getMenuPositionStyle,
  } from '../../utils/menuPosition';

  let {
    open = $bindable(true),
    isPortrait = false,
    sceneName = '',
    localTabs = [],
    globalTabs = [],
    activeTabAddr = $bindable(''),
    messages = [],
    characters = [],
    selectedCharacterId = $bindable<string | null>(null),
    userProfiles = {},
    roomUsers = [],
    currentUserId = null,
    isChannelOwner = false,
    downloadUrl = (tin: string) => `/cellar/${encodeURIComponent(tin)}/download`,
    replyToHead = $bindable<string | undefined>(undefined),
    pendingAttachments = $bindable<string[]>([]),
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
    onOpenMetro,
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

  const selectedCharacter = $derived(
    selectedCharacterId
      ? characters.find((c) => c.manifestId === selectedCharacterId)
      : undefined,
  );

  const currentUserProfile = $derived(
    currentUserId ? userProfiles[currentUserId.toLowerCase()] : undefined,
  );

  const baseSpeakerName = $derived(
    selectedCharacter?.name ?? resolveUserDisplayName(currentUserProfile, 'PL'),
  );

  const selectedCharacterAvatarUrl = $derived(
    resolveCharacterIconUrl(selectedCharacter, undefined, downloadUrl),
  );

  const participantPool = $derived.by<UserProfile[]>(() => {
    if (roomUsers.length > 0) return roomUsers;
    return Object.values(userProfiles);
  });

  // ===========================================================================
  // Toast / Snackbar
  // ===========================================================================

  let toastOpen = $state(false);
  let toastMessage = $state('');

  function showToast(msg: string): void {
    toastMessage = msg;
    toastOpen = true;
  }

  // ===========================================================================
  // Responsive Drawer (Portrait Swipe-Right & Back popstate)
  // ===========================================================================

  let drawerEl = $state<HTMLDialogElement | undefined>(undefined);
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
  let exportMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let exportMenuOpen = $state(false);
  let exportMenuStyle = $state('');

  $effect(() => {
    if (exportMenuOpen && !isPortrait && exportMenuEl && exportAnchorEl) {
      exportMenuStyle = computeMenuPosition(exportAnchorEl, exportMenuEl, {
        placement: 'bottom-end',
      }).styleString;
      return applyMenuPosition(exportMenuEl, exportAnchorEl, { placement: 'bottom-end' });
    }
  });

  function toggleExportMenu(): void {
    if (!exportMenuOpen && !isPortrait && exportAnchorEl) {
      exportMenuStyle = getMenuPositionStyle(exportAnchorEl, { placement: 'bottom-end' });
    }
    exportMenuOpen = !exportMenuOpen;
  }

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

  async function triggerExport(scope: 'scene' | 'room', format: 'html' | 'toml'): Promise<void> {
    exportMenuOpen = false;
    await onExport?.(scope, format);
  }

  // ===========================================================================
  // Tab Bar & Tab Creation (+ Menu / Bottom Sheet)
  // ===========================================================================

  let localAddBtnEl = $state<HTMLElement | undefined>(undefined);
  let globalAddBtnEl = $state<HTMLElement | undefined>(undefined);
  let createTabMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let createTabOpen = $state(false);
  let createTabScope = $state<'local' | 'global'>('local');
  let createTabMenuStyle = $state('');

  let newTabName = $state('');
  let newTabSecret = $state(false);
  let newTabParticipantIds = $state<string[]>([]);
  let creatingTab = $state(false);

  let participantAddBtnEl = $state<HTMLElement | undefined>(undefined);
  let participantMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let participantPickerOpen = $state(false);
  let participantMenuStyle = $state('');

  const createTabAnchorEl = $derived(
    createTabScope === 'local' ? localAddBtnEl : globalAddBtnEl,
  );

  const addedParticipants = $derived(
    newTabParticipantIds.map(
      (id) =>
        participantPool.find((u) => u.user_id === id) ?? {
          user_id: id,
          username: id.slice(0, 8),
          dispname: id.slice(0, 8),
        },
    ),
  );

  const availableParticipants = $derived(
    participantPool.filter((u) => !newTabParticipantIds.includes(u.user_id)),
  );

  $effect(() => {
    if (createTabOpen && !isPortrait && createTabMenuEl && createTabAnchorEl) {
      const opts = {
        placement: createTabScope === 'local' ? 'bottom-start' : 'bottom-end',
        estimatedWidth: 304,
        estimatedHeight: 320,
      } as const;
      createTabMenuStyle = computeMenuPosition(createTabAnchorEl, createTabMenuEl, opts).styleString;
      return applyMenuPosition(createTabMenuEl, createTabAnchorEl, opts);
    }
  });

  $effect(() => {
    if (participantPickerOpen && participantMenuEl && participantAddBtnEl) {
      const opts = {
        placement: 'top-end',
        estimatedWidth: 220,
        estimatedHeight: 200,
      } as const;
      participantMenuStyle = computeMenuPosition(participantAddBtnEl, participantMenuEl, opts).styleString;
      return applyMenuPosition(participantMenuEl, participantAddBtnEl, opts);
    }
  });

  function openCreateTab(scope: 'local' | 'global'): void {
    createTabScope = scope;
    newTabName = '';
    newTabSecret = false;
    newTabParticipantIds = [];
    participantPickerOpen = false;
    const anchor = scope === 'local' ? localAddBtnEl : globalAddBtnEl;
    if (!isPortrait && anchor) {
      createTabMenuStyle = getMenuPositionStyle(anchor, {
        placement: scope === 'local' ? 'bottom-start' : 'bottom-end',
        estimatedWidth: 304,
        estimatedHeight: 320,
      });
    }
    createTabOpen = true;
  }

  function toggleParticipantPicker(): void {
    if (!participantPickerOpen && participantAddBtnEl) {
      participantMenuStyle = getMenuPositionStyle(participantAddBtnEl, {
        placement: 'top-end',
        estimatedWidth: 220,
        estimatedHeight: 200,
      });
    }
    participantPickerOpen = !participantPickerOpen;
  }

  function addParticipant(userId: string): void {
    if (!newTabParticipantIds.includes(userId)) {
      newTabParticipantIds = [...newTabParticipantIds, userId];
    }
    participantPickerOpen = false;
  }

  function removeParticipant(userId: string): void {
    newTabParticipantIds = newTabParticipantIds.filter((id) => id !== userId);
  }

  async function handleCreateTabConfirm(): Promise<void> {
    const trimmed = newTabName.trim();
    if (!trimmed || creatingTab) return;
    creatingTab = true;
    try {
      await onCreateTab?.({
        scope: createTabScope,
        name: trimmed,
        secret: newTabSecret,
        allowedUserIds: newTabSecret ? [...newTabParticipantIds] : [],
      });
      createTabOpen = false;
    } finally {
      creatingTab = false;
    }
  }

  function selectTab(addrHex: string): void {
    activeTabAddr = addrHex;
    onSelectTab?.(addrHex);
  }

  // ===========================================================================
  // Message List: Avatars, Attachments, Context Menu & Inline Edit
  // ===========================================================================

  let messageListEl = $state<HTMLDivElement | undefined>(undefined);
  let lastScrolledTab = '';
  let lastMessageCount = 0;

  $effect(() => {
    const el = messageListEl;
    const count = visibleMessages.length;
    const tabChanged = activeTabAddr !== lastScrolledTab;
    if (!el) return;

    if (tabChanged || count > lastMessageCount) {
      const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 120;
      if (tabChanged || nearBottom) {
        void tick().then(() => {
          el.scrollTop = el.scrollHeight;
        });
      }
    }
    lastScrolledTab = activeTabAddr;
    lastMessageCount = count;
  });

  function isDirectUrl(val: string): boolean {
    return (
      val.startsWith('http://') ||
      val.startsWith('https://') ||
      val.startsWith('/') ||
      val.startsWith('data:') ||
      val.startsWith('blob:')
    );
  }

  function resolveMessageAvatar(msg: ChatMessage): { url?: string; initial: string } {
    const initial = resolveInitial(msg.speaker);
    const matchedChar = characters.find((c) => c.name === msg.speaker);
    if (matchedChar) {
      if (msg.emotion) {
        const emo = matchedChar.emotions.find((e) => e.label === msg.emotion);
        if (emo?.icon) {
          const emoUrl = resolveAssetUrl(emo.icon, undefined, downloadUrl);
          if (emoUrl) return { url: emoUrl, initial };
        }
      }
      const charIconUrl = resolveCharacterIconUrl(matchedChar, undefined, downloadUrl);
      if (charIconUrl) {
        return { url: charIconUrl, initial };
      }
    }
    const profile = msg.userId ? userProfiles[msg.userId.toLowerCase()] : undefined;
    if (profile?.icon) {
      const profileUrl = resolveAssetUrl(profile.icon, undefined, downloadUrl);
      if (profileUrl) return { url: profileUrl, initial };
    }
    return { initial };
  }

  const timeFormatter = new Intl.DateTimeFormat('ja-JP', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });

  function formatTimestamp(ts: number): string {
    if (!Number.isFinite(ts) || ts <= 0) return '';
    const ms = ts < 1e12 ? ts * 1000 : ts;
    return timeFormatter.format(new Date(ms));
  }

  interface ParsedAttachment {
    raw: string;
    tin: string;
    name: string;
    url: string;
    kind: 'image' | 'video' | 'file' | 'unknown';
  }

  const IMAGE_EXT_RE = /\.(png|jpe?g|gif|webp|avif|svg|bmp)$/i;
  const VIDEO_EXT_RE = /\.(mp4|webm|mov|m4v|ogv|ogg)$/i;

  function parseAttachment(raw: string): ParsedAttachment {
    let tin = raw;
    let name = attachmentNames[raw] ?? '';
    let mime = '';

    if (!isDirectUrl(raw) && raw.includes('|')) {
      const parts = raw.split('|');
      tin = parts[0] ?? raw;
      name = parts[1] || attachmentNames[tin] || name;
      mime = parts[2] ?? '';
    } else if (!isDirectUrl(raw) && raw.includes(':')) {
      const idx = raw.indexOf(':');
      tin = raw.slice(0, idx);
      name = raw.slice(idx + 1) || attachmentNames[tin] || name;
    }

    if (!name) {
      if (isDirectUrl(tin)) {
        const clean = tin.split('?')[0] ?? tin;
        name = clean.split('/').pop() || 'file';
      } else {
        name = `${tin.slice(0, 12)}${tin.length > 12 ? '…' : ''}`;
      }
    }

    const url = resolveAssetUrl(tin, undefined, downloadUrl) || tin;
    let kind: ParsedAttachment['kind'] = 'unknown';
    if (mime.startsWith('image/') || IMAGE_EXT_RE.test(name) || IMAGE_EXT_RE.test(url)) {
      kind = 'image';
    } else if (mime.startsWith('video/') || VIDEO_EXT_RE.test(name) || VIDEO_EXT_RE.test(url)) {
      kind = 'video';
    } else if (mime.length > 0 || /\.[a-z0-9]{1,8}$/i.test(name)) {
      kind = 'file';
    }

    return { raw, tin, name, url, kind };
  }

  let failedImageAttachments = $state<Record<string, boolean>>({});

  function markAttachmentNotImage(raw: string): void {
    failedImageAttachments = { ...failedImageAttachments, [raw]: true };
  }

  // Context Menu / Bottom Sheet for messages
  let activeMsgForMenu = $state<ChatMessage | null>(null);
  let msgMenuOpen = $state(false);
  let msgMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let msgMenuAnchorEl = $state<HTMLElement | undefined>(undefined);
  let virtualPointAnchorEl = $state<HTMLSpanElement | undefined>(undefined);
  let virtualPointPos = $state<{ x: number; y: number } | null>(null);
  let msgMenuStyle = $state('');

  $effect(() => {
    const anchor = virtualPointPos ? virtualPointAnchorEl : msgMenuAnchorEl;
    if (msgMenuOpen && !isPortrait && msgMenuEl && anchor) {
      const opts = {
        placement: virtualPointPos ? 'bottom-start' : 'bottom-end',
      } as const;
      msgMenuStyle = computeMenuPosition(anchor, msgMenuEl, opts).styleString;
      const posCleanup = applyMenuPosition(msgMenuEl, anchor, opts);
      const dismissCleanup = bindManualPopoverDismiss(msgMenuEl, () => {
        msgMenuOpen = false;
      });
      return () => {
        posCleanup();
        dismissCleanup();
      };
    }
  });

  function canModifyMessage(msg: ChatMessage): boolean {
    if (effectiveChannelOwner) return true;
    if (currentUserId && msg.userId && currentUserId.toLowerCase() === msg.userId.toLowerCase()) {
      return true;
    }
    return false;
  }

  function openMessageMenuFromButton(msg: ChatMessage, anchor: HTMLElement | undefined): void {
    activeMsgForMenu = msg;
    virtualPointPos = null;
    msgMenuAnchorEl = anchor;
    if (!isPortrait && anchor) {
      msgMenuStyle = getMenuPositionStyle(anchor, { placement: 'bottom-end' });
    }
    msgMenuOpen = true;
  }

  function openMessageMenuAtPoint(msg: ChatMessage, x: number, y: number): void {
    activeMsgForMenu = msg;
    virtualPointPos = { x, y };
    msgMenuAnchorEl = virtualPointAnchorEl;
    msgMenuOpen = true;
  }

  let longPressTimer: ReturnType<typeof setTimeout> | null = null;
  let longPressStart: { x: number; y: number } | null = null;

  function clearLongPress(): void {
    if (longPressTimer !== null) {
      clearTimeout(longPressTimer);
      longPressTimer = null;
    }
    longPressStart = null;
  }

  function handleMsgTouchStart(msg: ChatMessage, event: TouchEvent): void {
    if (event.touches.length !== 1) return;
    clearLongPress();
    const touch = event.touches[0];
    const x = touch.clientX;
    const y = touch.clientY;
    longPressStart = { x, y };
    longPressTimer = setTimeout(() => {
      longPressTimer = null;
      openMessageMenuAtPoint(msg, x, y);
    }, 500);
  }

  function handleMsgTouchMove(event: TouchEvent): void {
    if (!longPressStart || event.touches.length !== 1) return;
    const touch = event.touches[0];
    if (Math.hypot(touch.clientX - longPressStart.x, touch.clientY - longPressStart.y) > 10) {
      clearLongPress();
    }
  }

  function handleReplyAction(msg: ChatMessage): void {
    msgMenuOpen = false;
    // Preserves the active secret conversation tab context while setting replyToHead
    replyToHead = msg.head;
    void tick().then(() => {
      composerInputEl?.focus();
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
    const msgTable: Record<string, unknown> = {
      content: msg.content,
      ...(msg.speaker ? { speaker: msg.speaker } : {}),
      ...(msg.emotion ? { emotion: msg.emotion } : {}),
      ...(msg.replyTo ? { reply_to: msg.replyTo } : {}),
      ...(msg.attachments.length > 0 ? { attachments: msg.attachments } : {}),
      ...(msg.se ? { se: msg.se } : {}),
      ...(msg.cutin ? { cutin: msg.cutin } : {}),
      ...(msg.staging ? { staging: msg.staging } : {}),
    };
    const toml = stringifyToml({ message: msgTable });
    if (await copyToClipboard(toml)) {
      showToast('tomlをコピーしました');
    }
  }

  // Inline Edit Mode
  let editingHead = $state<string | null>(null);
  let editingContent = $state('');
  let savingEdit = $state(false);

  function startInlineEdit(msg: ChatMessage): void {
    msgMenuOpen = false;
    editingHead = msg.head;
    editingContent = msg.content;
  }

  function cancelInlineEdit(): void {
    editingHead = null;
    editingContent = '';
  }

  async function saveInlineEdit(): Promise<void> {
    if (!editingHead || savingEdit) return;
    const head = editingHead;
    const content = editingContent;
    savingEdit = true;
    try {
      await onEditMessage?.(head, content);
      editingHead = null;
      editingContent = '';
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

  // ===========================================================================
  // 2-State Discord-Style Composer
  // ===========================================================================

  let composerText = $state('');
  let composerFocused = $state(false);
  let composerFrameEl = $state<HTMLDivElement | undefined>(undefined);
  let composerInputAreaEl = $state<HTMLDivElement | undefined>(undefined);
  let composerPlusAreaEl = $state<HTMLDivElement | undefined>(undefined);
  let composerInputEl = $state<HTMLTextAreaElement | undefined>(undefined);
  let sendingMessage = $state(false);

  // Speaker override persists until a character is re-selected
  let speakerOverride = $state('');
  let editingSpeakerName = $state(false);
  let speakerDraft = $state('');
  let speakerInputEl = $state<HTMLInputElement | HTMLTextAreaElement | undefined>(undefined);

  const effectiveSpeakerName = $derived(speakerOverride || baseSpeakerName);

  let charPillEl = $state<HTMLDivElement | undefined>(undefined);
  let charMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let charMenuOpen = $state(false);
  let charMenuStyle = $state('');

  let plusBtnEl = $state<HTMLElement | undefined>(undefined);
  let plusMenuEl = $state<HTMLDivElement | undefined>(undefined);
  let plusMenuOpen = $state(false);
  let plusMenuStyle = $state('');

  const isComposerExpanded = $derived(
    composerFocused ||
      composerText.length > 0 ||
      Boolean(replyToHead) ||
      pendingAttachments.length > 0 ||
      editingSpeakerName ||
      charMenuOpen ||
      plusMenuOpen,
  );

  const canSend = $derived(
    !sendingMessage &&
      canWriteActiveTab &&
      (composerText.trim().length > 0 || pendingAttachments.length > 0),
  );

  // M3 Expressive FLIP animation between compact (1-row pill) and expanded (2-row) composer
  let prevComposerExpanded: boolean | null = null;
  let composerFlipSnapshot: {
    frameHeight: number;
    rects: Array<[HTMLElement, DOMRect]>;
  } | null = null;
  let activeComposerAnims: Animation[] = [];

  $effect.pre(() => {
    const expanded = isComposerExpanded;
    if (prevComposerExpanded !== null && prevComposerExpanded !== expanded && composerFrameEl) {
      const targets = [composerInputAreaEl, composerPlusAreaEl, charPillEl].filter(
        (el): el is HTMLDivElement => Boolean(el),
      );
      composerFlipSnapshot = {
        frameHeight: composerFrameEl.getBoundingClientRect().height,
        rects: targets.map((el) => [el, el.getBoundingClientRect()]),
      };
    }
    prevComposerExpanded = expanded;
  });

  $effect(() => {
    const _expanded = isComposerExpanded;
    const snap = composerFlipSnapshot;
    composerFlipSnapshot = null;
    if (!snap || !composerFrameEl || typeof window === 'undefined') return;
    if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return;
    if (typeof composerFrameEl.animate !== 'function') return;

    for (const anim of activeComposerAnims) {
      anim.cancel();
    }
    activeComposerAnims = [];

    // M3 Expressive default-spatial spring curve (matches --np-motion-expressive-default-spatial)
    const spatialTiming: KeyframeAnimationOptions = {
      duration: 420,
      easing: 'cubic-bezier(0.38, 1.21, 0.22, 1)',
    };

    const nextFrameHeight = composerFrameEl.getBoundingClientRect().height;
    if (Math.abs(snap.frameHeight - nextFrameHeight) > 1) {
      activeComposerAnims.push(
        composerFrameEl.animate(
          [
            { height: `${snap.frameHeight}px`, overflow: 'hidden' },
            { height: `${nextFrameHeight}px`, overflow: 'hidden' },
          ],
          spatialTiming,
        ),
      );
    }

    for (const [el, prevRect] of snap.rects) {
      if (typeof el.animate !== 'function') continue;
      const nextRect = el.getBoundingClientRect();
      const dx = prevRect.left - nextRect.left;
      const dy = prevRect.top - nextRect.top;
      if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) {
        activeComposerAnims.push(
          el.animate(
            [
              { transform: `translate(${dx}px, ${dy}px)` },
              { transform: 'translate(0, 0)' },
            ],
            spatialTiming,
          ),
        );
      }
    }
  });

  $effect(() => {
    const _text = composerText;
    const expanded = isComposerExpanded;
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
  });

  function handleComposerFocusOut(event: FocusEvent): void {
    const next = event.relatedTarget as Node | null;
    if (next && composerFrameEl?.contains(next)) {
      return;
    }
    composerFocused = false;
  }

  $effect(() => {
    if (charMenuOpen && charMenuEl && charPillEl) {
      charMenuStyle = computeMenuPosition(charPillEl, charMenuEl, {
        placement: 'top-start',
      }).styleString;
      return applyMenuPosition(charMenuEl, charPillEl, { placement: 'top-start' });
    }
  });

  $effect(() => {
    if (plusMenuOpen && !isPortrait && plusMenuEl && plusBtnEl) {
      plusMenuStyle = computeMenuPosition(plusBtnEl, plusMenuEl, {
        placement: 'top-start',
      }).styleString;
      return applyMenuPosition(plusMenuEl, plusBtnEl, { placement: 'top-start' });
    }
  });

  function toggleCharMenu(): void {
    if (!charMenuOpen && charPillEl) {
      charMenuStyle = getMenuPositionStyle(charPillEl, { placement: 'top-start' });
    }
    charMenuOpen = !charMenuOpen;
  }

  function togglePlusMenu(): void {
    if (!plusMenuOpen && !isPortrait && plusBtnEl) {
      plusMenuStyle = getMenuPositionStyle(plusBtnEl, { placement: 'top-start' });
    }
    plusMenuOpen = !plusMenuOpen;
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
  const parsedPendingAttachments = $derived(pendingAttachments.map(parseAttachment));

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

  function insertMentionFilename(filename: string): void {
    composerText = composerText.replace(
      /(^|\s)@[^\s]*$/,
      (_full, prefix: string) => `${prefix}@${filename} `,
    );
    void tick().then(() => {
      composerInputEl?.focus();
    });
  }

  function removePendingAttachment(raw: string): void {
    pendingAttachments = pendingAttachments.filter((a) => a !== raw);
  }

  async function handleAttachFile(): Promise<void> {
    plusMenuOpen = false;
    const res = await onAttachFile?.();
    if (typeof res === 'string' && res.length > 0) {
      pendingAttachments = [...pendingAttachments, res];
    } else if (Array.isArray(res) && res.length > 0) {
      pendingAttachments = [...pendingAttachments, ...res];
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
        speakerOverride: override,
        speaker: override,
        replyTo,
        attachments,
      });
      composerText = '';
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
    if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
      event.preventDefault();
      void handleSend();
    }
  }

  const replyTargetMessage = $derived(
    replyToHead ? messageByHead.get(replyToHead) : undefined,
  );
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

      <h2 class="log-header-title" title={sceneName}>{sceneName || 'ログ'}</h2>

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
          onclick={toggleExportMenu}
        >
          <Icon>more_vert</Icon>
        </IconButton>
      </div>
    </header>

    <Divider />

    <!-- 3. Tab Bar (Unified horizontal scrollable strip: Local Tabs + | Global Tabs +) -->
    <div class="tab-bar tab-strip-scroll" role="region" aria-label="ログチャンネルタブ">
      {#each visibleLocalTabs as tab (tab.addrHex)}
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

      <span class="tab-scope-divider" aria-hidden="true"></span>

      {#each visibleGlobalTabs as tab (tab.addrHex)}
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
    </div>

    <Divider />

    <!-- 4. Message List -->
    <div class="message-list" bind:this={messageListEl} role="log" aria-live="polite">
      {#if visibleMessages.length === 0}
        <div class="message-empty">まだメッセージはありません</div>
      {:else}
        {#each visibleMessages as msg (msg.head)}
          {@const avatar = resolveMessageAvatar(msg)}
          {@const replySrc = msg.replyTo ? messageByHead.get(msg.replyTo) : undefined}
          <article
            class="message-card"
            data-head={msg.head}
            oncontextmenu={(e) => {
              e.preventDefault();
              openMessageMenuAtPoint(msg, e.clientX, e.clientY);
            }}
            ontouchstart={(e) => handleMsgTouchStart(msg, e)}
            ontouchmove={handleMsgTouchMove}
            ontouchend={clearLongPress}
            ontouchcancel={clearLongPress}
          >
            <!-- Hover toolbar -->
            <div class="message-hover-toolbar">
              <IconButton
                size="xs"
                variant="text"
                aria-label="返信"
                onclick={() => handleReplyAction(msg)}
              >
                <Icon>reply</Icon>
              </IconButton>
              <IconButton
                size="xs"
                variant="text"
                aria-label="メッセージ操作"
                onclick={(e) => openMessageMenuFromButton(msg, e.currentTarget as HTMLElement)}
              >
                <Icon>more_vert</Icon>
              </IconButton>
            </div>

            {#if msg.replyTo}
              <div class="message-reply-banner">
                <Icon>reply</Icon>
                <Button
                  variant="text"
                  size="xs"
                  onclick={() => scrollToMessage(msg.replyTo!)}
                >
                  {#if replySrc && !replySrc.deleted}
                    {replySrc.speaker}: {replySrc.content.slice(0, 48)}{replySrc.content.length > 48 ? '…' : ''}
                  {:else}
                    返信先 ({msg.replyTo.slice(0, 8)}…)
                  {/if}
                </Button>
              </div>
            {/if}

            <div class="message-row">
              <div class="message-avatar" aria-hidden="true">
                {#if avatar.url}
                  <img src={avatar.url} alt="" />
                {:else}
                  <span>{avatar.initial}</span>
                {/if}
              </div>

              <div class="message-content-col">
                <div class="message-meta">
                  <span class="message-speaker">{msg.speaker}</span>
                  {#if msg.emotion}
                    <span class="message-emotion">[{msg.emotion}]</span>
                  {/if}
                  <time class="message-time">{formatTimestamp(msg.timestamp)}</time>
                  {#if msg.edited}
                    <span class="message-edited">(編集済み)</span>
                  {/if}
                </div>

                {#if editingHead === msg.head}
                  <div class="message-edit-box">
                    <TextField
                      type="textarea"
                      variant="outlined"
                      minLines={1}
                      maxLines={6}
                      bind:value={editingContent}
                      aria-label="メッセージを編集"
                    />
                    <div class="message-edit-actions">
                      <Button variant="text" size="xs" onclick={cancelInlineEdit}>
                        キャンセル
                      </Button>
                      <Button
                        variant="filled"
                        size="xs"
                        disabled={savingEdit}
                        onclick={saveInlineEdit}
                      >
                        保存
                      </Button>
                    </div>
                  </div>
                {:else}
                  <div class="message-body">
                    {#if msg.renderedHtml}
                      {@html msg.renderedHtml}
                    {:else}
                      {msg.content}
                    {/if}
                  </div>
                {/if}

                {#if msg.attachments.length > 0}
                  <div class="message-attachments">
                    {#each msg.attachments as rawAtt (rawAtt)}
                      {@const att = parseAttachment(rawAtt)}
                      {#if att.kind === 'image' || (att.kind === 'unknown' && !failedImageAttachments[att.raw])}
                        <a
                          href={att.url}
                          target="_blank"
                          rel="noopener noreferrer"
                          class="attachment-media-link"
                        >
                          <img
                            src={att.url}
                            alt={att.name}
                            class="attachment-image"
                            loading="lazy"
                            onerror={() => markAttachmentNotImage(att.raw)}
                          />
                        </a>
                      {:else if att.kind === 'video'}
                        <video controls preload="metadata" src={att.url} class="attachment-video">
                          <track kind="captions" />
                        </video>
                      {:else}
                        <AssistChip
                          label={att.name}
                          href={att.url}
                          download={att.name}
                          variant="outlined"
                        >
                          {#snippet icon()}<Icon>download</Icon>{/snippet}
                        </AssistChip>
                      {/if}
                    {/each}
                  </div>
                {/if}
              </div>
            </div>
          </article>
        {/each}
      {/if}
    </div>

    <!-- 5. 2-State Discord-Style Composer -->
    <div class="composer-wrapper">
      {#if mentionMatch}
        <div class="mention-suggestions" role="listbox" aria-label="添付ファイル候補">
          <List>
            {#each mentionMatch.candidates as candidate (candidate.raw)}
              <ListItem
                type="button"
                onclick={() => insertMentionFilename(candidate.name)}
              >
                {#snippet start()}<Icon>attach_file</Icon>{/snippet}
                @{candidate.name}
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
          {#each parsedPendingAttachments as att (att.raw)}
            <InputChip
              label={`@${att.name}`}
              removeAriaLabel={`${att.name} を削除`}
              onremove={() => removePendingAttachment(att.raw)}
            >
              {#snippet icon()}<Icon>attach_file</Icon>{/snippet}
            </InputChip>
          {/each}
        </div>
      {/if}

      <div
        class={['composer-frame', isComposerExpanded && 'composer-frame-expanded']}
        bind:this={composerFrameEl}
        onfocusin={() => (composerFocused = true)}
        onfocusout={handleComposerFocusOut}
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
              onfocus={() => (composerFocused = true)}
              onkeydown={handleComposerKeydown}
              class="composer-textarea"
            ></textarea>
          </div>

          <!-- Plus action button -->
          <div class="composer-plus-area" bind:this={composerPlusAreaEl}>
            <IconButton
              bind:element={plusBtnEl}
              width="default"
              size="s"
              variant="text"
              disabled={!canWriteActiveTab}
              aria-label="アクションメニュー"
              aria-expanded={plusMenuOpen}
              onclick={togglePlusMenu}
            >
              <Icon>add</Icon>
            </IconButton>
          </div>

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
              onclick={toggleCharMenu}
              class="char-pill-avatar-btn"
            >
              {#if selectedCharacterAvatarUrl}
                <img
                  src={selectedCharacterAvatarUrl}
                  alt={selectedCharacter?.name ?? effectiveSpeakerName}
                  class="char-pill-avatar-img"
                />
              {:else}
                <span class="char-pill-avatar-fallback">
                  {resolveInitial(effectiveSpeakerName)}
                </span>
              {/if}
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
  </div>
{/snippet}

<!-- Create Tab Form Content (shared between Landscape Menu & Portrait Bottom Sheet) -->
{#snippet createTabForm()}
  <!-- Stop non-Escape keydowns so Menu's typeahead/arrow navigation does not hijack TextField typing -->
  <div
    class="create-tab-form"
    role="presentation"
    onkeydown={(e) => {
      if (e.key !== 'Escape') e.stopPropagation();
    }}
  >
    <TextField
      variant="outlined"
      label="タブ名"
      placeholder="例: 雑談"
      bind:value={newTabName}
      class="create-tab-input"
    />

    <div class="create-tab-secret-row">
      <span class="create-tab-secret-label">
        <Icon>lock</Icon>
        秘匿
      </span>
      <Switch bind:selected={newTabSecret} icons="selected" aria-label="秘匿" />
    </div>

    <div
      class={['participant-panel', !newTabSecret && 'participant-panel-disabled']}
      aria-disabled={!newTabSecret}
    >
      <div class="participant-panel-header">参加者</div>
      <div class="participant-chips">
        {#if addedParticipants.length === 0}
          <span class="participant-empty">
            {newTabSecret ? '右下の＋から参加者を追加' : '秘匿をオンにすると参加者を指定できます'}
          </span>
        {:else}
          {#each addedParticipants as user (user.user_id)}
            <InputChip
              label={user.dispname || user.username}
              disabled={!newTabSecret}
              removeAriaLabel={`${user.dispname || user.username} を削除`}
              onremove={() => removeParticipant(user.user_id)}
            />
          {/each}
        {/if}
      </div>
      <div class="participant-panel-footer">
        <IconButton
          bind:element={participantAddBtnEl}
          width="wide"
          size="m"
          variant="tonal"
          disabled={!newTabSecret}
          aria-label="参加者を追加"
          aria-expanded={participantPickerOpen}
          onclick={toggleParticipantPicker}
        >
          <Icon>add</Icon>
        </IconButton>
      </div>
    </div>

    <div class="create-tab-actions">
      <Button
        variant="filled"
        disabled={!newTabName.trim() || creatingTab}
        onclick={handleCreateTabConfirm}
      >
        作成
      </Button>
    </div>
  </div>
{/snippet}

<!-- Responsive Root Container -->
{#if isPortrait}
  <Sheet
    bind:open
    bind:element={drawerEl}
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
{#if virtualPointPos}
  <span
    bind:this={virtualPointAnchorEl}
    class="virtual-point-anchor"
    style={`left: ${virtualPointPos.x}px; top: ${virtualPointPos.y}px;`}
    aria-hidden="true"
  ></span>
{/if}

<!-- Export Menu (Landscape) / Bottom Sheet (Portrait) -->
{#if isPortrait}
  <Sheet placement="bottom" bind:open={exportMenuOpen} headline="ログ出力">
    <List>
      <ListItem type="button" onclick={handleShareClick}>
        {#snippet start()}<Icon>share</Icon>{/snippet}
        共有
      </ListItem>
      <Divider />
      <ListItem type="button" onclick={() => triggerExport('scene', 'html')}>
        {#snippet start()}<Icon>code</Icon>{/snippet}
        シーンHTML出力
      </ListItem>
      <ListItem type="button" onclick={() => triggerExport('scene', 'toml')}>
        {#snippet start()}<Icon>description</Icon>{/snippet}
        シーンtoml出力
      </ListItem>
      <ListItem type="button" onclick={() => triggerExport('room', 'html')}>
        {#snippet start()}<Icon>code</Icon>{/snippet}
        全体HTML出力
      </ListItem>
      <ListItem type="button" onclick={() => triggerExport('room', 'toml')}>
        {#snippet start()}<Icon>description</Icon>{/snippet}
        全体toml出力
      </ListItem>
    </List>
  </Sheet>
{:else}
  <Menu
    bind:open={exportMenuOpen}
    bind:element={exportMenuEl}
    anchor={exportAnchorEl}
    style={exportMenuStyle || undefined}
  >
    <MenuItem onclick={handleShareClick}>
      {#snippet start()}<Icon>share</Icon>{/snippet}
      共有
    </MenuItem>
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
    <MenuItem onclick={() => triggerExport('room', 'toml')}>
      {#snippet start()}<Icon>description</Icon>{/snippet}
      全体toml出力
    </MenuItem>
  </Menu>
{/if}

<!-- Create Tab Menu (Landscape) / Bottom Sheet (Portrait) -->
{#if isPortrait}
  <Sheet
    placement="bottom"
    bind:open={createTabOpen}
    headline={createTabScope === 'local' ? 'ローカルタブを作成' : 'グローバルタブを作成'}
  >
    {@render createTabForm()}
  </Sheet>
{:else}
  <Menu
    role="dialog"
    aria-label={createTabScope === 'local' ? 'ローカルタブを作成' : 'グローバルタブを作成'}
    bind:open={createTabOpen}
    bind:element={createTabMenuEl}
    anchor={createTabAnchorEl}
    class="create-tab-menu"
    style={createTabMenuStyle || undefined}
  >
    {@render createTabForm()}
  </Menu>
{/if}

<!-- Participant Selector Menu -->
<Menu
  bind:open={participantPickerOpen}
  bind:element={participantMenuEl}
  anchor={participantAddBtnEl}
  style={participantMenuStyle || undefined}
>
  {#if availableParticipants.length === 0}
    <MenuItem disabled>追加できるユーザーがいません</MenuItem>
  {:else}
    {#each availableParticipants as user (user.user_id)}
      <MenuItem onclick={() => addParticipant(user.user_id)}>
        {#snippet start()}<Icon>person</Icon>{/snippet}
        {user.dispname || user.username}
      </MenuItem>
    {/each}
  {/if}
</Menu>

<!-- Message Context Menu (Landscape) / Bottom Sheet (Portrait) -->
{#if isPortrait}
  <Sheet placement="bottom" bind:open={msgMenuOpen} headline="メッセージ操作">
    {#if activeMsgForMenu}
      <List>
        <ListItem type="button" onclick={() => handleReplyAction(activeMsgForMenu!)}>
          {#snippet start()}<Icon>reply</Icon>{/snippet}
          返信
        </ListItem>
        <ListItem type="button" onclick={() => handleCopyTextAction(activeMsgForMenu!)}>
          {#snippet start()}<Icon>content_copy</Icon>{/snippet}
          テキストをコピー
        </ListItem>
        <ListItem type="button" onclick={() => handleCopyTomlAction(activeMsgForMenu!)}>
          {#snippet start()}<Icon>code</Icon>{/snippet}
          tomlをコピー
        </ListItem>
        {#if canModifyMessage(activeMsgForMenu)}
          <Divider />
          <ListItem type="button" onclick={() => startInlineEdit(activeMsgForMenu!)}>
            {#snippet start()}<Icon>edit</Icon>{/snippet}
            編集
          </ListItem>
          <ListItem
            type="button"
            class="destructive-menu-item"
            onclick={() => handleDeleteAction(activeMsgForMenu!)}
          >
            {#snippet start()}<Icon>delete</Icon>{/snippet}
            削除
          </ListItem>
        {/if}
      </List>
    {/if}
  </Sheet>
{:else}
  <Menu
    popover="manual"
    bind:open={msgMenuOpen}
    bind:element={msgMenuEl}
    anchor={virtualPointPos ? virtualPointAnchorEl : msgMenuAnchorEl}
    style={msgMenuStyle || undefined}
  >
    {#if activeMsgForMenu}
      <MenuItem onclick={() => handleReplyAction(activeMsgForMenu!)}>
        {#snippet start()}<Icon>reply</Icon>{/snippet}
        返信
      </MenuItem>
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
          class="destructive-menu-item"
          onclick={() => handleDeleteAction(activeMsgForMenu!)}
        >
          {#snippet start()}<Icon>delete</Icon>{/snippet}
          削除
        </MenuItem>
      {/if}
    {/if}
  </Menu>
{/if}

<!-- Composer + Action Menu (Landscape) / Bottom Sheet (Portrait) -->
{#if isPortrait}
  <Sheet placement="bottom" bind:open={plusMenuOpen} headline="アクション">
    <List>
      <ListItem type="button" onclick={handleAttachFile}>
        {#snippet start()}<Icon>attach_file</Icon>{/snippet}
        ファイル添付
      </ListItem>
      <ListItem type="button" onclick={handleSceneSplit}>
        {#snippet start()}<Icon>call_split</Icon>{/snippet}
        シーンを切る
      </ListItem>
    </List>
  </Sheet>
{:else}
  <Menu
    bind:open={plusMenuOpen}
    bind:element={plusMenuEl}
    anchor={plusBtnEl}
    style={plusMenuStyle || undefined}
  >
    <MenuItem onclick={handleAttachFile}>
      {#snippet start()}<Icon>attach_file</Icon>{/snippet}
      ファイル添付
    </MenuItem>
    <MenuItem onclick={handleSceneSplit}>
      {#snippet start()}<Icon>call_split</Icon>{/snippet}
      シーンを切る
    </MenuItem>
  </Menu>
{/if}

<!-- Composer Character Selector Menu (anchored top-left of pill) -->
<Menu
  bind:open={charMenuOpen}
  bind:element={charMenuEl}
  anchor={charPillEl}
  style={charMenuStyle || undefined}
>
  {#if characters.length === 0}
    <MenuItem disabled>キャラクターがいません</MenuItem>
  {:else}
    {#each characters as ch (ch.manifestId)}
      {@const chAvatarUrl = resolveCharacterIconUrl(ch, undefined, downloadUrl)}
      <MenuItem
        role="menuitemradio"
        selected={selectedCharacterId === ch.manifestId}
        onclick={() => selectCharacter(ch.manifestId)}
      >
        {#snippet avatar()}
          {#if chAvatarUrl}
            <img src={chAvatarUrl} alt="" />
          {:else}
            {resolveInitial(ch.name)}
          {/if}
        {/snippet}
        {ch.name}
      </MenuItem>
    {/each}
  {/if}
</Menu>

<!-- Subtle feedback toast -->
<Snackbar bind:open={toastOpen} label={toastMessage} timeout={2500} />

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

  /* Create Tab Form */
  :global(.create-tab-menu) {
    width: 19rem;
    max-width: calc(100vw - 1rem);
  }

  .create-tab-form {
    display: flex;
    flex-direction: column;
    gap: 0.875rem;
    padding: 0.75rem 1rem;
  }

  :global(.create-tab-input) {
    width: 100%;
  }

  .create-tab-secret-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
  }

  .create-tab-secret-label {
    display: inline-flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.9375rem;
    font-weight: 500;
    color: var(--np-color-on-surface);
  }

  .participant-panel {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding: 0.75rem;
    border-radius: var(--np-shape-corner-medium);
    background-color: var(--np-color-surface-container-low);
    border: 1px solid var(--np-color-outline-variant);
    transition: opacity var(--np-motion-expressive-fast-effects);
  }

  .participant-panel-disabled {
    opacity: 0.38;
    pointer-events: none;
  }

  .participant-panel-header {
    font-size: 0.75rem;
    font-weight: 600;
    color: var(--np-color-on-surface-variant);
  }

  .participant-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.375rem;
    min-height: 2rem;
    align-items: center;
  }

  .participant-empty {
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .participant-panel-footer {
    display: flex;
    justify-content: flex-end;
  }

  .create-tab-actions {
    display: flex;
    justify-content: flex-end;
  }

  /* Message List */
  .message-list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0.75rem 0.625rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    overscroll-behavior: contain;
  }

  .message-empty {
    margin: auto;
    font-size: 0.875rem;
    color: var(--np-color-on-surface-variant);
  }

  .message-card {
    position: relative;
    padding: 0.5rem 0.625rem;
    border-radius: var(--np-shape-corner-medium);
    transition: background-color var(--np-motion-expressive-fast-effects);
  }

  .message-card:hover,
  .message-card:focus-within {
    background-color: var(--np-color-surface-container-low);
  }

  .message-hover-toolbar {
    position: absolute;
    top: -0.5rem;
    inset-inline-end: 0.5rem;
    display: flex;
    align-items: center;
    gap: 0.125rem;
    padding: 0.125rem;
    border-radius: var(--np-shape-corner-full);
    background-color: var(--np-color-primary);
    color: var(--np-color-on-primary);
    --np-icon-button-icon-color: var(--np-color-on-primary);
    box-shadow: var(--np-elevation-2);
    opacity: 0;
    pointer-events: none;
    transition: opacity var(--np-motion-expressive-fast-effects);
    z-index: 2;
  }

  .message-card:hover .message-hover-toolbar,
  .message-card:focus-within .message-hover-toolbar {
    opacity: 1;
    pointer-events: auto;
  }

  .message-reply-banner {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    margin-bottom: 0.25rem;
    padding-inline-start: 0.5rem;
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
    border-inline-start: 2px solid var(--np-color-primary);
  }

  .message-row {
    display: flex;
    align-items: flex-start;
    gap: 0.625rem;
  }

  .message-avatar {
    flex: none;
    width: 2.25rem;
    height: 2.25rem;
    border-radius: var(--np-shape-corner-full);
    overflow: hidden;
    display: flex;
    align-items: center;
    justify-content: center;
    background-color: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
    font-size: 0.875rem;
    font-weight: 600;
  }

  .message-avatar img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .message-content-col {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .message-meta {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 0.375rem;
  }

  .message-speaker {
    font-size: 0.875rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  .message-emotion,
  .message-time,
  .message-edited {
    font-size: 0.75rem;
    color: var(--np-color-on-surface-variant);
  }

  .message-body {
    font-size: 0.9375rem;
    line-height: 1.5;
    color: var(--np-color-on-surface);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .message-body :global(.alht-boten) {
    text-emphasis: filled dot;
    text-emphasis-position: over right;
  }

  .message-body :global(.alht-bosen) {
    text-decoration: underline;
  }

  .message-body :global(.alht-pill) {
    display: inline-block;
    padding: 0.0625rem 0.5rem;
    border-radius: var(--np-shape-corner-full);
    color: var(--np-color-on-primary);
  }

  .message-edit-box {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .message-edit-actions {
    display: flex;
    justify-content: flex-end;
    gap: 0.375rem;
  }

  .message-attachments {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-top: 0.25rem;
  }

  .attachment-media-link {
    display: block;
    max-width: 100%;
    border-radius: var(--np-shape-corner-medium);
    overflow: hidden;
  }

  .attachment-image {
    display: block;
    max-width: 100%;
    max-height: 16rem;
    object-fit: contain;
    border-radius: var(--np-shape-corner-medium);
    background-color: var(--np-color-surface-container-low);
  }

  .attachment-video {
    display: block;
    max-width: 100%;
    max-height: 16rem;
    border-radius: var(--np-shape-corner-medium);
    background-color: var(--np-color-surface-container-lowest);
  }

  /* Destructive Menu / List Item */
  :global(.destructive-menu-item) {
    --np-item-label-text-color: var(--np-color-error);
    --np-item-leading-icon-color: var(--np-color-error);
  }

  .virtual-point-anchor {
    position: fixed;
    width: 1px;
    height: 1px;
    pointer-events: none;
  }

  /* 2-State Discord-Style Composer */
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

  .char-pill-avatar-img,
  .char-pill-avatar-fallback {
    width: 1.5rem;
    height: 1.5rem;
    border-radius: var(--np-shape-corner-full);
    object-fit: cover;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .char-pill-avatar-fallback {
    background-color: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
    font-size: 0.75rem;
    font-weight: 600;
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

  @media (prefers-reduced-motion: reduce) {
    .log-panel-docked,
    .log-panel-docked-inner,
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
