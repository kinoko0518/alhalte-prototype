<script lang="ts">
  import { Card, IconButton, LinearProgress } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';

  export interface RoomCardItem {
    roomId: string;
    name: string;
    thumbUrl: string;
    testId: string;
  }

  interface Props {
    items: RoomCardItem[];
    loading?: boolean;
    emptyTitle?: string;
    listTestId: string;
    ariaLabel?: string;
    asMain?: boolean;
    showDelete?: boolean;
    gridEl?: HTMLElement | undefined;
    onSelect: (roomId: string) => void;
    onDelete?: (roomId: string) => void;
  }

  let {
    items,
    loading = false,
    emptyTitle,
    listTestId,
    ariaLabel,
    asMain = false,
    showDelete = false,
    gridEl = $bindable<HTMLElement | undefined>(undefined),
    onSelect,
    onDelete,
  }: Props = $props();
</script>

{#snippet gridBody()}
  {#if loading}
    <div class="rooms-loading-bar">
      <LinearProgress indeterminate />
    </div>
  {:else if items.length === 0 && emptyTitle}
    <div class="no-rooms-card" data-testid="no-rooms-message">
      <div class="empty-icon-circle">
        <Icon>meeting_room</Icon>
      </div>
      <p class="empty-title">{emptyTitle}</p>
    </div>
  {:else}
    {#each items as item (item.roomId)}
      <Card
        variant="outlined"
        class="room-card alht-media-card"
        data-testid={item.testId}
        aria-label={item.name}
        onclick={() => onSelect(item.roomId)}
      >
        {#if item.thumbUrl}
          <img
            class="room-card-thumb"
            src={item.thumbUrl}
            alt=""
            loading="lazy"
            draggable="false"
          />
        {:else}
          <div class="room-card-placeholder" aria-hidden="true"></div>
        {/if}

        <div class="room-card-overlay">
          <h3 class="room-card-name" title={item.name}>{item.name}</h3>
          {#if showDelete && onDelete}
            <div class="room-card-delete-wrap">
              <IconButton
                type="button"
                variant="filled"
                size="s"
                width="wide"
                aria-label="部屋を削除"
                onclick={(e) => {
                  e.stopPropagation();
                  onDelete(item.roomId);
                }}
              >
                <Icon>delete</Icon>
              </IconButton>
            </div>
          {/if}
        </div>
      </Card>
    {/each}
  {/if}
{/snippet}

{#if asMain}
  <main class="rooms-grid" bind:this={gridEl} data-testid={listTestId} aria-label={ariaLabel}>
    {@render gridBody()}
  </main>
{:else}
  <section class="rooms-grid" bind:this={gridEl} data-testid={listTestId} aria-label={ariaLabel}>
    {@render gridBody()}
  </section>
{/if}

<style>
  .rooms-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 16px;
  }

  .rooms-loading-bar {
    grid-column: 1 / -1;
  }

  .no-rooms-card {
    grid-column: 1 / -1;
    padding: 48px 24px;
    border-radius: var(--np-shape-corner-extra-large);
    background: var(--np-color-surface-container-low);
    border: 1px dashed var(--np-color-outline-variant);
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 10px;
    color: var(--np-color-on-surface-variant);
  }

  .empty-icon-circle {
    width: 56px;
    height: 56px;
    border-radius: var(--np-shape-corner-full);
    background: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .empty-title {
    margin: 0;
    font-size: 1.1rem;
    font-weight: 600;
    color: var(--np-color-on-surface);
  }

  :global(.room-card) {
    aspect-ratio: 4 / 3;
    width: 100%;
    overflow: hidden;
    position: relative;
    padding: 0;
    user-select: none;
    transition: transform var(--np-motion-expressive-fast-spatial, 200ms ease);
  }

  :global(.room-card:hover) {
    transform: translateY(-2px);
  }

  .room-card-thumb {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
    pointer-events: none;
  }

  .room-card-placeholder {
    width: 100%;
    height: 100%;
    background: linear-gradient(
      145deg,
      var(--np-color-surface-container-high) 0%,
      var(--np-color-surface-container-highest) 100%
    );
  }

  .room-card-overlay {
    position: absolute;
    inset-inline: 0;
    bottom: 0;
    min-height: 48%;
    pointer-events: none;
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 0.5rem;
    padding: 0.75rem;
    box-sizing: border-box;
    background: linear-gradient(
      to top,
      color-mix(in srgb, var(--np-color-scrim) 85%, transparent) 0%,
      color-mix(in srgb, var(--np-color-scrim) 38%, transparent) 58%,
      transparent 100%
    );
  }

  .room-card-name {
    margin: 0;
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 1rem;
    font-weight: 600;
    line-height: 1.3;
    padding-bottom: 0.25rem;
    color: light-dark(
      var(--np-color-surface-container-lowest),
      var(--np-color-on-surface)
    );
    text-shadow: 0 1px 2px
      color-mix(in srgb, var(--np-color-scrim) 65%, transparent);
  }

  .room-card-delete-wrap {
    flex: none;
    pointer-events: auto;
  }
</style>
