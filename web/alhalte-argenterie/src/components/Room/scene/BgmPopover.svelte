<script lang="ts">
  import { ButtonGroup, IconButton, Slider } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { RoomStore } from '../../../lib/roomStore.svelte';
  import AdaptiveMenu from '../../ui/AdaptiveMenu.svelte';

  interface Props {
    open?: boolean;
    anchor?: HTMLElement;
    portrait: boolean;
    store: RoomStore;
    bgmVolume?: number;
    bgmMuted?: boolean;
    canPickSceneAsset: boolean;
    canWriteTabletop: boolean;
    trackName: string;
    onOpenAssetPicker?: (kind: 'audio' | 'foreground' | 'background') => void;
    onStopBgm?: () => void | Promise<void>;
  }

  let {
    open = $bindable(false),
    anchor,
    portrait,
    store,
    bgmVolume = $bindable(70),
    bgmMuted = $bindable(false),
    canPickSceneAsset,
    canWriteTabletop,
    trackName,
    onOpenAssetPicker,
    onStopBgm,
  }: Props = $props();

  let mounted = $state(false);
  $effect(() => {
    if (open && !mounted) {
      mounted = true;
    }
  });

  async function handleStopBgm(): Promise<void> {
    if (onStopBgm) {
      await onStopBgm();
      return;
    }
    if (store.activeScene && store.canWriteRoom) {
      await store.setBgm(store.activeScene.manifestId, []);
    }
  }
</script>

<AdaptiveMenu
  bind:open
  {anchor}
  {portrait}
  headline="BGM コントロール"
  placement="bottom-end"
  options={{ offset: 6, estimatedWidth: 280, estimatedHeight: 190 }}
  role="dialog"
  ariaLabel="BGM コントロール"
  class="scene-popover scene-bgm-popover"
>
  {#if mounted}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="scene-bgm-panel" onkeydown={(e) => e.stopPropagation()}>
      <ButtonGroup variant="connected" size="s">
        {#if canPickSceneAsset}
          <IconButton
            variant="tonal"
            aria-label="音声アセットを選択"
            onclick={() => {
              open = false;
              onOpenAssetPicker?.('audio');
            }}
          >
            <Icon>attach_file</Icon>
          </IconButton>
        {/if}

        {#if canWriteTabletop}
          <IconButton
            variant="tonal"
            aria-label="BGMを停止"
            disabled={store.activeBgms.length === 0}
            onclick={handleStopBgm}
          >
            <Icon>stop</Icon>
          </IconButton>
        {/if}

        <IconButton
          variant="tonal"
          toggle
          selected={bgmMuted}
          aria-label={bgmMuted ? 'ミュート解除' : 'ミュート'}
          onclick={() => {
            bgmMuted = !bgmMuted;
          }}
        >
          <Icon>{bgmMuted ? 'volume_off' : 'volume_up'}</Icon>
        </IconButton>
      </ButtonGroup>

      <div class="bgm-slider-row">
        <Slider
          bind:value={bgmVolume}
          min={0}
          max={100}
          step={1}
          size="xs"
          labeled
          aria-label="BGM音量"
        />
      </div>

      <div class="bgm-track-line" title={trackName}>
        ♪ {trackName}
      </div>
    </div>
  {/if}
</AdaptiveMenu>

<style>
  :global(.scene-bgm-popover) {
    width: 17.5rem;
    max-width: min(17.5rem, calc(100vw - 1.5rem));
  }

  .scene-bgm-panel {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding: 0.5rem 1rem;
    width: 100%;
    box-sizing: border-box;
  }

  .bgm-slider-row {
    padding-inline: 0.25rem;
  }

  .bgm-track-line {
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
