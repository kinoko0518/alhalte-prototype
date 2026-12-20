<script lang="ts">
  import { Button, IconButton } from 'noph-ui';
  import { Icon } from 'noph-ui/icons';
  import type { LogTabRef } from '../../../lib/types';

  interface Props {
    localTabs: LogTabRef[];
    globalTabs: LogTabRef[];
    activeTabAddr: string;
    canCreateLocalTab: boolean;
    canCreateGlobalTab: boolean;
    localAddBtnEl?: HTMLElement | undefined;
    globalAddBtnEl?: HTMLElement | undefined;
    onSelectTab: (addrHex: string) => void;
    onOpenCreateTab: (scope: 'local' | 'global') => void;
  }

  let {
    localTabs,
    globalTabs,
    activeTabAddr,
    canCreateLocalTab,
    canCreateGlobalTab,
    localAddBtnEl = $bindable<HTMLElement | undefined>(undefined),
    globalAddBtnEl = $bindable<HTMLElement | undefined>(undefined),
    onSelectTab,
    onOpenCreateTab,
  }: Props = $props();
</script>

{#snippet tabStrip(tabs: LogTabRef[])}
  {#each tabs as tab (tab.addrHex)}
    <Button
      variant={tab.addrHex === activeTabAddr ? 'tonal' : 'text'}
      size="s"
      class="log-tab-btn"
      aria-pressed={tab.addrHex === activeTabAddr}
      onclick={() => onSelectTab(tab.addrHex)}
    >
      {tab.name}
    </Button>
  {/each}
{/snippet}

<div class="tab-bar tab-strip-scroll" role="region" aria-label="ログチャンネルタブ">
  {@render tabStrip(localTabs)}
  {#if canCreateLocalTab}
    <IconButton
      bind:element={localAddBtnEl}
      size="xs"
      variant="text"
      class="tab-add-btn"
      aria-label="ローカルタブを追加"
      onclick={() => onOpenCreateTab('local')}
    >
      <Icon>add</Icon>
    </IconButton>
  {/if}

  <span class="tab-scope-divider" aria-hidden="true"></span>

  {@render tabStrip(globalTabs)}
  {#if canCreateGlobalTab}
    <IconButton
      bind:element={globalAddBtnEl}
      size="xs"
      variant="text"
      class="tab-add-btn"
      aria-label="グローバルタブを追加"
      onclick={() => onOpenCreateTab('global')}
    >
      <Icon>add</Icon>
    </IconButton>
  {/if}
</div>

<style>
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
</style>
