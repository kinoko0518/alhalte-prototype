<script lang="ts">
  import { LoadingIndicator } from 'noph-ui';
  import type { CharacterView, ChatMessage, UserProfile } from '../../../lib/types';
  import LogMessageItem, { type ContextMenuTarget } from './MessageItem.svelte';

  interface Props {
    listEl?: HTMLDivElement | undefined;
    loading: boolean;
    visibleMessages: ChatMessage[];
    messageByHead: ReadonlyMap<string, ChatMessage>;
    characters: CharacterView[];
    userProfiles: Record<string, UserProfile>;
    downloadUrl: (tin: string) => string;
    attachmentNames: Record<string, string>;
    canReply: boolean;
    editingHead: string | null;
    savingEdit: boolean;
    onReply: (msg: ChatMessage) => void;
    onOpenContextMenu: (msg: ChatMessage, target: ContextMenuTarget) => void;
    onScrollToMessage: (head: string) => void;
    onSaveEdit: (head: string, content: string) => void | Promise<void>;
    onCancelEdit: () => void;
  }

  let {
    listEl = $bindable<HTMLDivElement | undefined>(undefined),
    loading,
    visibleMessages,
    messageByHead,
    characters,
    userProfiles,
    downloadUrl,
    attachmentNames,
    canReply,
    editingHead,
    savingEdit,
    onReply,
    onOpenContextMenu,
    onScrollToMessage,
    onSaveEdit,
    onCancelEdit,
  }: Props = $props();
</script>

<div
  class="message-list"
  bind:this={listEl}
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
        {canReply}
        isEditing={editingHead === msg.head}
        {savingEdit}
        {onReply}
        {onOpenContextMenu}
        {onScrollToMessage}
        {onSaveEdit}
        {onCancelEdit}
      />
    {/each}
  {/if}
</div>

<style>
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
</style>
