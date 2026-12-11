<script module lang="ts">
  import { resolveAssetUrl } from '../../lib/resolvers';

  export interface ParsedAttachment {
    raw: string;
    tin: string;
    name: string;
    url: string;
    kind: 'image' | 'video' | 'file' | 'unknown';
  }

  export interface ContextMenuTarget {
    anchor?: HTMLElement;
    point?: { x: number; y: number };
  }

  const IMAGE_EXT_RE = /\.(png|jpe?g|gif|webp|avif|svg|bmp)$/i;
  const VIDEO_EXT_RE = /\.(mp4|webm|mov|m4v|ogv|ogg)$/i;

  const timeFormatter = new Intl.DateTimeFormat('ja-JP', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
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

  export function formatTimestamp(ts: number): string {
    if (!Number.isFinite(ts) || ts <= 0) return '';
    const ms = ts < 1e12 ? ts * 1000 : ts;
    return timeFormatter.format(new Date(ms));
  }

  export function parseAttachment(
    raw: string,
    attachmentNames: Record<string, string> = {},
    downloadUrl: (tin: string) => string = (tin) => `/cellar/${encodeURIComponent(tin)}/download`,
  ): ParsedAttachment {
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
</script>

<script lang="ts">
  import { AssistChip, Button, IconButton, TextField } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import { resolveCharacterIconUrl, resolveInitial } from '../../lib/resolvers';
  import type { CharacterView, ChatMessage, UserProfile } from '../../lib/types';

  interface Props {
    msg: ChatMessage;
    replyTarget?: ChatMessage;
    characters?: CharacterView[];
    userProfiles?: Record<string, UserProfile>;
    downloadUrl?: (tin: string) => string;
    attachmentNames?: Record<string, string>;
    canReply?: boolean;
    isEditing?: boolean;
    savingEdit?: boolean;
    onReply?: (msg: ChatMessage) => void;
    onOpenContextMenu?: (msg: ChatMessage, target: ContextMenuTarget) => void;
    onScrollToMessage?: (head: string) => void;
    onSaveEdit?: (head: string, newContent: string) => void | Promise<void>;
    onCancelEdit?: () => void;
  }

  let {
    msg,
    replyTarget,
    characters = [],
    userProfiles = {},
    downloadUrl = (tin: string) => `/cellar/${encodeURIComponent(tin)}/download`,
    attachmentNames = {},
    canReply = true,
    isEditing = false,
    savingEdit = false,
    onReply,
    onOpenContextMenu,
    onScrollToMessage,
    onSaveEdit,
    onCancelEdit,
  }: Props = $props();

  let failedImageAttachments = $state<Record<string, boolean>>({});
  let editingContent = $state('');

  let wasEditing = false;
  $effect.pre(() => {
    if (isEditing && !wasEditing) {
      editingContent = msg.content;
    }
    wasEditing = isEditing;
  });

  const avatar = $derived.by(() => {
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
  });

  function markAttachmentNotImage(raw: string): void {
    failedImageAttachments = { ...failedImageAttachments, [raw]: true };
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

  $effect(() => () => clearLongPress());

  function handleTouchStart(event: TouchEvent): void {
    if (event.touches.length !== 1) return;
    clearLongPress();
    const touch = event.touches[0];
    const x = touch.clientX;
    const y = touch.clientY;
    longPressStart = { x, y };
    longPressTimer = setTimeout(() => {
      longPressTimer = null;
      onOpenContextMenu?.(msg, { point: { x, y } });
    }, 500);
  }

  function handleTouchMove(event: TouchEvent): void {
    if (!longPressStart || event.touches.length !== 1) return;
    const touch = event.touches[0];
    if (Math.hypot(touch.clientX - longPressStart.x, touch.clientY - longPressStart.y) > 10) {
      clearLongPress();
    }
  }
</script>

<article
  class="message-card"
  data-head={msg.head}
  oncontextmenu={(e) => {
    e.preventDefault();
    onOpenContextMenu?.(msg, { point: { x: e.clientX, y: e.clientY } });
  }}
  ontouchstart={handleTouchStart}
  ontouchmove={handleTouchMove}
  ontouchend={clearLongPress}
  ontouchcancel={clearLongPress}
>
  <!-- Hover toolbar -->
  <div class="message-hover-toolbar">
    {#if canReply}
      <IconButton
        size="xs"
        variant="text"
        aria-label="返信"
        onclick={() => onReply?.(msg)}
      >
        <Icon>reply</Icon>
      </IconButton>
    {/if}
    <IconButton
      size="xs"
      variant="text"
      aria-label="メッセージ操作"
      onclick={(e) =>
        onOpenContextMenu?.(msg, { anchor: e.currentTarget as HTMLElement })
      }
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
        onclick={() => onScrollToMessage?.(msg.replyTo!)}
      >
        {#if replyTarget && !replyTarget.deleted}
          {replyTarget.speaker}: {replyTarget.content.slice(0, 48)}{replyTarget.content.length > 48 ? '…' : ''}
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

      {#if isEditing}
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
            <Button variant="text" size="xs" onclick={() => onCancelEdit?.()}>
              キャンセル
            </Button>
            <Button
              variant="filled"
              size="xs"
              disabled={savingEdit}
              onclick={() => onSaveEdit?.(msg.head, editingContent)}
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
            {@const att = parseAttachment(rawAtt, attachmentNames, downloadUrl)}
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

<style>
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
</style>
