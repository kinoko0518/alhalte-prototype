<script lang="ts">
  import { IconButton, Menu, Ripple, Sheet } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import { buildMetroGraph, type MetroGraph } from '../../lib/orfevre';
  import type { RoomStore } from '../../lib/roomStore.svelte';
  import {
    applyMenuPosition,
    getMenuPositionStyle,
    type MenuPlacement,
    type MenuPositionOptions,
  } from '../../utils/menuPosition';

  const ROW_HEIGHT = 40;
  const LANE_STEP = 28;
  const GRAPH_PAD_X = 18;

  interface Props {
    open?: boolean;
    anchor?: HTMLElement | undefined;
    isPortrait?: boolean;
    placement?: MenuPlacement;
    store: RoomStore;
    onSelectScene?: (sceneManifestId: string) => void;
    onOpenSceneSplit?: () => void;
  }

  let {
    open = $bindable(false),
    anchor,
    isPortrait,
    placement = 'bottom-end',
    store,
    onSelectScene,
    onOpenSceneSplit,
  }: Props = $props();

  let mediaPortrait = $state(false);
  const portrait = $derived(isPortrait ?? mediaPortrait);

  $effect(() => {
    if (typeof window === 'undefined') return;
    const mq = window.matchMedia('(orientation: portrait)');
    const sync = () => {
      mediaPortrait = mq.matches || window.innerWidth < window.innerHeight;
    };
    sync();
    mq.addEventListener('change', sync);
    window.addEventListener('resize', sync);
    return () => {
      mq.removeEventListener('change', sync);
      window.removeEventListener('resize', sync);
    };
  });

  let metroGraph = $state<MetroGraph | null>(null);

  $effect(() => {
    const inputs = store.scenes.map((scene, idx) => ({
      manifest_id: scene.manifestId,
      name: scene.name,
      parents: scene.parents,
      first_message_timestamp: idx,
    }));
    let cancelled = false;
    void buildMetroGraph(inputs).then((graph) => {
      if (!cancelled) {
        metroGraph = graph;
      }
    });
    return () => {
      cancelled = true;
    };
  });

  let menuEl = $state<HTMLDivElement | undefined>(undefined);
  let menuStyle = $state('');

  const menuOptions = $derived<MenuPositionOptions>({
    placement,
    offset: 6,
    estimatedWidth: 260,
    estimatedHeight: Math.min(
      440,
      Math.max(120, (metroGraph?.nodes.length ?? store.scenes.length) * ROW_HEIGHT + 64),
    ),
  });

  $effect(() => {
    if (!portrait && open && anchor) {
      menuStyle = getMenuPositionStyle(anchor, menuOptions);
    }
  });

  $effect(() => {
    if (!portrait && open && menuEl && anchor) {
      let cleanup = applyMenuPosition(menuEl, anchor, menuOptions);
      const raf = requestAnimationFrame(() => {
        if (open && menuEl && anchor) {
          cleanup();
          cleanup = applyMenuPosition(menuEl, anchor, menuOptions);
        }
      });
      return () => {
        cancelAnimationFrame(raf);
        cleanup();
      };
    }
  });

  function handleSelectScene(sceneManifestId: string): void {
    open = false;
    if (onSelectScene) {
      onSelectScene(sceneManifestId);
    } else {
      void store.setActiveScene(sceneManifestId);
    }
  }

  function handleOpenSplit(): void {
    open = false;
    onOpenSceneSplit?.();
  }

  const nodes = $derived(metroGraph?.nodes ?? []);
  const edges = $derived(metroGraph?.edges ?? []);
  const nodeById = $derived(new Map(nodes.map((n) => [n.manifest_id, n])));
  const maxLane = $derived(Math.max(0, ...nodes.map((n) => n.lane)));
  const svgWidth = $derived(GRAPH_PAD_X * 2 + maxLane * LANE_STEP);
  const svgHeight = $derived(Math.max(ROW_HEIGHT, nodes.length * ROW_HEIGHT));
</script>

