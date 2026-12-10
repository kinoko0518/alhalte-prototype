<script lang="ts">
  import { IconButton } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { AlhalteApi } from '../../lib/api';
  import { formatManifestId, type RoomStore } from '../../lib/roomStore.svelte';
  import type { CharacterView, ChatMessage } from '../../lib/types';

  interface Props {
    store: RoomStore;
    api?: AlhalteApi;
    resolveAssetUrl?: (tinOrUrl: string) => string;
    zIndex?: number;
    onHeightChange?: (heightPx: number) => void;
  }

  let { store, api, resolveAssetUrl, zIndex = 10, onHeightChange }: Props = $props();

  let dismissedHead = $state<string | null>(null);
  let dismissedCutinHead = $state<string | null>(null);
  let frameHeight = $state(0);

  function resolveUrl(tinOrUrl: string | undefined): string {
    if (!tinOrUrl) return '';
    if (
      tinOrUrl.startsWith('http://') ||
      tinOrUrl.startsWith('https://') ||
      tinOrUrl.startsWith('/') ||
      tinOrUrl.startsWith('data:') ||
      tinOrUrl.startsWith('blob:')
    ) {
      return tinOrUrl;
    }
    if (resolveAssetUrl) return resolveAssetUrl(tinOrUrl);
    if (api) return api.downloadUrl(tinOrUrl);
    return `/cellar/${encodeURIComponent(tinOrUrl)}/download`;
  }

  const latestMessage = $derived.by<ChatMessage | undefined>(() => {
    const msgs = store.activeTabMessages;
    for (let i = msgs.length - 1; i >= 0; i -= 1) {
      if (!msgs[i].deleted) {
        return msgs[i];
      }
    }
    return undefined;
  });

  const sceneCharSet = $derived(
    new Set((store.activeScene?.characterIds ?? []).map((id) => formatManifestId(id))),
  );

  const speakerCharacter = $derived.by<CharacterView | undefined>(() => {
    if (!latestMessage) return undefined;
    const inScene = store.characters.find(
      (c) => sceneCharSet.has(c.manifestId) && c.name === latestMessage.speaker,
    );
    if (inScene) return inScene;
    return store.characters.find((c) => c.name === latestMessage.speaker);
  });

  const standingPictureUrl = $derived.by<string>(() => {
    if (!latestMessage) return '';
    const emotion = latestMessage.emotion?.trim();
    if (emotion) {
      const matched = speakerCharacter?.emotions.find((e) => e.label === emotion);
      if (matched?.icon) return resolveUrl(matched.icon);
      // Allow emotion to directly hold a tin ID or image URL
      if (
        /^[0-9a-f]{64}$/i.test(emotion) ||
        emotion.startsWith('http://') ||
        emotion.startsWith('https://') ||
        emotion.startsWith('/') ||
        emotion.startsWith('data:') ||
        emotion.startsWith('blob:')
      ) {
        return resolveUrl(emotion);
      }
    }
    return resolveUrl(speakerCharacter?.picture);
  });

  const cutinUrl = $derived.by<string>(() => {
    if (!latestMessage?.cutin) return '';
    if (dismissedCutinHead === latestMessage.head) return '';
    return resolveUrl(latestMessage.cutin);
  });

  const isVisible = $derived(
    Boolean(latestMessage) && latestMessage?.head !== dismissedHead,
  );

  const isShaking = $derived(latestMessage?.staging === 'shaking');

  $effect(() => {
    onHeightChange?.(isVisible ? frameHeight + 20 : 0);
  });

  function dismissFrame(): void {
    if (latestMessage) {
      dismissedHead = latestMessage.head;
    }
  }

  function dismissCutin(): void {
    if (latestMessage) {
      dismissedCutinHead = latestMessage.head;
    }
  }
</script>