{#snippet metroBody()}
  <div class="metro-popover-body">
    {#if nodes.length > 0}
      <div class="metro-canvas" style="min-height: {svgHeight}px;">
        <div class="metro-rows" role="listbox" aria-label="シーン一覧">
          {#each nodes as node (node.manifest_id)}
            {@const isActive = node.manifest_id === store.activeSceneId}
            {@const trimmedName = node.name.trim()}
            <button
              type="button"
              role="option"
              aria-selected={isActive}
              aria-label={trimmedName || `シーン ${node.manifest_id}`}
              class={['metro-row', isActive && 'metro-row-active']}
              style="height: {ROW_HEIGHT}px; padding-left: {svgWidth + 8}px;"
              onclick={() => handleSelectScene(node.manifest_id)}
            >
              {#if trimmedName}
                <span class="metro-row-label">{trimmedName}</span>
              {/if}
              <Ripple />
            </button>
          {/each}
        </div>

        <svg
          class="metro-svg"
          width={svgWidth}
          height={svgHeight}
          viewBox="0 0 {svgWidth} {svgHeight}"
          aria-hidden="true"
        >
          {#each edges as edge (`${edge.from}-${edge.to}`)}
            {@const fromNode = nodeById.get(edge.from)}
            {@const toNode = nodeById.get(edge.to)}
            {#if fromNode && toNode}
              {@const x1 = GRAPH_PAD_X + edge.from_lane * LANE_STEP}
              {@const y1 = fromNode.row * ROW_HEIGHT + ROW_HEIGHT / 2}
              {@const x2 = GRAPH_PAD_X + edge.to_lane * LANE_STEP}
              {@const y2 = toNode.row * ROW_HEIGHT + ROW_HEIGHT / 2}
              {@const midY = (y1 + y2) / 2}
              <path
                d="M {x1} {y1} C {x1} {midY}, {x2} {midY}, {x2} {y2}"
                fill="none"
                stroke="var(--np-color-outline)"
                stroke-width="2"
                stroke-linecap="round"
                pointer-events="none"
              />
            {/if}
          {/each}

          {#each nodes as node (node.manifest_id)}
            {@const isActive = node.manifest_id === store.activeSceneId}
            {@const cx = GRAPH_PAD_X + node.lane * LANE_STEP}
            {@const cy = node.row * ROW_HEIGHT + ROW_HEIGHT / 2}
            {#if isActive}
              <circle
                {cx}
                {cy}
                r={10}
                fill="none"
                stroke="var(--np-color-primary)"
                stroke-width="2"
                opacity="0.35"
                pointer-events="none"
              />
            {/if}
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <circle
              {cx}
              {cy}
              r={14}
              fill="transparent"
              class="metro-node-hit"
              onclick={() => handleSelectScene(node.manifest_id)}
            />
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <!-- svelte-ignore a11y_no_static_element_interactions -->
            <circle
              {cx}
              {cy}
              r={isActive ? 7 : 5}
              fill={isActive
                ? 'var(--np-color-primary)'
                : 'var(--np-color-surface-container-highest)'}
              stroke={isActive ? 'var(--np-color-primary)' : 'var(--np-color-outline)'}
              stroke-width="2"
              class="metro-node-circle"
              onclick={() => handleSelectScene(node.manifest_id)}
            />
          {/each}
        </svg>
      </div>
    {:else}
      <p class="metro-empty">シーンがありません</p>
    {/if}

    <div class="metro-footer">
      <IconButton
        variant="tonal"
        size="s"
        aria-label="シーンを切る"
        onclick={handleOpenSplit}
      >
        <Icon>call_split</Icon>
      </IconButton>
    </div>
  </div>
{/snippet}

{#if !portrait}
  <Menu
    bind:open
    bind:element={menuEl}
    {anchor}
    role="dialog"
    aria-label="シーンメトロ"
    class="scene-metro-menu"
    style={menuStyle || undefined}
  >
    {@render metroBody()}
  </Menu>
{:else}
  <Sheet bind:open placement="bottom" headline="シーンメトロ">
    {@render metroBody()}
  </Sheet>
{/if}

<style>
  :global(.scene-metro-menu) {
    --np-menu-min-width: 15rem;
    --np-menu-max-width: 22rem;
  }

  .metro-popover-body {
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
    padding: 0.25rem 0.625rem 0.375rem;
    min-width: 13.5rem;
  }

  .metro-canvas {
    position: relative;
    width: 100%;
  }

  .metro-rows {
    display: flex;
    flex-direction: column;
    width: 100%;
  }

  .metro-row {
    position: relative;
    overflow: hidden;
    display: flex;
    align-items: center;
    width: 100%;
    margin: 0;
    padding-right: 0.75rem;
    border: none;
    border-radius: var(--np-shape-corner-medium);
    background: transparent;
    color: var(--np-color-on-surface);
    font: inherit;
    text-align: left;
    cursor: pointer;
    box-sizing: border-box;
    transition: background-color var(--np-motion-expressive-fast-effects, 150ms ease);
  }

  .metro-row:hover {
    background-color: color-mix(in srgb, var(--np-color-on-surface) 8%, transparent);
  }

  .metro-row-active {
    background-color: var(--np-color-secondary-container);
    color: var(--np-color-on-secondary-container);
  }

  .metro-row-active:hover {
    background-color: color-mix(
      in srgb,
      var(--np-color-secondary-container) 90%,
      var(--np-color-on-secondary-container)
    );
  }

  .metro-row-label {
    font-size: 0.875rem;
    font-weight: 500;
    line-height: 1.25;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .metro-row-active .metro-row-label {
    font-weight: 600;
  }

  .metro-svg {
    position: absolute;
    top: 0;
    left: 0;
    pointer-events: none;
    overflow: visible;
  }

  .metro-node-hit,
  .metro-node-circle {
    pointer-events: auto;
    cursor: pointer;
  }

  .metro-empty {
    margin: 0.5rem 0.25rem;
    font-size: 0.8125rem;
    color: var(--np-color-on-surface-variant);
  }

  .metro-footer {
    display: flex;
    justify-content: flex-end;
    padding-top: 0.25rem;
  }
</style>