<div class="novel-layer" style="z-index: {zIndex};" aria-live="polite">
  {#if cutinUrl && latestMessage}
    {#key `cutin-${latestMessage.head}`}
      <div class="novel-cutin-backdrop">
        <div class="novel-cutin-card" role="dialog" aria-label="カットイン演出">
          <img class="novel-cutin-image" src={cutinUrl} alt="カットイン" />
          <div class="novel-cutin-close">
            <IconButton
              variant="filled"
              size="xs"
              aria-label="カットインを閉じる"
              onclick={dismissCutin}
            >
              <Icon>close</Icon>
            </IconButton>
          </div>
        </div>
      </div>
    {/key}
  {/if}

  {#if isVisible && latestMessage}
    <div class="novel-stage">
      {#if standingPictureUrl}
        <img
          class="novel-standing"
          src={standingPictureUrl}
          alt={latestMessage.speaker}
          draggable="false"
        />
      {/if}

      {#key `${latestMessage.head}:${latestMessage.staging ?? ''}`}
        <div
          bind:offsetHeight={frameHeight}
          class={[
            'novel-frame',
            isShaking && 'novel-frame-shaking',
          ]}
          data-staging={latestMessage.staging ?? undefined}
        >
          <div class="novel-header">
            <span class="novel-speaker-badge">
              {latestMessage.speaker || '匿名'}
              {#if latestMessage.emotion}
                <span class="novel-emotion-tag">({latestMessage.emotion})</span>
              {/if}
            </span>

            <IconButton
              variant="text"
              size="xs"
              aria-label="ノベル表示を閉じる"
              onclick={dismissFrame}
            >
              <Icon>close</Icon>
            </IconButton>
          </div>

          <div class="novel-body">
            {#if latestMessage.renderedHtml}
              {@html latestMessage.renderedHtml}
            {:else}
              {latestMessage.content}
            {/if}
          </div>
        </div>
      {/key}
    </div>
  {/if}
</div>

<style>
  .novel-layer {
    position: absolute;
    inset: 0;
    pointer-events: none;
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    align-items: center;
    padding: 1rem 1.25rem 1.25rem;
    box-sizing: border-box;
    overflow: hidden;
  }

  .novel-stage {
    position: relative;
    width: min(100%, 48rem);
    display: flex;
    flex-direction: column;
    align-items: stretch;
    pointer-events: none;
  }

  .novel-standing {
    align-self: flex-start;
    max-height: min(46vh, 26rem);
    max-width: min(60%, 20rem);
    margin-bottom: -1.25rem;
    margin-left: 1rem;
    object-fit: contain;
    pointer-events: none;
    user-select: none;
    filter: drop-shadow(0 6px 16px color-mix(in srgb, var(--np-color-scrim) 35%, transparent));
    z-index: 1;
  }

  .novel-frame {
    position: relative;
    z-index: 2;
    pointer-events: auto;
    background-color: color-mix(
      in srgb,
      var(--np-color-surface-container-high) 92%,
      transparent
    );
    backdrop-filter: blur(14px);
    color: var(--np-color-on-surface);
    border: 1px solid var(--np-color-outline-variant);
    border-radius: var(--np-shape-corner-extra-large);
    box-shadow: var(--np-elevation-3);
    padding: 0.75rem 1rem 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .novel-frame-shaking {
    animation: novel-shake 420ms cubic-bezier(0.36, 0.07, 0.19, 0.97) both;
  }

  @keyframes novel-shake {
    0%,
    100% {
      transform: translate3d(0, 0, 0);
    }
    15% {
      transform: translate3d(-8px, -2px, 0);
    }
    30% {
      transform: translate3d(8px, 2px, 0);
    }
    45% {
      transform: translate3d(-6px, 2px, 0);
    }
    60% {
      transform: translate3d(6px, -2px, 0);
    }
    75% {
      transform: translate3d(-3px, 1px, 0);
    }
    90% {
      transform: translate3d(3px, -1px, 0);
    }
  }

  .novel-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
  }

  .novel-speaker-badge {
    display: inline-flex;
    align-items: center;
    gap: 0.375rem;
    padding: 0.25rem 0.75rem;
    border-radius: var(--np-shape-corner-full);
    background-color: var(--np-color-primary-container);
    color: var(--np-color-on-primary-container);
    font-size: 0.875rem;
    font-weight: 600;
    line-height: 1.25rem;
    max-width: calc(100% - 2.5rem);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .novel-emotion-tag {
    font-size: 0.75rem;
    font-weight: 500;
    opacity: 0.85;
  }

  .novel-body {
    font-size: 0.95rem;
    line-height: 1.6;
    color: var(--np-color-on-surface);
    max-height: 8.5rem;
    overflow-y: auto;
    word-break: break-word;
  }

  .novel-cutin-backdrop {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 2rem;
    pointer-events: none;
    z-index: 5;
  }

  .novel-cutin-card {
    position: relative;
    pointer-events: auto;
    max-width: min(88vw, 36rem);
    max-height: 55vh;
    border-radius: var(--np-shape-corner-extra-large);
    overflow: hidden;
    background-color: color-mix(in srgb, var(--np-color-surface-container-highest) 88%, transparent);
    box-shadow: var(--np-elevation-4);
    border: 1px solid var(--np-color-outline-variant);
    animation: novel-cutin-pop var(--np-motion-expressive-fast-spatial, 240ms cubic-bezier(0.2, 0, 0, 1)) both;
  }

  @keyframes novel-cutin-pop {
    from {
      opacity: 0;
      transform: scale(0.9);
    }
    to {
      opacity: 1;
      transform: scale(1);
    }
  }

  .novel-cutin-image {
    display: block;
    max-width: 100%;
    max-height: 55vh;
    object-fit: contain;
  }

  .novel-cutin-close {
    position: absolute;
    top: 0.5rem;
    right: 0.5rem;
  }
</style>
